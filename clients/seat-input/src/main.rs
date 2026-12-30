use control_protocol::{
    CatalogGame, CatalogGameList, CreateSessionRequest, CreateSpectatorGrantRequest, GameMetadata,
    MediaTransport, PlayerSlot, PlayerSlotState, PreviewStatus, ReservePlayerSlotRequest,
    RuntimeHostStatus, Session, SessionState, SessionSummary, SessionSummaryList, SpectatorGrant,
};
use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind};
use crossterm::terminal::{disable_raw_mode, enable_raw_mode};
use input_protocol::{
    AuthenticatedControllerState, ControllerState, FLAG_STOP, SessionToken, button,
};
use reqwest::blocking::Client;
use reqwest::header::{AUTHORIZATION, HeaderMap, HeaderValue};
use std::collections::HashSet;
use std::env;
use std::io::{self, Write};
use std::net::{IpAddr, SocketAddr, UdpSocket};
use std::process::{self, Child, Command, Stdio};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const HEARTBEAT_INTERVAL: Duration = Duration::from_millis(50);
const SESSION_POLL_INTERVAL: Duration = Duration::from_millis(100);
const SESSION_START_TIMEOUT: Duration = Duration::from_secs(30);

enum Mode {
    Direct(SocketAddr),
    Orchestrated(SeatConfig),
}

struct SeatConfig {
    control_plane_url: String,
    seat_id: String,
    destination_address: IpAddr,
    game_id: Option<String>,
    ffplay_path: String,
    no_media: bool,
    joined_media: bool,
    list_only: bool,
    play_for: Option<Duration>,
    api_token: String,
    debug_input: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct SeatEnvironment {
    seat_id: Option<String>,
    destination_address: Option<String>,
    ffplay_path: Option<String>,
    api_token: Option<String>,
}

impl SeatEnvironment {
    fn from_process() -> Self {
        Self {
            seat_id: env::var("FOURPLAY_SEAT_ID").ok(),
            destination_address: env::var("FOURPLAY_SEAT_ADDRESS").ok(),
            ffplay_path: env::var("FOURPLAY_FFPLAY_PATH").ok(),
            api_token: env::var("FOURPLAY_SEAT_API_TOKEN").ok(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ModeError {
    program: String,
    message: String,
}

impl ModeError {
    fn new(program: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            program: program.into(),
            message: message.into(),
        }
    }
}

enum BrowseSelection {
    StartGame(String),
    JoinSlot(PlayTarget),
    Spectate(String),
    Quit,
}

struct PlayTarget {
    session_id: String,
    player_number: u8,
    stop_session_on_exit: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InputExit {
    UserRequested,
    ExternallyStopped,
    Completed,
}

struct RawMode;

impl RawMode {
    fn enter() -> io::Result<Self> {
        enable_raw_mode()?;
        Ok(Self)
    }
}

impl Drop for RawMode {
    fn drop(&mut self) {
        if let Err(error) = disable_raw_mode() {
            eprintln!("Failed to restore terminal: {error}");
        }
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    match parse_mode().unwrap_or_else(|error| usage_error(&error.program, &error.message)) {
        Mode::Direct(destination) => run_direct(destination),
        Mode::Orchestrated(config) => run_orchestrated(config),
    }
}

fn run_direct(destination: SocketAddr) -> Result<(), Box<dyn std::error::Error>> {
    println!("4-Play direct seat input -> {destination}");
    println!("Press Esc to disconnect and stop the development session.");
    run_controller(destination, None, 1, true, false, || false).map(|_| ())
}

fn run_orchestrated(config: SeatConfig) -> Result<(), Box<dyn std::error::Error>> {
    let mut headers = HeaderMap::new();
    headers.insert(
        AUTHORIZATION,
        HeaderValue::from_str(&format!("Bearer {}", config.api_token))?,
    );
    let client = Client::builder()
        .timeout(Duration::from_secs(3))
        .default_headers(headers)
        .build()?;
    let one_shot = config.game_id.is_some();
    let mut selected_game = config.game_id.clone();

    loop {
        let games = fetch_available_games(&client, &config.control_plane_url)?;
        let sessions = fetch_active_sessions(&client, &config.control_plane_url)?;
        if config.list_only {
            print_browse_catalog(&sessions, &games, &config.control_plane_url);
            return Ok(());
        }
        let target = if let Some(game_id) = selected_game.take() {
            let game_id = validate_requested_game(&games, game_id)?;
            let session = create_session(&client, &config, &game_id)?;
            println!("Session requested: {}", session.id);
            PlayTarget {
                session_id: session.id,
                player_number: 1,
                stop_session_on_exit: true,
            }
        } else {
            match select_browse_action(
                &sessions,
                &games,
                &config.seat_id,
                &config.control_plane_url,
            )? {
                BrowseSelection::StartGame(game_id) => {
                    let session = create_session(&client, &config, &game_id)?;
                    println!("Session requested: {}", session.id);
                    PlayTarget {
                        session_id: session.id,
                        player_number: 1,
                        stop_session_on_exit: true,
                    }
                }
                BrowseSelection::JoinSlot(target) => {
                    let session = reserve_player_slot(
                        &client,
                        &config.control_plane_url,
                        &target.session_id,
                        target.player_number,
                        &config.seat_id,
                    )?;
                    println!(
                        "Reserved player {} in session {}.",
                        target.player_number, session.id
                    );
                    let session = connect_player_slot(
                        &client,
                        &config.control_plane_url,
                        &target.session_id,
                        target.player_number,
                        &config.seat_id,
                    )?;
                    println!(
                        "Connected player {} in session {}.",
                        target.player_number, session.id
                    );
                    target
                }
                BrowseSelection::Spectate(session_id) => {
                    spectate_session(&client, &config, &session_id)?;
                    if one_shot {
                        return Ok(());
                    }
                    continue;
                }
                BrowseSelection::Quit => {
                    println!("Seat client stopped.");
                    return Ok(());
                }
            }
        };

        let active = match wait_for_active(&client, &config.control_plane_url, &target.session_id) {
            Ok(session) => session,
            Err(error) => {
                eprintln!("Session did not start: {error}");
                if one_shot {
                    return Err(error);
                }
                continue;
            }
        };
        if active.connection_grant.expires_unix_ms <= unix_time_ms() {
            request_stop(&client, &config.control_plane_url, &active.id)?;
            return Err("connection grant expired before the session became active".into());
        }

        let input_destination = format!(
            "{}:{}",
            active.connection_grant.runtime_host_address, active.connection_grant.input_udp_port
        )
        .parse::<SocketAddr>()?;
        let input_token = active.connection_grant.token.parse::<SessionToken>()?;
        let launch_media = should_launch_media(
            target.stop_session_on_exit,
            config.no_media,
            config.joined_media,
        );
        let mut media = if !launch_media {
            None
        } else {
            match spawn_ffplay(&config.ffplay_path, active.connection_grant.media_udp_port) {
                Ok(child) => Some(child),
                Err(error) => {
                    if target.stop_session_on_exit {
                        let _ = request_stop(&client, &config.control_plane_url, &active.id);
                    }
                    return Err(error.into());
                }
            }
        };

        println!(
            "Playing {} as player {} through host {}. Press Esc to return to browsing.",
            active.game_id, target.player_number, active.runtime_host_id
        );
        if !target.stop_session_on_exit && !config.joined_media {
            println!(
                "Joined seats run input-only by default; watch the existing session media window or pass --joined-media on a separate display/host."
            );
        } else if config.no_media {
            println!("Media disabled by --no-media; sending input only.");
        }
        let runtime_ended = Arc::new(AtomicBool::new(false));
        let monitor = spawn_session_monitor(
            client.clone(),
            config.control_plane_url.clone(),
            active.id.clone(),
            Arc::clone(&runtime_ended),
        );
        let mut stopped = || {
            runtime_ended.load(Ordering::Acquire)
                || media
                    .as_mut()
                    .and_then(|child| child.try_wait().ok().flatten())
                    .is_some()
        };
        let input_exit = if let Some(duration) = config.play_for {
            run_automated_controller(
                input_destination,
                input_token,
                target.player_number,
                duration,
                &mut stopped,
            )
        } else {
            run_controller(
                input_destination,
                Some(input_token),
                target.player_number,
                target.stop_session_on_exit,
                config.debug_input,
                &mut stopped,
            )
        }?;

        if target.stop_session_on_exit && !runtime_ended.load(Ordering::Acquire) {
            request_stop(&client, &config.control_plane_url, &active.id)?;
        } else if !target.stop_session_on_exit {
            match input_exit {
                InputExit::UserRequested | InputExit::Completed => {
                    release_player_slot(
                        &client,
                        &config.control_plane_url,
                        &active.id,
                        target.player_number,
                        &config.seat_id,
                    )?;
                }
                InputExit::ExternallyStopped => {
                    disconnect_player_slot(
                        &client,
                        &config.control_plane_url,
                        &active.id,
                        target.player_number,
                        &config.seat_id,
                    )?;
                }
            }
        }
        runtime_ended.store(true, Ordering::Release);
        let _ = monitor.join();
        stop_media(&mut media);

        if target.stop_session_on_exit {
            let final_session = wait_for_terminal(&client, &config.control_plane_url, &active.id)?;
            println!(
                "Session {} ended in state {:?}; returning to browsing.",
                final_session.id, final_session.state
            );
        } else {
            println!(
                "Left session {} as player {}; returning to browsing.",
                active.id, target.player_number
            );
        }
        if one_shot {
            return Ok(());
        }
    }
}

fn fetch_available_games(
    client: &Client,
    control_plane_url: &str,
) -> Result<Vec<CatalogGame>, Box<dyn std::error::Error>> {
    let catalog = client
        .get(format!("{control_plane_url}/api/v1/games"))
        .send()?
        .error_for_status()?
        .json::<CatalogGameList>()?;
    let mut games = catalog
        .games
        .into_iter()
        .filter(|game| {
            game.availability
                .iter()
                .any(|entry| entry.runtime_host_status == RuntimeHostStatus::Online)
        })
        .collect::<Vec<_>>();
    sort_games_for_browsing(&mut games);
    Ok(games)
}

fn fetch_active_sessions(
    client: &Client,
    control_plane_url: &str,
) -> Result<Vec<SessionSummary>, Box<dyn std::error::Error>> {
    let sessions = client
        .get(format!("{control_plane_url}/api/v1/active-sessions"))
        .send()?
        .error_for_status()?
        .json::<SessionSummaryList>()?;
    Ok(sessions.sessions)
}

fn print_active_sessions(
    sessions: &[SessionSummary],
    games: &[CatalogGame],
    control_plane_url: &str,
) {
    if sessions.is_empty() {
        return;
    }

    println!("\nActive sessions:");
    for line in active_session_lines(sessions, games, control_plane_url, unix_time_ms()) {
        println!("{line}");
    }
    println!(
        "  Join an open or same-seat disconnected slot with j<session-number>.<player-number>, for example j1.2."
    );
    println!(
        "  Spectate a session with s<session-number>, for example s1. Spectating opens media only."
    );
}

fn active_session_lines(
    sessions: &[SessionSummary],
    games: &[CatalogGame],
    control_plane_url: &str,
    now_unix_ms: u64,
) -> Vec<String> {
    let mut lines = Vec::new();
    for (index, session) in sessions.iter().enumerate() {
        let game_name = games
            .iter()
            .find(|game| game.id == session.game_id)
            .map(|game| game.display_name.as_str())
            .unwrap_or(&session.game_id);
        lines.push(format!(
            "  {}. {} ({}) on {} [{:?}]",
            index + 1,
            game_name,
            session.game_id,
            session.runtime_host_id,
            session.state
        ));
        lines.push(format!(
            "     {}",
            describe_player_slots(&session.player_slots)
        ));
        if session.active_spectator_count > 0 {
            lines.push(format!(
                "     {} active spectator{}",
                session.active_spectator_count,
                if session.active_spectator_count == 1 {
                    ""
                } else {
                    "s"
                }
            ));
        }
        lines.push(format!(
            "     preview: {}",
            describe_preview(session, control_plane_url, now_unix_ms)
        ));
    }
    lines
}

fn describe_preview(session: &SessionSummary, control_plane_url: &str, now_unix_ms: u64) -> String {
    let mut description = describe_preview_status(session.preview_status).to_owned();
    if let Some(path) = session.preview_asset_path.as_deref() {
        description.push_str(" at ");
        description.push_str(path);
        description.push_str(" (");
        description.push_str(&asset_url(control_plane_url, path));
        description.push(')');
    }
    if let Some(updated_unix_ms) = session.preview_updated_unix_ms {
        description.push_str(" updated ");
        description.push_str(&describe_preview_age(now_unix_ms, updated_unix_ms));
        description.push_str(" ago");
    }
    description
}

fn describe_preview_age(now_unix_ms: u64, updated_unix_ms: u64) -> String {
    let age_ms = now_unix_ms.saturating_sub(updated_unix_ms);
    if age_ms < 1_000 {
        format!("{age_ms}ms")
    } else if age_ms < 60_000 {
        format!("{}s", age_ms / 1_000)
    } else if age_ms < 3_600_000 {
        format!("{}m", age_ms / 60_000)
    } else {
        format!("{}h", age_ms / 3_600_000)
    }
}

fn asset_url(control_plane_url: &str, asset_path: &str) -> String {
    format!(
        "{}/api/v1/assets/{}",
        control_plane_url.trim_end_matches('/'),
        percent_encode_asset_path(asset_path)
    )
}

fn percent_encode_asset_path(path: &str) -> String {
    let mut encoded = String::new();
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'/') {
            encoded.push(byte as char);
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    encoded
}

fn describe_preview_status(status: PreviewStatus) -> &'static str {
    match status {
        PreviewStatus::Unavailable => "unavailable",
        PreviewStatus::ArtworkAvailable => "artwork available",
        PreviewStatus::StillAvailable => "still preview available",
        PreviewStatus::StaleAvailable => "stale preview available",
        PreviewStatus::SpectatorAvailable => "spectator available",
    }
}

fn describe_player_slots(slots: &[PlayerSlot]) -> String {
    if slots.is_empty() {
        return "player slots unavailable".to_owned();
    }
    slots
        .iter()
        .map(|slot| {
            let label = player_slot_label(slot);
            match slot.state {
                PlayerSlotState::Open => format!("{label} open"),
                PlayerSlotState::Reserved => describe_claimed_slot(&label, "reserved", slot),
                PlayerSlotState::Occupied => describe_claimed_slot(&label, "occupied", slot),
                PlayerSlotState::Disconnected => {
                    describe_claimed_slot(&label, "disconnected", slot)
                }
            }
        })
        .collect::<Vec<_>>()
        .join("; ")
}

fn player_slot_label(slot: &PlayerSlot) -> String {
    if slot.presentation.label.trim().is_empty() || slot.presentation.label == "Player" {
        format!("P{}", slot.player_number)
    } else if let Some(position) = slot.presentation.position.as_deref()
        && !position.trim().is_empty()
        && !slot.presentation.label.contains(position)
    {
        format!("{position} {}", slot.presentation.label)
    } else {
        slot.presentation.label.clone()
    }
}

fn describe_claimed_slot(label: &str, state: &str, slot: &PlayerSlot) -> String {
    match slot.seat_id.as_deref() {
        Some(seat_id) => format!("{label} {state} by {seat_id}"),
        None => format!("{label} {state}"),
    }
}

fn select_browse_action(
    sessions: &[SessionSummary],
    games: &[CatalogGame],
    seat_id: &str,
    control_plane_url: &str,
) -> Result<BrowseSelection, Box<dyn std::error::Error>> {
    if games.is_empty() {
        return Err("no games are currently available on an online runtime host".into());
    }

    print_browse_catalog(sessions, games, control_plane_url);
    print!("Choose a game number, j<session>.<player>, s<session>, or q to quit: ");
    io::stdout().flush()?;
    let mut selection = String::new();
    io::stdin().read_line(&mut selection)?;
    let selection = selection.trim();
    if selection.eq_ignore_ascii_case("q") {
        return Ok(BrowseSelection::Quit);
    }
    if let Some((session_index, player_number)) = parse_reservation_selection(selection) {
        let Some(session) = sessions.get(session_index.saturating_sub(1)) else {
            return Err("session selection is outside the displayed range".into());
        };
        let Some(slot) = session
            .player_slots
            .iter()
            .find(|slot| slot.player_number == player_number)
        else {
            return Err("selected player slot does not exist".into());
        };
        if !slot_is_joinable_by_seat(slot, seat_id) {
            return Err("selected player slot is not open or reconnectable by this seat".into());
        }
        let player_number = u8::try_from(player_number)
            .map_err(|_| "selected player number is outside the supported range")?;
        return Ok(BrowseSelection::JoinSlot(PlayTarget {
            session_id: session.id.clone(),
            player_number,
            stop_session_on_exit: false,
        }));
    }
    if let Some(session_index) = parse_spectate_selection(selection) {
        let Some(session) = sessions.get(session_index.saturating_sub(1)) else {
            return Err("session selection is outside the displayed range".into());
        };
        return Ok(BrowseSelection::Spectate(session.id.clone()));
    }
    let index = selection
        .parse::<usize>()
        .map_err(|_| "selection must be a game number, reservation, spectator selection, or q")?;
    games
        .get(index.saturating_sub(1))
        .map(|game| BrowseSelection::StartGame(game.id.clone()))
        .ok_or_else(|| "game selection is outside the displayed range".into())
}

fn print_browse_catalog(
    sessions: &[SessionSummary],
    games: &[CatalogGame],
    control_plane_url: &str,
) {
    print_active_sessions(sessions, games, control_plane_url);
    println!("\nAvailable games:");
    for line in available_game_lines(games, control_plane_url) {
        println!("{line}");
    }
}

fn sort_games_for_browsing(games: &mut [CatalogGame]) {
    games.sort_by(|left, right| {
        game_sort_key(left)
            .cmp(&game_sort_key(right))
            .then_with(|| left.id.cmp(&right.id))
    });
}

fn game_sort_key(game: &CatalogGame) -> String {
    game.metadata
        .sort_title
        .as_deref()
        .unwrap_or(&game.display_name)
        .to_lowercase()
}

fn available_game_lines(games: &[CatalogGame], control_plane_url: &str) -> Vec<String> {
    let mut lines = Vec::new();
    for (index, game) in games.iter().enumerate() {
        lines.push(format!(
            "  {}. {} ({})",
            index + 1,
            game.display_name,
            game.id
        ));
        let details = game_detail_parts(game);
        if !details.is_empty() {
            lines.push(format!("     {}", details.join(" • ")));
        }
        if let Some(description) = game_summary_line(game.metadata.description.as_deref()) {
            lines.push(format!("     about: {description}"));
        }
        if let Some(control_notes) = game_summary_line(game.metadata.control_notes.as_deref()) {
            lines.push(format!("     controls: {control_notes}"));
        }
        let media = game_media_badges(&game.metadata);
        if !media.is_empty() {
            lines.push(format!("     media: {}", media.join(", ")));
        }
        if let Some(primary_asset) = primary_game_asset_path(&game.metadata) {
            lines.push(format!(
                "     primary image: {} ({})",
                primary_asset,
                asset_url(control_plane_url, primary_asset)
            ));
        }
    }
    lines
}

fn game_detail_parts(game: &CatalogGame) -> Vec<String> {
    let mut details = Vec::new();
    if let Some(genre) = game.metadata.genre.as_deref() {
        details.push(genre.to_owned());
    }
    if let Some(year) = game.metadata.release_year {
        details.push(year.to_string());
    }
    if let Some(manufacturer) = game.metadata.manufacturer.as_deref() {
        details.push(manufacturer.to_owned());
    }
    if let Some(players) = effective_player_count(game) {
        details.push(format!(
            "{} player{}",
            players,
            if players == 1 { "" } else { "s" }
        ));
    }
    details
}

fn game_summary_line(value: Option<&str>) -> Option<String> {
    let value = value?.trim();
    if value.is_empty() {
        return None;
    }
    let mut summary = value.replace(['\r', '\n', '\t'], " ");
    while summary.contains("  ") {
        summary = summary.replace("  ", " ");
    }
    const MAX_CHARS: usize = 120;
    if summary.chars().count() <= MAX_CHARS {
        return Some(summary);
    }
    let mut truncated: String = summary.chars().take(MAX_CHARS - 1).collect();
    truncated.push('…');
    Some(truncated)
}

fn effective_player_count(game: &CatalogGame) -> Option<u32> {
    game.metadata.player_count.or_else(|| {
        game.availability
            .iter()
            .filter(|entry| entry.runtime_host_status == RuntimeHostStatus::Online)
            .map(|entry| entry.profile.max_players)
            .max()
    })
}

fn game_media_badges(metadata: &GameMetadata) -> Vec<&'static str> {
    let mut media = Vec::new();
    if metadata.artwork_path.is_some() {
        media.push("artwork");
    }
    if metadata.marquee_path.is_some() {
        media.push("marquee");
    }
    if metadata.screenshot_path.is_some() {
        media.push("screenshot");
    }
    if metadata.logo_path.is_some() {
        media.push("logo");
    }
    media
}

fn primary_game_asset_path(metadata: &GameMetadata) -> Option<&str> {
    metadata
        .screenshot_path
        .as_deref()
        .or(metadata.artwork_path.as_deref())
        .or(metadata.marquee_path.as_deref())
        .or(metadata.logo_path.as_deref())
}

fn slot_is_joinable_by_seat(slot: &PlayerSlot, seat_id: &str) -> bool {
    matches!(slot.state, PlayerSlotState::Open)
        || (matches!(slot.state, PlayerSlotState::Disconnected)
            && slot.seat_id.as_deref() == Some(seat_id))
}

fn should_launch_media(starts_session: bool, no_media: bool, joined_media: bool) -> bool {
    !no_media && (starts_session || joined_media)
}

fn validate_requested_game(
    games: &[CatalogGame],
    game_id: String,
) -> Result<String, Box<dyn std::error::Error>> {
    if games.iter().any(|game| game.id == game_id) {
        Ok(game_id)
    } else {
        Err(format!("game '{game_id}' is not currently available").into())
    }
}

fn parse_reservation_selection(selection: &str) -> Option<(usize, u32)> {
    let selection = selection.trim();
    let rest = selection
        .strip_prefix('j')
        .or_else(|| selection.strip_prefix('J'))?;
    let (session, player) = rest.split_once('.')?;
    let session_index = session.parse::<usize>().ok()?;
    let player_number = player.parse::<u32>().ok()?;
    if session_index == 0 || player_number == 0 {
        return None;
    }
    Some((session_index, player_number))
}

fn parse_spectate_selection(selection: &str) -> Option<usize> {
    let selection = selection.trim();
    let rest = selection
        .strip_prefix('s')
        .or_else(|| selection.strip_prefix('S'))?;
    let session_index = rest.parse::<usize>().ok()?;
    (session_index > 0).then_some(session_index)
}

fn create_session(
    client: &Client,
    config: &SeatConfig,
    game_id: &str,
) -> Result<Session, Box<dyn std::error::Error>> {
    Ok(client
        .post(format!("{}/api/v1/sessions", config.control_plane_url))
        .json(&CreateSessionRequest {
            game_id: game_id.to_owned(),
            seat_id: config.seat_id.clone(),
            destination_address: config.destination_address.to_string(),
            media_transport: MediaTransport::UdpMpegTs,
        })
        .send()?
        .error_for_status()?
        .json()?)
}

fn reserve_player_slot(
    client: &Client,
    control_plane_url: &str,
    session_id: &str,
    player_number: u8,
    seat_id: &str,
) -> Result<Session, Box<dyn std::error::Error>> {
    Ok(client
        .post(format!(
            "{control_plane_url}/api/v1/sessions/{session_id}/player-slots/{player_number}/reserve"
        ))
        .json(&ReservePlayerSlotRequest {
            seat_id: seat_id.to_owned(),
        })
        .send()?
        .error_for_status()?
        .json()?)
}

fn release_player_slot(
    client: &Client,
    control_plane_url: &str,
    session_id: &str,
    player_number: u8,
    seat_id: &str,
) -> Result<Session, Box<dyn std::error::Error>> {
    Ok(client
        .post(format!(
            "{control_plane_url}/api/v1/sessions/{session_id}/player-slots/{player_number}/release"
        ))
        .json(&ReservePlayerSlotRequest {
            seat_id: seat_id.to_owned(),
        })
        .send()?
        .error_for_status()?
        .json()?)
}

fn disconnect_player_slot(
    client: &Client,
    control_plane_url: &str,
    session_id: &str,
    player_number: u8,
    seat_id: &str,
) -> Result<Session, Box<dyn std::error::Error>> {
    Ok(client
        .post(format!(
            "{control_plane_url}/api/v1/sessions/{session_id}/player-slots/{player_number}/disconnect"
        ))
        .json(&ReservePlayerSlotRequest {
            seat_id: seat_id.to_owned(),
        })
        .send()?
        .error_for_status()?
        .json()?)
}

fn connect_player_slot(
    client: &Client,
    control_plane_url: &str,
    session_id: &str,
    player_number: u8,
    seat_id: &str,
) -> Result<Session, Box<dyn std::error::Error>> {
    Ok(client
        .post(format!(
            "{control_plane_url}/api/v1/sessions/{session_id}/player-slots/{player_number}/connect"
        ))
        .json(&ReservePlayerSlotRequest {
            seat_id: seat_id.to_owned(),
        })
        .send()?
        .error_for_status()?
        .json()?)
}

fn create_spectator_grant(
    client: &Client,
    control_plane_url: &str,
    session_id: &str,
    seat_id: &str,
    destination_address: IpAddr,
) -> Result<SpectatorGrant, Box<dyn std::error::Error>> {
    Ok(client
        .post(format!(
            "{control_plane_url}/api/v1/sessions/{session_id}/spectators"
        ))
        .json(&CreateSpectatorGrantRequest {
            seat_id: seat_id.to_owned(),
            destination_address: destination_address.to_string(),
            media_transport: MediaTransport::UdpMpegTs,
        })
        .send()?
        .error_for_status()?
        .json()?)
}

fn release_spectator_grant(
    client: &Client,
    control_plane_url: &str,
    session_id: &str,
    grant_id: &str,
    seat_id: &str,
) -> Result<Session, Box<dyn std::error::Error>> {
    Ok(client
        .delete(format!(
            "{control_plane_url}/api/v1/sessions/{session_id}/spectators/{grant_id}"
        ))
        .json(&ReservePlayerSlotRequest {
            seat_id: seat_id.to_owned(),
        })
        .send()?
        .error_for_status()?
        .json()?)
}

fn get_session(
    client: &Client,
    control_plane_url: &str,
    session_id: &str,
) -> Result<Session, reqwest::Error> {
    client
        .get(format!("{control_plane_url}/api/v1/sessions/{session_id}"))
        .send()?
        .error_for_status()?
        .json()
}

fn wait_for_active(
    client: &Client,
    control_plane_url: &str,
    session_id: &str,
) -> Result<Session, Box<dyn std::error::Error>> {
    let started = Instant::now();
    loop {
        let session = get_session(client, control_plane_url, session_id)?;
        if session.state == SessionState::Active {
            return Ok(session);
        }
        if session.state.is_terminal() {
            return Err(format!(
                "session entered {:?}: {}",
                session.state,
                session
                    .failure_reason
                    .as_deref()
                    .unwrap_or("no reason reported")
            )
            .into());
        }
        if started.elapsed() >= SESSION_START_TIMEOUT {
            let _ = request_stop(client, control_plane_url, session_id);
            return Err("session start timed out after 30 seconds".into());
        }
        thread::sleep(SESSION_POLL_INTERVAL);
    }
}

fn spectate_session(
    client: &Client,
    config: &SeatConfig,
    session_id: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    if config.no_media {
        return Err("spectator mode requires media; remove --no-media".into());
    }
    let grant = create_spectator_grant(
        client,
        &config.control_plane_url,
        session_id,
        &config.seat_id,
        config.destination_address,
    )?;
    let active = wait_for_active(client, &config.control_plane_url, session_id)?;
    let mut media = spawn_ffplay(&config.ffplay_path, grant.media_udp_port)?;
    println!(
        "Spectating {} through host {} on media port {}. Press Esc to return to browsing.",
        active.game_id, grant.runtime_host_id, grant.media_udp_port
    );
    println!("Spectator mode opens media only; it does not reserve a player slot or send input.");

    let _raw_mode = RawMode::enter()?;
    loop {
        if media.try_wait()?.is_some() {
            break;
        }
        if event::poll(HEARTBEAT_INTERVAL)?
            && let Event::Key(key) = event::read()?
            && key.code == KeyCode::Esc
            && key.kind == KeyEventKind::Press
        {
            break;
        }
    }
    if media.try_wait()?.is_none() {
        let _ = media.kill();
    }
    let _ = media.wait();
    if let Err(error) = release_spectator_grant(
        client,
        &config.control_plane_url,
        &active.id,
        &grant.id,
        &config.seat_id,
    ) {
        eprintln!("Failed to release spectator grant {}: {error}", grant.id);
    }
    println!(
        "Stopped spectating session {}; returning to browsing.",
        active.id
    );
    Ok(())
}

fn wait_for_terminal(
    client: &Client,
    control_plane_url: &str,
    session_id: &str,
) -> Result<Session, Box<dyn std::error::Error>> {
    let started = Instant::now();
    loop {
        let session = get_session(client, control_plane_url, session_id)?;
        if session.state.is_terminal() {
            return Ok(session);
        }
        if started.elapsed() >= SESSION_START_TIMEOUT {
            return Err("session stop timed out after 30 seconds".into());
        }
        thread::sleep(SESSION_POLL_INTERVAL);
    }
}

fn request_stop(
    client: &Client,
    control_plane_url: &str,
    session_id: &str,
) -> Result<Session, reqwest::Error> {
    client
        .post(format!(
            "{control_plane_url}/api/v1/sessions/{session_id}/stop"
        ))
        .send()?
        .error_for_status()?
        .json()
}

fn spawn_session_monitor(
    client: Client,
    control_plane_url: String,
    session_id: String,
    ended: Arc<AtomicBool>,
) -> thread::JoinHandle<()> {
    thread::spawn(move || {
        while !ended.load(Ordering::Acquire) {
            match get_session(&client, &control_plane_url, &session_id) {
                Ok(session) if session.state.is_terminal() => {
                    ended.store(true, Ordering::Release);
                    break;
                }
                Ok(_) => {}
                Err(error) => eprintln!("Session monitor request failed: {error}"),
            }
            thread::sleep(Duration::from_millis(250));
        }
    })
}

fn spawn_ffplay(path: &str, port: u16) -> io::Result<Child> {
    let source = format!("udp://0.0.0.0:{port}?fifo_size=1000000&overrun_nonfatal=1");
    Command::new(path)
        .args([
            "-f",
            "mpegts",
            "-fflags",
            "nobuffer",
            "-flags",
            "low_delay",
            "-framedrop",
            "-probesize",
            "32768",
            "-analyzeduration",
            "0",
            &source,
        ])
        .stdin(Stdio::null())
        .spawn()
}

fn stop_media(media: &mut Option<Child>) {
    let Some(mut child) = media.take() else {
        return;
    };
    if child.try_wait().ok().flatten().is_none() {
        let _ = child.kill();
    }
    let _ = child.wait();
}

fn run_controller<F>(
    destination: SocketAddr,
    input_token: Option<SessionToken>,
    player_slot: u8,
    send_stop_flag: bool,
    debug_input: bool,
    mut externally_stopped: F,
) -> Result<InputExit, Box<dyn std::error::Error>>
where
    F: FnMut() -> bool,
{
    let socket = UdpSocket::bind("0.0.0.0:0")?;
    socket.connect(destination)?;
    println!("4-Play seat input -> {destination}");
    println!("W/A/S/D move; J/K/L high attacks; M/,/. low attacks; 1 coin; 2 start");

    let _raw_mode = RawMode::enter()?;
    let mut held = HashSet::new();
    let mut sequence = 0_u32;
    let mut last_send = Instant::now() - HEARTBEAT_INTERVAL;
    let mut last_debug_state = None;

    loop {
        let wait = HEARTBEAT_INTERVAL.saturating_sub(last_send.elapsed());
        let mut changed = false;
        if event::poll(wait)?
            && let Event::Key(key) = event::read()?
        {
            if key.code == KeyCode::Esc && key.kind == KeyEventKind::Press {
                send_state(
                    &socket,
                    &held,
                    &mut sequence,
                    if send_stop_flag { FLAG_STOP } else { 0 },
                    player_slot,
                    input_token,
                )?;
                return Ok(InputExit::UserRequested);
            }
            changed = update_held_keys(&mut held, key);
        }
        if externally_stopped() {
            return Ok(InputExit::ExternallyStopped);
        }
        if changed || last_send.elapsed() >= HEARTBEAT_INTERVAL {
            let state = send_state(&socket, &held, &mut sequence, 0, player_slot, input_token)?;
            let debug_snapshot = DebugInputState::from(state);
            if debug_input && Some(debug_snapshot) != last_debug_state {
                println!("{}", debug_state(&held, state));
                last_debug_state = Some(debug_snapshot);
            }
            last_send = Instant::now();
        }
    }
}

fn run_automated_controller<F>(
    destination: SocketAddr,
    input_token: SessionToken,
    player_slot: u8,
    duration: Duration,
    mut externally_stopped: F,
) -> Result<InputExit, Box<dyn std::error::Error>>
where
    F: FnMut() -> bool,
{
    let socket = UdpSocket::bind("0.0.0.0:0")?;
    socket.connect(destination)?;
    let held = HashSet::new();
    let mut sequence = 0_u32;
    let started = Instant::now();
    while started.elapsed() < duration {
        if externally_stopped() {
            return Ok(InputExit::ExternallyStopped);
        }
        send_state(
            &socket,
            &held,
            &mut sequence,
            0,
            player_slot,
            Some(input_token),
        )?;
        thread::sleep(HEARTBEAT_INTERVAL);
    }
    Ok(InputExit::Completed)
}

fn parse_mode() -> Result<Mode, ModeError> {
    let mut args = env::args();
    let program = args.next().unwrap_or_else(|| "seat-input".into());
    parse_mode_from(
        program,
        args.collect::<Vec<_>>(),
        SeatEnvironment::from_process(),
    )
}

fn parse_mode_from(
    program: String,
    values: Vec<String>,
    environment: SeatEnvironment,
) -> Result<Mode, ModeError> {
    if values.len() == 1
        && let Ok(destination) = values[0].parse::<SocketAddr>()
    {
        return Ok(Mode::Direct(destination));
    }

    let mut control_plane_url = None;
    let mut seat_id = environment.seat_id.unwrap_or_else(|| "seat-dev".to_owned());
    let mut destination_address = environment.destination_address;
    let mut game_id = None;
    let mut ffplay_path = environment
        .ffplay_path
        .unwrap_or_else(|| "ffplay".to_owned());
    let mut no_media = false;
    let mut joined_media = false;
    let mut list_only = false;
    let mut play_for = None;
    let mut api_token = environment.api_token;
    let mut debug_input = false;
    let mut index = 0;
    while index < values.len() {
        let option = &values[index];
        let value = |index: &mut usize, option: &str| {
            *index += 1;
            values
                .get(*index)
                .cloned()
                .ok_or_else(|| ModeError::new(&program, format!("{option} requires a value")))
        };
        match option.as_str() {
            "--control-plane" => control_plane_url = Some(value(&mut index, option)?),
            "--seat-id" => seat_id = value(&mut index, option)?,
            "--destination-ip" => destination_address = Some(value(&mut index, option)?),
            "--game" => game_id = Some(value(&mut index, option)?),
            "--ffplay-path" => ffplay_path = value(&mut index, option)?,
            "--no-media" => no_media = true,
            "--joined-media" => joined_media = true,
            "--list-only" => list_only = true,
            "--debug-input" => debug_input = true,
            "--api-token" => api_token = Some(value(&mut index, option)?),
            "--play-for-ms" => {
                let raw = value(&mut index, option)?;
                let milliseconds = raw.parse::<u64>().map_err(|error| {
                    ModeError::new(&program, format!("invalid --play-for-ms value: {error}"))
                })?;
                play_for = Some(Duration::from_millis(milliseconds));
            }
            "--help" | "-h" => usage(&program),
            _ => {
                return Err(ModeError::new(
                    &program,
                    format!("unknown option: {option}"),
                ));
            }
        }
        index += 1;
    }
    let control_plane_url = control_plane_url.ok_or_else(|| {
        ModeError::new(
            &program,
            "missing --control-plane <url> for orchestrated seat mode",
        )
    })?;
    let destination_address = destination_address
        .ok_or_else(|| {
            ModeError::new(
                &program,
                "missing --destination-ip <seat-ip> or FOURPLAY_SEAT_ADDRESS",
            )
        })?
        .parse::<IpAddr>()
        .map_err(|error| {
            ModeError::new(
                &program,
                format!("invalid seat destination address: {error}"),
            )
        })?;
    let api_token = api_token.ok_or_else(|| {
        ModeError::new(
            &program,
            "missing --api-token <token> or FOURPLAY_SEAT_API_TOKEN",
        )
    })?;
    if api_token.len() < 16 {
        return Err(ModeError::new(
            &program,
            "seat API token must contain at least 16 characters",
        ));
    }
    if list_only && game_id.is_some() {
        return Err(ModeError::new(
            &program,
            "--list-only cannot be combined with --game",
        ));
    }
    Ok(Mode::Orchestrated(SeatConfig {
        control_plane_url: control_plane_url.trim_end_matches('/').to_owned(),
        seat_id,
        destination_address,
        game_id,
        ffplay_path,
        no_media,
        joined_media,
        list_only,
        play_for,
        api_token,
        debug_input,
    }))
}

fn usage(program: &str) -> ! {
    eprintln!("{}", usage_text(program));
    process::exit(2)
}

fn usage_text(program: &str) -> String {
    format!(
        "Usage:\n  {program} <runtime-address:input-port>\n  {program} --control-plane <url> --destination-ip <seat-ip> [--seat-id <id>] [--api-token <token>] [--game <id>] [--ffplay-path <path>] [--no-media] [--joined-media] [--list-only] [--debug-input] [--play-for-ms <milliseconds>]\n\nEnvironment:\n  FOURPLAY_SEAT_API_TOKEN     Seat control-plane bearer token; replaces --api-token.\n  FOURPLAY_SEAT_ID            Default seat identity; replaces --seat-id.\n  FOURPLAY_SEAT_ADDRESS       Default seat media destination IP; replaces --destination-ip.\n  FOURPLAY_FFPLAY_PATH        FFplay executable path; replaces --ffplay-path."
    )
}

fn usage_error(program: &str, message: &str) -> ! {
    eprintln!("Error: {message}\n");
    usage(program)
}

fn update_held_keys(held: &mut HashSet<KeyCode>, key: KeyEvent) -> bool {
    let code = normalize_key(key.code);
    if !is_control_key(code) {
        return false;
    }
    match key.kind {
        KeyEventKind::Press => held.insert(code),
        KeyEventKind::Release => held.remove(&code),
        KeyEventKind::Repeat => false,
    }
}

fn normalize_key(key: KeyCode) -> KeyCode {
    match key {
        KeyCode::Char(character) => KeyCode::Char(character.to_ascii_lowercase()),
        other => other,
    }
}

fn is_control_key(key: KeyCode) -> bool {
    matches!(
        key,
        KeyCode::Char('w' | 'a' | 's' | 'd' | 'j' | 'k' | 'l' | 'm' | ',' | '.' | '1' | '2')
    )
}

fn send_state(
    socket: &UdpSocket,
    held: &HashSet<KeyCode>,
    sequence: &mut u32,
    flags: u8,
    player_slot: u8,
    input_token: Option<SessionToken>,
) -> io::Result<ControllerState> {
    *sequence = sequence.wrapping_add(1);
    let state = state_from_keys(held, *sequence, flags, player_slot);
    if let Some(token) = input_token {
        socket.send(&AuthenticatedControllerState { token, state }.encode())?;
    } else {
        socket.send(&state.encode())?;
    }
    Ok(state)
}

fn state_from_keys(
    held: &HashSet<KeyCode>,
    sequence: u32,
    flags: u8,
    player_slot: u8,
) -> ControllerState {
    let is_held = |character| held.contains(&KeyCode::Char(character));
    let axis_x = (i16::from(is_held('d')) - i16::from(is_held('a'))) * i16::MAX;
    let axis_y = (i16::from(is_held('s')) - i16::from(is_held('w'))) * i16::MAX;
    let mut buttons = 0;
    for (key, mask) in [
        ('j', button::ACTION_1),
        ('k', button::ACTION_2),
        ('l', button::ACTION_3),
        ('m', button::ACTION_4),
        (',', button::ACTION_5),
        ('.', button::ACTION_6),
        ('1', button::COIN),
        ('2', button::START),
    ] {
        if is_held(key) {
            buttons |= mask;
        }
    }
    ControllerState {
        sequence,
        buttons,
        axis_x,
        axis_y,
        flags,
        player_slot,
    }
}

fn debug_state(held: &HashSet<KeyCode>, state: ControllerState) -> String {
    format!(
        "input seq={} axis=({}, {}) buttons=0x{:04x} keys={}",
        state.sequence,
        state.axis_x.signum(),
        state.axis_y.signum(),
        state.buttons,
        debug_keys(held)
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct DebugInputState {
    buttons: u16,
    axis_x: i16,
    axis_y: i16,
    flags: u8,
}

impl From<ControllerState> for DebugInputState {
    fn from(state: ControllerState) -> Self {
        Self {
            buttons: state.buttons,
            axis_x: state.axis_x,
            axis_y: state.axis_y,
            flags: state.flags,
        }
    }
}

fn debug_keys(held: &HashSet<KeyCode>) -> String {
    let keys = ['w', 'a', 's', 'd', 'j', 'k', 'l', 'm', ',', '.', '1', '2']
        .into_iter()
        .filter(|character| held.contains(&KeyCode::Char(*character)))
        .collect::<String>();
    if keys.is_empty() {
        "none".to_owned()
    } else {
        keys
    }
}

fn unix_time_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        .try_into()
        .unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simultaneous_keys_produce_combined_state() {
        let held = HashSet::from([
            KeyCode::Char('w'),
            KeyCode::Char('d'),
            KeyCode::Char('j'),
            KeyCode::Char('k'),
        ]);
        let state = state_from_keys(&held, 7, 0, 1);
        assert_eq!(state.axis_x, i16::MAX);
        assert_eq!(state.axis_y, -i16::MAX);
        assert_eq!(state.buttons, button::ACTION_1 | button::ACTION_2);
    }

    #[test]
    fn debug_state_lists_axis_buttons_and_keys() {
        let held = HashSet::from([KeyCode::Char('d'), KeyCode::Char('j')]);
        let state = state_from_keys(&held, 42, 0, 1);

        assert_eq!(
            debug_state(&held, state),
            "input seq=42 axis=(1, 0) buttons=0x0001 keys=dj"
        );
    }

    #[test]
    fn debug_state_names_neutral_keys_as_none() {
        let held = HashSet::new();
        let state = state_from_keys(&held, 43, 0, 1);

        assert_eq!(
            debug_state(&held, state),
            "input seq=43 axis=(0, 0) buttons=0x0000 keys=none"
        );
    }

    #[test]
    fn active_session_slots_are_described_for_browsing() {
        let slots = vec![
            PlayerSlot {
                player_number: 1,
                state: PlayerSlotState::Occupied,
                seat_id: Some("windows-seat-1".to_owned()),
                lease_expires_unix_ms: Some(123),
                presentation: control_protocol::PlayerSlotPresentation::default(),
            },
            PlayerSlot {
                player_number: 2,
                state: PlayerSlotState::Open,
                seat_id: None,
                lease_expires_unix_ms: None,
                presentation: control_protocol::PlayerSlotPresentation::default(),
            },
        ];

        assert_eq!(
            describe_player_slots(&slots),
            "P1 occupied by windows-seat-1; P2 open"
        );
    }

    #[test]
    fn active_session_slots_use_presentation_labels_when_available() {
        let slots = vec![PlayerSlot {
            player_number: 2,
            state: PlayerSlotState::Open,
            seat_id: None,
            lease_expires_unix_ms: None,
            presentation: control_protocol::PlayerSlotPresentation {
                label: "Donatello".to_owned(),
                position: Some("P2".to_owned()),
                character: Some("Donatello".to_owned()),
                artwork_path: None,
            },
        }];

        assert_eq!(describe_player_slots(&slots), "P2 Donatello open");
    }

    #[test]
    fn active_session_lines_include_spectator_counts() {
        let session = sample_session("tmnt", 1);
        let games = vec![sample_catalog_game("tmnt", "Teenage Mutant Ninja Turtles")];

        let lines = active_session_lines(&[session], &games, "http://control.test", 200_000);

        assert_eq!(
            lines,
            vec![
                "  1. Teenage Mutant Ninja Turtles (tmnt) on reference-linux [Active]".to_owned(),
                "     P1 occupied by windows-seat-1; P2 open".to_owned(),
                "     1 active spectator".to_owned(),
                "     preview: spectator available".to_owned(),
            ]
        );
    }

    #[test]
    fn available_game_lines_include_metadata_details_and_media_badges() {
        let mut game = sample_catalog_game("tmnt", "Teenage Mutant Ninja Turtles");
        game.metadata = GameMetadata {
            genre: Some("Beat 'em up".to_owned()),
            release_year: Some(1989),
            manufacturer: Some("Konami".to_owned()),
            player_count: Some(4),
            description: Some("Four-player arcade beat 'em up.".to_owned()),
            control_notes: Some("Jump and attack together for special moves.".to_owned()),
            marquee_path: Some("media/tmnt/marquee.png".to_owned()),
            screenshot_path: Some("media/tmnt/screenshot.png".to_owned()),
            ..GameMetadata::default()
        };

        let lines = available_game_lines(&[game], "http://control.test");

        assert_eq!(
            lines,
            vec![
                "  1. Teenage Mutant Ninja Turtles (tmnt)".to_owned(),
                "     Beat 'em up • 1989 • Konami • 4 players".to_owned(),
                "     about: Four-player arcade beat 'em up.".to_owned(),
                "     controls: Jump and attack together for special moves.".to_owned(),
                "     media: marquee, screenshot".to_owned(),
                "     primary image: media/tmnt/screenshot.png (http://control.test/api/v1/assets/media/tmnt/screenshot.png)"
                    .to_owned(),
            ]
        );
    }

    #[test]
    fn available_game_lines_fall_back_to_runtime_player_count() {
        let game = sample_catalog_game("aliens", "Aliens");

        let lines = available_game_lines(&[game], "http://control.test");

        assert_eq!(
            lines,
            vec![
                "  1. Aliens (aliens)".to_owned(),
                "     2 players".to_owned(),
            ]
        );
    }

    #[test]
    fn primary_game_asset_prefers_screenshot_then_artwork() {
        let mut metadata = GameMetadata {
            artwork_path: Some("media/tmnt/artwork.png".to_owned()),
            marquee_path: Some("media/tmnt/marquee.png".to_owned()),
            ..GameMetadata::default()
        };
        assert_eq!(
            primary_game_asset_path(&metadata),
            Some("media/tmnt/artwork.png")
        );

        metadata.screenshot_path = Some("media/tmnt/screenshot.png".to_owned());
        assert_eq!(
            primary_game_asset_path(&metadata),
            Some("media/tmnt/screenshot.png")
        );
    }

    #[test]
    fn game_summary_lines_are_single_line_and_truncated() {
        let summary = game_summary_line(Some(
            "First line.\nSecond line with\tspacing that should be normalized before truncation because this description is intentionally long.",
        ))
        .unwrap();

        assert!(!summary.contains('\n'));
        assert!(!summary.contains('\t'));
        assert!(summary.ends_with('…'));
        assert_eq!(summary.chars().count(), 120);
    }

    #[test]
    fn games_sort_by_metadata_sort_title_then_id() {
        let mut games = vec![
            sample_catalog_game("tmnt", "Teenage Mutant Ninja Turtles"),
            sample_catalog_game("aliens", "Aliens"),
        ];
        games[0].metadata.sort_title = Some("Mutant Ninja Turtles".to_owned());
        games[1].metadata.sort_title = Some("Z Aliens".to_owned());

        sort_games_for_browsing(&mut games);

        assert_eq!(games[0].id, "tmnt");
        assert_eq!(games[1].id, "aliens");
    }

    #[test]
    fn active_session_lines_pluralize_spectator_counts() {
        let session = sample_session("aliens", 2);

        let lines = active_session_lines(&[session], &[], "http://control.test", 200_000);

        assert_eq!(
            lines,
            vec![
                "  1. aliens (aliens) on reference-linux [Active]".to_owned(),
                "     P1 occupied by windows-seat-1; P2 open".to_owned(),
                "     2 active spectators".to_owned(),
                "     preview: spectator available".to_owned(),
            ]
        );
    }

    #[test]
    fn active_session_lines_omit_zero_spectator_counts() {
        let session = sample_session("aliens", 0);

        let lines = active_session_lines(&[session], &[], "http://control.test", 200_000);

        assert_eq!(
            lines,
            vec![
                "  1. aliens (aliens) on reference-linux [Active]".to_owned(),
                "     P1 occupied by windows-seat-1; P2 open".to_owned(),
                "     preview: spectator available".to_owned(),
            ]
        );
    }

    #[test]
    fn active_session_lines_include_preview_asset_details_when_available() {
        let mut session = sample_session("tmnt", 0);
        session.preview_status = PreviewStatus::StillAvailable;
        session.preview_asset_path = Some("previews/session-one.bmp".to_owned());
        session.preview_updated_unix_ms = Some(123_456);

        let lines = active_session_lines(&[session], &[], "http://control.test", 125_456);

        assert_eq!(
            lines,
            vec![
                "  1. tmnt (tmnt) on reference-linux [Active]".to_owned(),
                "     P1 occupied by windows-seat-1; P2 open".to_owned(),
                "     preview: still preview available at previews/session-one.bmp (http://control.test/api/v1/assets/previews/session-one.bmp) updated 2s ago"
                    .to_owned(),
            ]
        );
    }

    #[test]
    fn preview_age_is_human_readable() {
        assert_eq!(describe_preview_age(1_500, 1_000), "500ms");
        assert_eq!(describe_preview_age(12_500, 1_000), "11s");
        assert_eq!(describe_preview_age(181_000, 1_000), "3m");
        assert_eq!(describe_preview_age(7_201_000, 1_000), "2h");
        assert_eq!(describe_preview_age(1_000, 2_000), "0ms");
    }

    #[test]
    fn asset_urls_percent_encode_paths() {
        assert_eq!(
            asset_url("http://control.test/", "media/TMNT marquee #1.png"),
            "http://control.test/api/v1/assets/media/TMNT%20marquee%20%231.png"
        );
    }

    #[test]
    fn missing_player_slots_are_reported_as_unavailable() {
        assert_eq!(describe_player_slots(&[]), "player slots unavailable");
    }

    #[test]
    fn open_slots_are_joinable() {
        let slot = PlayerSlot {
            player_number: 2,
            state: PlayerSlotState::Open,
            seat_id: None,
            lease_expires_unix_ms: None,
            presentation: control_protocol::PlayerSlotPresentation::default(),
        };

        assert!(slot_is_joinable_by_seat(&slot, "windows-seat-2"));
    }

    #[test]
    fn disconnected_slots_are_only_joinable_by_same_seat() {
        let slot = PlayerSlot {
            player_number: 2,
            state: PlayerSlotState::Disconnected,
            seat_id: Some("windows-seat-2".to_owned()),
            lease_expires_unix_ms: Some(123),
            presentation: control_protocol::PlayerSlotPresentation::default(),
        };

        assert!(slot_is_joinable_by_seat(&slot, "windows-seat-2"));
        assert!(!slot_is_joinable_by_seat(&slot, "windows-seat-3"));
    }

    #[test]
    fn occupied_slots_are_not_joinable() {
        let slot = PlayerSlot {
            player_number: 1,
            state: PlayerSlotState::Occupied,
            seat_id: Some("windows-seat-1".to_owned()),
            lease_expires_unix_ms: Some(123),
            presentation: control_protocol::PlayerSlotPresentation::default(),
        };

        assert!(!slot_is_joinable_by_seat(&slot, "windows-seat-2"));
    }

    #[test]
    fn media_launches_for_session_starters_by_default() {
        assert!(should_launch_media(true, false, false));
    }

    #[test]
    fn joined_seats_are_input_only_by_default() {
        assert!(!should_launch_media(false, false, false));
    }

    #[test]
    fn joined_media_can_be_requested_explicitly() {
        assert!(should_launch_media(false, false, true));
    }

    #[test]
    fn no_media_disables_starter_and_joined_media() {
        assert!(!should_launch_media(true, true, false));
        assert!(!should_launch_media(false, true, true));
    }

    #[test]
    fn state_from_keys_preserves_player_slot() {
        let state = state_from_keys(&HashSet::new(), 44, 0, 2);

        assert_eq!(state.player_slot, 2);
    }

    #[test]
    fn reservation_selection_uses_session_and_player_numbers() {
        assert_eq!(parse_reservation_selection("j1.2"), Some((1, 2)));
        assert_eq!(parse_reservation_selection("J12.4"), Some((12, 4)));
    }

    #[test]
    fn reservation_selection_rejects_invalid_values() {
        assert_eq!(parse_reservation_selection("1"), None);
        assert_eq!(parse_reservation_selection("j0.1"), None);
        assert_eq!(parse_reservation_selection("j1.0"), None);
        assert_eq!(parse_reservation_selection("j1"), None);
        assert_eq!(parse_reservation_selection("jone.two"), None);
    }

    #[test]
    fn spectator_selection_uses_session_number() {
        assert_eq!(parse_spectate_selection("s1"), Some(1));
        assert_eq!(parse_spectate_selection("S12"), Some(12));
    }

    #[test]
    fn spectator_selection_rejects_invalid_values() {
        assert_eq!(parse_spectate_selection("1"), None);
        assert_eq!(parse_spectate_selection("s0"), None);
        assert_eq!(parse_spectate_selection("s"), None);
        assert_eq!(parse_spectate_selection("sone"), None);
        assert_eq!(parse_spectate_selection("j1.2"), None);
    }

    #[test]
    fn orchestrated_mode_reports_missing_api_token_clearly() {
        let error = match parse_mode_from(
            "seat-input".to_owned(),
            vec![
                "--control-plane".to_owned(),
                "http://127.0.0.1:8080".to_owned(),
                "--destination-ip".to_owned(),
                "192.0.2.10".to_owned(),
            ],
            SeatEnvironment::default(),
        ) {
            Ok(_) => panic!("expected missing API token error"),
            Err(error) => error,
        };

        assert_eq!(
            error.message,
            "missing --api-token <token> or FOURPLAY_SEAT_API_TOKEN"
        );
    }

    #[test]
    fn orchestrated_mode_reports_missing_option_values_clearly() {
        let error = match parse_mode_from(
            "seat-input".to_owned(),
            vec!["--control-plane".to_owned()],
            SeatEnvironment::default(),
        ) {
            Ok(_) => panic!("expected missing value error"),
            Err(error) => error,
        };

        assert_eq!(error.message, "--control-plane requires a value");
    }

    #[test]
    fn orchestrated_mode_accepts_environment_defaults() {
        let mode = parse_mode_from(
            "seat-input".to_owned(),
            vec![
                "--control-plane".to_owned(),
                "http://127.0.0.1:8080".to_owned(),
            ],
            SeatEnvironment {
                seat_id: Some("windows-seat-3".to_owned()),
                destination_address: Some("192.0.2.10".to_owned()),
                ffplay_path: Some("ffplay-custom".to_owned()),
                api_token: Some("phase-1c-seat-token-2026".to_owned()),
            },
        )
        .unwrap();

        let Mode::Orchestrated(config) = mode else {
            panic!("expected orchestrated mode");
        };
        assert_eq!(config.seat_id, "windows-seat-3");
        assert_eq!(config.destination_address, IpAddr::from([192, 0, 2, 10]));
        assert_eq!(config.ffplay_path, "ffplay-custom");
        assert_eq!(config.api_token, "phase-1c-seat-token-2026");
        assert!(!config.list_only);
    }

    #[test]
    fn orchestrated_mode_accepts_list_only() {
        let mode = parse_mode_from(
            "seat-input".to_owned(),
            vec![
                "--control-plane".to_owned(),
                "http://127.0.0.1:8080".to_owned(),
                "--destination-ip".to_owned(),
                "192.0.2.10".to_owned(),
                "--api-token".to_owned(),
                "phase-1c-seat-token-2026".to_owned(),
                "--list-only".to_owned(),
            ],
            SeatEnvironment::default(),
        )
        .unwrap();

        let Mode::Orchestrated(config) = mode else {
            panic!("expected orchestrated mode");
        };
        assert!(config.list_only);
    }

    #[test]
    fn orchestrated_mode_rejects_list_only_with_game() {
        let error = match parse_mode_from(
            "seat-input".to_owned(),
            vec![
                "--control-plane".to_owned(),
                "http://127.0.0.1:8080".to_owned(),
                "--destination-ip".to_owned(),
                "192.0.2.10".to_owned(),
                "--api-token".to_owned(),
                "phase-1c-seat-token-2026".to_owned(),
                "--list-only".to_owned(),
                "--game".to_owned(),
                "tmnt".to_owned(),
            ],
            SeatEnvironment::default(),
        ) {
            Ok(_) => panic!("expected list-only conflict error"),
            Err(error) => error,
        };

        assert_eq!(error.message, "--list-only cannot be combined with --game");
    }

    #[test]
    fn usage_text_lists_orchestrated_environment_variables() {
        let text = usage_text("seat-input");

        assert!(text.contains("--list-only"));
        assert!(text.contains("FOURPLAY_SEAT_API_TOKEN"));
        assert!(text.contains("FOURPLAY_SEAT_ID"));
        assert!(text.contains("FOURPLAY_SEAT_ADDRESS"));
        assert!(text.contains("FOURPLAY_FFPLAY_PATH"));
    }

    fn sample_session(game_id: &str, active_spectator_count: u32) -> SessionSummary {
        SessionSummary {
            id: "session-1".to_owned(),
            game_id: game_id.to_owned(),
            runtime_host_id: "reference-linux".to_owned(),
            runtime_profile: sample_profile(),
            state: SessionState::Active,
            player_slots: vec![
                PlayerSlot {
                    player_number: 1,
                    state: PlayerSlotState::Occupied,
                    seat_id: Some("windows-seat-1".to_owned()),
                    lease_expires_unix_ms: Some(123),
                    presentation: control_protocol::PlayerSlotPresentation::default(),
                },
                PlayerSlot {
                    player_number: 2,
                    state: PlayerSlotState::Open,
                    seat_id: None,
                    lease_expires_unix_ms: None,
                    presentation: control_protocol::PlayerSlotPresentation::default(),
                },
            ],
            active_spectator_count,
            preview_status: PreviewStatus::SpectatorAvailable,
            preview_asset_path: None,
            preview_updated_unix_ms: None,
            updated_unix_ms: 101,
        }
    }

    fn sample_catalog_game(game_id: &str, display_name: &str) -> CatalogGame {
        CatalogGame {
            recent_sessions: 0,
            id: game_id.to_owned(),
            display_name: display_name.to_owned(),
            rom_name: game_id.to_owned(),
            metadata: control_protocol::GameMetadata::default(),
            availability: vec![control_protocol::GameAvailability {
                runtime_host_id: "reference-linux".to_owned(),
                runtime_host_status: RuntimeHostStatus::Online,
                profile: sample_profile(),
            }],
        }
    }

    fn sample_profile() -> control_protocol::GameRuntimeProfile {
        control_protocol::GameRuntimeProfile {
            width: 320,
            height: 224,
            refresh_hz: 60.0,
            rotation_degrees: 0,
            max_players: 2,
            buttons_per_player: 2,
            supports_save_state: true,
        }
    }
}
