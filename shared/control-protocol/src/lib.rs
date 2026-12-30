use serde::{Deserialize, Serialize};

pub const API_VERSION: &str = "v1";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApiInfo {
    pub service: String,
    pub api_version: String,
}

impl ApiInfo {
    pub fn control_plane() -> Self {
        Self {
            service: "4-play-control-plane".to_owned(),
            api_version: API_VERSION.to_owned(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ServiceStatus {
    Ok,
    Ready,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatusResponse {
    pub status: ServiceStatus,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuntimeHostCapabilities {
    #[serde(default)]
    pub data_plane_address: String,
    pub operating_system: String,
    pub architecture: String,
    pub logical_cpu_count: u32,
    pub memory_bytes: u64,
    pub encoder_names: Vec<String>,
    pub emulator_adapters: Vec<String>,
    #[serde(default = "default_media_transports")]
    pub media_transports: Vec<MediaTransport>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaTransport {
    UdpMpegTs,
    WebRtc,
}

pub fn default_media_transport() -> MediaTransport {
    MediaTransport::UdpMpegTs
}

pub fn default_media_transports() -> Vec<MediaTransport> {
    vec![default_media_transport()]
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegisterRuntimeHost {
    pub display_name: String,
    pub agent_version: String,
    pub capabilities: RuntimeHostCapabilities,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuntimeHostHeartbeat {
    pub sequence: u64,
    pub active_session_count: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuntimeHostStatus {
    Online,
    Offline,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuntimeHost {
    pub id: String,
    pub display_name: String,
    pub agent_version: String,
    pub capabilities: RuntimeHostCapabilities,
    pub status: RuntimeHostStatus,
    pub last_seen_unix_ms: u64,
    pub heartbeat_sequence: u64,
    pub active_session_count: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuntimeHostList {
    pub hosts: Vec<RuntimeHost>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GameRuntimeProfile {
    pub width: u32,
    pub height: u32,
    pub refresh_hz: f64,
    pub rotation_degrees: u16,
    pub max_players: u32,
    pub buttons_per_player: u32,
    pub supports_save_state: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DiscoveredGame {
    pub id: String,
    pub display_name: String,
    pub rom_name: String,
    pub profile: GameRuntimeProfile,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RuntimeHostCatalog {
    pub games: Vec<DiscoveredGame>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GameMetadata {
    pub sort_title: Option<String>,
    pub description: Option<String>,
    pub genre: Option<String>,
    pub release_year: Option<u16>,
    pub manufacturer: Option<String>,
    pub player_count: Option<u32>,
    pub artwork_path: Option<String>,
    pub marquee_path: Option<String>,
    pub screenshot_path: Option<String>,
    pub logo_path: Option<String>,
    pub control_notes: Option<String>,
    /// Optional per-game output dimensions applied when a session is allocated.
    /// Both values must be present together; otherwise the discovered profile is used.
    #[serde(default)]
    pub stream_width: Option<u32>,
    #[serde(default)]
    pub stream_height: Option<u32>,
    #[serde(default)]
    pub player_slots: Vec<GamePlayerSlotMetadata>,
    /// Client V5 attract mode shows games with a priority first, lowest number
    /// first (1..=999); games without one follow the configured slide order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attract_priority: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GamePlayerSlotMetadata {
    pub player_number: u32,
    pub label: Option<String>,
    pub position: Option<String>,
    pub character: Option<String>,
    pub artwork_path: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GameAvailability {
    pub runtime_host_id: String,
    pub runtime_host_status: RuntimeHostStatus,
    pub profile: GameRuntimeProfile,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CatalogGame {
    pub id: String,
    pub display_name: String,
    pub rom_name: String,
    #[serde(default)]
    pub metadata: GameMetadata,
    pub availability: Vec<GameAvailability>,
    /// Sessions of this game that reached ready or active in the last 30 days,
    /// counted by the control plane: a popularity signal, never who played.
    /// Absent from an older control plane, so it reads as 0.
    #[serde(default)]
    pub recent_sessions: u32,
}

/// The window `CatalogGame::recent_sessions` counts over.
pub const RECENT_SESSIONS_WINDOW_MS: u64 = 30 * 24 * 60 * 60 * 1000;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CatalogGameList {
    pub games: Vec<CatalogGame>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateGameMetadataRequest {
    pub metadata: GameMetadata,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreateSessionRequest {
    pub game_id: String,
    pub seat_id: String,
    pub destination_address: String,
    #[serde(default = "default_media_transport")]
    pub media_transport: MediaTransport,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReservePlayerSlotRequest {
    pub seat_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreateSpectatorGrantRequest {
    pub seat_id: String,
    pub destination_address: String,
    #[serde(default = "default_media_transport")]
    pub media_transport: MediaTransport,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WebRtcSignalingGrant {
    pub offer_path: String,
    pub expires_unix_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectionGrant {
    pub token: String,
    pub expires_unix_ms: u64,
    pub runtime_host_id: String,
    pub runtime_host_address: String,
    #[serde(default = "default_media_transport")]
    pub media_transport: MediaTransport,
    pub media_udp_port: u16,
    pub input_udp_port: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub webrtc_signaling: Option<WebRtcSignalingGrant>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlayerSlotState {
    Open,
    Reserved,
    Occupied,
    Disconnected,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayerSlotPresentation {
    pub label: String,
    pub position: Option<String>,
    pub character: Option<String>,
    pub artwork_path: Option<String>,
}

impl Default for PlayerSlotPresentation {
    fn default() -> Self {
        Self {
            label: "Player".to_owned(),
            position: None,
            character: None,
            artwork_path: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayerSlot {
    pub player_number: u32,
    pub state: PlayerSlotState,
    pub seat_id: Option<String>,
    pub lease_expires_unix_ms: Option<u64>,
    #[serde(default)]
    pub presentation: PlayerSlotPresentation,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpectatorGrant {
    pub id: String,
    pub session_id: String,
    pub seat_id: String,
    pub destination_address: String,
    pub runtime_host_id: String,
    pub runtime_host_address: String,
    #[serde(default = "default_media_transport")]
    pub media_transport: MediaTransport,
    pub media_udp_port: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub webrtc_signaling: Option<WebRtcSignalingGrant>,
    pub expires_unix_ms: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WebRtcSeatRole {
    Player,
    Spectator,
    Producer,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WebRtcOfferRequest {
    pub seat_id: String,
    pub role: WebRtcSeatRole,
    pub sdp_offer: String,
    #[serde(default)]
    pub player_number: Option<u32>,
    #[serde(default)]
    pub spectator_grant_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WebRtcAnswerResponse {
    pub session_id: String,
    pub media_transport: MediaTransport,
    pub sdp_answer: String,
    pub expires_unix_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_peer_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WebRtcInputLeaseRequest {
    pub seat_id: String,
    pub peer_id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Session {
    pub id: String,
    pub game_id: String,
    pub seat_id: String,
    pub destination_address: String,
    pub runtime_host_id: String,
    pub runtime_profile: GameRuntimeProfile,
    pub state: SessionState,
    pub connection_grant: ConnectionGrant,
    #[serde(default)]
    pub player_slots: Vec<PlayerSlot>,
    #[serde(default)]
    pub active_spectator_count: u32,
    pub created_unix_ms: u64,
    pub updated_unix_ms: u64,
    pub failure_reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionList {
    pub sessions: Vec<Session>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PreviewStatus {
    Unavailable,
    ArtworkAvailable,
    StillAvailable,
    StaleAvailable,
    SpectatorAvailable,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionSummary {
    pub id: String,
    pub game_id: String,
    pub runtime_host_id: String,
    pub runtime_profile: GameRuntimeProfile,
    pub state: SessionState,
    #[serde(default)]
    pub player_slots: Vec<PlayerSlot>,
    #[serde(default)]
    pub active_spectator_count: u32,
    pub preview_status: PreviewStatus,
    pub preview_asset_path: Option<String>,
    #[serde(default)]
    pub preview_updated_unix_ms: Option<u64>,
    pub updated_unix_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionSummaryList {
    pub sessions: Vec<SessionSummary>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RuntimeSessionAssignment {
    pub session_id: String,
    pub game_id: String,
    pub rom_name: String,
    pub destination_address: String,
    #[serde(default = "default_media_transport")]
    pub media_transport: MediaTransport,
    pub media_udp_port: u16,
    #[serde(default)]
    pub spectator_media_ports: Vec<u16>,
    pub input_udp_port: u16,
    pub input_token: String,
    pub runtime_profile: GameRuntimeProfile,
    pub state: SessionState,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RuntimeSessionAssignmentList {
    pub sessions: Vec<RuntimeSessionAssignment>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateSessionState {
    pub state: SessionState,
    pub failure_reason: Option<String>,
    #[serde(default)]
    pub preview_asset_path: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrorResponse {
    pub code: String,
    pub message: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionState {
    Requested,
    Allocating,
    Starting,
    Ready,
    Active,
    Stopping,
    Stopped,
    AllocationFailed,
    LaunchFailed,
    RuntimeLost,
    Unhealthy,
    Terminated,
}

impl SessionState {
    pub fn is_terminal(self) -> bool {
        matches!(
            self,
            Self::Stopped
                | Self::AllocationFailed
                | Self::LaunchFailed
                | Self::RuntimeLost
                | Self::Terminated
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{
        API_VERSION, ApiInfo, ConnectionGrant, GameMetadata, GamePlayerSlotMetadata,
        GameRuntimeProfile, MediaTransport, PlayerSlot, PlayerSlotPresentation, PlayerSlotState,
        PreviewStatus, RuntimeHost, RuntimeHostCapabilities, RuntimeHostStatus, ServiceStatus,
        SessionState, SessionSummary, SpectatorGrant, StatusResponse, UpdateGameMetadataRequest,
        UpdateSessionState, WebRtcAnswerResponse, WebRtcOfferRequest, WebRtcSeatRole,
        WebRtcSignalingGrant,
    };

    #[test]
    fn session_states_use_stable_snake_case_names() {
        let encoded = serde_json::to_string(&SessionState::AllocationFailed).unwrap();
        assert_eq!(encoded, "\"allocation_failed\"");
        assert_eq!(
            serde_json::from_str::<SessionState>(&encoded).unwrap(),
            SessionState::AllocationFailed
        );
    }

    #[test]
    fn terminal_states_are_explicit() {
        assert!(SessionState::Stopped.is_terminal());
        assert!(SessionState::RuntimeLost.is_terminal());
        assert!(!SessionState::Active.is_terminal());
        assert!(!SessionState::Unhealthy.is_terminal());
    }

    #[test]
    fn api_and_status_payloads_are_serializable() {
        let info = ApiInfo::control_plane();
        assert_eq!(info.api_version, API_VERSION);
        assert_eq!(
            serde_json::to_value(StatusResponse {
                status: ServiceStatus::Ready,
            })
            .unwrap(),
            serde_json::json!({ "status": "ready" })
        );
    }

    #[test]
    fn spectator_grant_payload_has_stable_field_names() {
        let grant = SpectatorGrant {
            id: "grant-one".to_owned(),
            session_id: "session-one".to_owned(),
            seat_id: "seat-two".to_owned(),
            destination_address: "192.0.2.25".to_owned(),
            runtime_host_id: "reference-linux".to_owned(),
            runtime_host_address: "192.0.2.10".to_owned(),
            media_transport: MediaTransport::UdpMpegTs,
            media_udp_port: 41_001,
            webrtc_signaling: None,
            expires_unix_ms: 123_456,
        };

        let value = serde_json::to_value(grant).unwrap();
        assert_eq!(value["session_id"], "session-one");
        assert_eq!(value["media_transport"], "udp_mpeg_ts");
        assert_eq!(value["media_udp_port"], 41_001);
        assert_eq!(value["expires_unix_ms"], 123_456);
        assert!(value.get("webrtc_signaling").is_none());
    }

    #[test]
    fn webrtc_signaling_metadata_is_token_safe_and_optional() {
        let grant = ConnectionGrant {
            token: "private-input-token".to_owned(),
            expires_unix_ms: 123_456,
            runtime_host_id: "reference-linux".to_owned(),
            runtime_host_address: "192.0.2.10".to_owned(),
            media_transport: MediaTransport::WebRtc,
            media_udp_port: 41_000,
            input_udp_port: 42_000,
            webrtc_signaling: Some(WebRtcSignalingGrant {
                offer_path: "/api/v1/sessions/session-one/webrtc/offer".to_owned(),
                expires_unix_ms: 123_456,
            }),
        };

        let value = serde_json::to_value(&grant).unwrap();
        assert_eq!(
            value["webrtc_signaling"]["offer_path"],
            "/api/v1/sessions/session-one/webrtc/offer"
        );
        assert_eq!(value["webrtc_signaling"]["expires_unix_ms"], 123_456);

        let legacy: ConnectionGrant = serde_json::from_value(serde_json::json!({
            "token": "private-input-token",
            "expires_unix_ms": 123456,
            "runtime_host_id": "reference-linux",
            "runtime_host_address": "192.0.2.10",
            "media_udp_port": 41000,
            "input_udp_port": 42000
        }))
        .unwrap();
        assert_eq!(legacy.media_transport, MediaTransport::UdpMpegTs);
        assert_eq!(legacy.webrtc_signaling, None);
    }

    #[test]
    fn webrtc_offer_and_answer_payloads_have_stable_field_names() {
        let offer = WebRtcOfferRequest {
            seat_id: "windows-seat-2".to_owned(),
            role: WebRtcSeatRole::Spectator,
            sdp_offer: "v=0\r\nm=video 9 UDP/TLS/RTP/SAVPF 96\r\n".to_owned(),
            player_number: None,
            spectator_grant_id: Some("grant-one".to_owned()),
        };

        let offer_value = serde_json::to_value(offer).unwrap();
        assert_eq!(offer_value["seat_id"], "windows-seat-2");
        assert_eq!(offer_value["role"], "spectator");
        assert_eq!(offer_value["spectator_grant_id"], "grant-one");
        assert!(
            offer_value["sdp_offer"]
                .as_str()
                .unwrap()
                .starts_with("v=0")
        );

        let answer = WebRtcAnswerResponse {
            session_id: "session-one".to_owned(),
            media_transport: MediaTransport::WebRtc,
            sdp_answer: "v=0\r\nm=video 9 UDP/TLS/RTP/SAVPF 96\r\n".to_owned(),
            expires_unix_ms: 123_456,
            input_peer_id: None,
        };

        let answer_value = serde_json::to_value(answer).unwrap();
        assert_eq!(answer_value["session_id"], "session-one");
        assert_eq!(answer_value["media_transport"], "web_rtc");
        assert_eq!(answer_value["expires_unix_ms"], 123_456);
        assert!(
            answer_value["sdp_answer"]
                .as_str()
                .unwrap()
                .starts_with("v=0")
        );
    }

    #[test]
    fn media_transport_defaults_to_udp_mpegts_for_legacy_payloads() {
        let grant: SpectatorGrant = serde_json::from_value(serde_json::json!({
            "id": "grant-one",
            "session_id": "session-one",
            "seat_id": "seat-two",
            "destination_address": "192.0.2.25",
            "runtime_host_id": "reference-linux",
            "runtime_host_address": "192.0.2.10",
            "media_udp_port": 41001,
            "expires_unix_ms": 123456
        }))
        .unwrap();

        assert_eq!(grant.media_transport, MediaTransport::UdpMpegTs);
    }

    #[test]
    fn session_summary_payload_has_stable_field_names() {
        let summary = SessionSummary {
            id: "session-one".to_owned(),
            game_id: "tmnt".to_owned(),
            runtime_host_id: "reference-linux".to_owned(),
            runtime_profile: GameRuntimeProfile {
                width: 320,
                height: 224,
                refresh_hz: 60.0,
                rotation_degrees: 0,
                max_players: 4,
                buttons_per_player: 2,
                supports_save_state: true,
            },
            state: SessionState::Active,
            player_slots: Vec::new(),
            active_spectator_count: 1,
            preview_status: PreviewStatus::SpectatorAvailable,
            preview_asset_path: Some("media/tmnt/screenshot.svg".to_owned()),
            preview_updated_unix_ms: Some(123_450),
            updated_unix_ms: 123_456,
        };

        let value = serde_json::to_value(summary).unwrap();
        assert_eq!(value["id"], "session-one");
        assert_eq!(value["game_id"], "tmnt");
        assert_eq!(value["runtime_host_id"], "reference-linux");
        assert_eq!(value["state"], "active");
        assert_eq!(value["active_spectator_count"], 1);
        assert_eq!(value["preview_status"], "spectator_available");
        assert_eq!(value["preview_asset_path"], "media/tmnt/screenshot.svg");
        assert_eq!(value["preview_updated_unix_ms"], 123_450);
    }

    #[test]
    fn update_session_state_accepts_legacy_payloads_without_preview_paths() {
        let update: UpdateSessionState = serde_json::from_value(serde_json::json!({
            "state": "active",
            "failure_reason": null
        }))
        .unwrap();

        assert_eq!(update.state, SessionState::Active);
        assert_eq!(update.preview_asset_path, None);
    }

    #[test]
    fn player_slot_payload_has_stable_presentation_fields() {
        let slot = PlayerSlot {
            player_number: 2,
            state: PlayerSlotState::Open,
            seat_id: None,
            lease_expires_unix_ms: None,
            presentation: PlayerSlotPresentation {
                label: "Donatello".to_owned(),
                position: Some("P2".to_owned()),
                character: Some("Donatello".to_owned()),
                artwork_path: Some("media/tmnt/p2.svg".to_owned()),
            },
        };

        let value = serde_json::to_value(slot).unwrap();
        assert_eq!(value["player_number"], 2);
        assert_eq!(value["state"], "open");
        assert_eq!(value["presentation"]["label"], "Donatello");
        assert_eq!(value["presentation"]["position"], "P2");
        assert_eq!(value["presentation"]["character"], "Donatello");
        assert_eq!(value["presentation"]["artwork_path"], "media/tmnt/p2.svg");
    }

    #[test]
    fn game_metadata_without_attract_priority_reads_and_writes_without_it() {
        let metadata: GameMetadata = serde_json::from_str(r#"{"sort_title":"Aliens"}"#).unwrap();
        assert_eq!(metadata.attract_priority, None);
        let value = serde_json::to_value(&metadata).unwrap();
        assert!(value.get("attract_priority").is_none());
    }

    #[test]
    fn game_metadata_update_payload_has_stable_field_names() {
        let request = UpdateGameMetadataRequest {
            metadata: GameMetadata {
                sort_title: Some("Teenage Mutant Ninja Turtles".to_owned()),
                description: Some("Four-player arcade brawler.".to_owned()),
                genre: Some("Beat 'em up".to_owned()),
                release_year: Some(1989),
                manufacturer: Some("Konami".to_owned()),
                player_count: Some(4),
                artwork_path: Some("media/tmnt/artwork.png".to_owned()),
                marquee_path: Some("media/tmnt/marquee.png".to_owned()),
                screenshot_path: Some("media/tmnt/screen.png".to_owned()),
                logo_path: Some("media/tmnt/logo.png".to_owned()),
                control_notes: Some("Jump and attack.".to_owned()),
                stream_width: Some(320),
                stream_height: Some(224),
                player_slots: vec![GamePlayerSlotMetadata {
                    player_number: 2,
                    label: Some("Donatello".to_owned()),
                    position: Some("P2".to_owned()),
                    character: Some("Donatello".to_owned()),
                    artwork_path: Some("media/tmnt/p2.svg".to_owned()),
                }],
                attract_priority: Some(2),
            },
        };

        let value = serde_json::to_value(request).unwrap();
        assert_eq!(value["metadata"]["player_count"], 4);
        assert_eq!(value["metadata"]["attract_priority"], 2);
        assert_eq!(value["metadata"]["marquee_path"], "media/tmnt/marquee.png");
        assert_eq!(value["metadata"]["release_year"], 1989);
        assert_eq!(value["metadata"]["stream_width"], 320);
        assert_eq!(value["metadata"]["stream_height"], 224);
        assert_eq!(value["metadata"]["player_slots"][0]["player_number"], 2);
        assert_eq!(value["metadata"]["player_slots"][0]["label"], "Donatello");
    }

    #[test]
    fn runtime_host_payload_has_stable_field_names() {
        let host = RuntimeHost {
            id: "reference-linux".to_owned(),
            display_name: "Reference Linux Host".to_owned(),
            agent_version: "0.1.0".to_owned(),
            capabilities: RuntimeHostCapabilities {
                data_plane_address: "192.0.2.10".to_owned(),
                operating_system: "linux".to_owned(),
                architecture: "x86_64".to_owned(),
                logical_cpu_count: 4,
                memory_bytes: 16 * 1024 * 1024 * 1024,
                encoder_names: vec!["libx264".to_owned()],
                emulator_adapters: vec!["mame".to_owned()],
                media_transports: vec![MediaTransport::UdpMpegTs, MediaTransport::WebRtc],
            },
            status: RuntimeHostStatus::Online,
            last_seen_unix_ms: 1_000,
            heartbeat_sequence: 7,
            active_session_count: 2,
        };

        let value = serde_json::to_value(host).unwrap();
        assert_eq!(value["status"], "online");
        assert_eq!(value["heartbeat_sequence"], 7);
        assert_eq!(value["capabilities"]["emulator_adapters"][0], "mame");
        assert_eq!(value["capabilities"]["media_transports"][1], "web_rtc");
    }
}
