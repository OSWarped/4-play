use std::{
    collections::{HashMap, HashSet},
    fs::{self, File},
    io,
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus, Stdio},
};

use control_protocol::RuntimeSessionAssignment;

use crate::webrtc::WebRtcSessionPublisherConfig;

#[derive(Debug, Clone)]
pub struct RuntimeAdapterConfig {
    pub session_runtime_path: PathBuf,
    pub mame_path: PathBuf,
    pub mame_ini_path: PathBuf,
    pub state_directory: PathBuf,
    pub preview_directory: PathBuf,
    pub preview_asset_prefix: String,
    pub preview_interval_ms: u64,
    pub preview_enabled: bool,
    pub startup_media_timeout_seconds: u64,
    pub webrtc_session_publishers: WebRtcSessionPublisherConfig,
}

impl RuntimeAdapterConfig {
    pub fn from_environment(
        mame_path: impl Into<PathBuf>,
        mame_ini_path: impl Into<PathBuf>,
    ) -> Self {
        let session_runtime_path = std::env::var_os("FOURPLAY_SESSION_RUNTIME_PATH")
            .map(PathBuf::from)
            .unwrap_or_else(default_session_runtime_path);
        let state_directory = std::env::var_os("FOURPLAY_RUNTIME_STATE_DIRECTORY")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/tmp/4play/host-agent"));
        let preview_directory = std::env::var_os("FOURPLAY_PREVIEW_DIRECTORY")
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("FOURPLAY_ASSET_ROOT")
                    .map(PathBuf::from)
                    .map(|root| root.join("previews"))
            })
            .unwrap_or_else(|| state_directory.join("previews"));
        let preview_asset_prefix = std::env::var("FOURPLAY_PREVIEW_ASSET_PREFIX")
            .ok()
            .and_then(|value| normalize_preview_asset_prefix(&value))
            .unwrap_or_else(|| "previews".to_owned());
        let preview_interval_ms = std::env::var("FOURPLAY_PREVIEW_INTERVAL_MS")
            .ok()
            .and_then(|value| value.parse::<u64>().ok())
            .unwrap_or(1_000);
        let preview_enabled =
            preview_enabled_value(std::env::var("FOURPLAY_PREVIEW_ENABLED").ok().as_deref());
        let startup_media_timeout_seconds = std::env::var("FOURPLAY_STARTUP_MEDIA_TIMEOUT_SECONDS")
            .ok()
            .and_then(|value| value.parse::<u64>().ok())
            .filter(|seconds| (1..=300).contains(seconds))
            .unwrap_or(30);
        Self {
            session_runtime_path,
            mame_path: mame_path.into(),
            mame_ini_path: mame_ini_path.into(),
            state_directory,
            preview_directory,
            preview_asset_prefix,
            preview_interval_ms,
            preview_enabled,
            startup_media_timeout_seconds,
            webrtc_session_publishers: WebRtcSessionPublisherConfig::from_environment(),
        }
    }
}

fn default_session_runtime_path() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|path| path.parent().map(|parent| parent.join("session-runtime")))
        .unwrap_or_else(|| PathBuf::from("session-runtime"))
}

pub struct RuntimeSupervisor {
    config: RuntimeAdapterConfig,
    processes: HashMap<String, ManagedRuntime>,
}

struct ManagedRuntime {
    child: Option<Child>,
    pid: u32,
    status_file: PathBuf,
    pid_file: PathBuf,
    spectator_ports_file: PathBuf,
    preview_image_file: Option<PathBuf>,
    webrtc_publisher_child: Option<Child>,
    webrtc_video_file: Option<PathBuf>,
    webrtc_audio_file: Option<PathBuf>,
    webrtc_answer_file: Option<PathBuf>,
}

struct WebRtcSessionRuntime {
    video_file: PathBuf,
    audio_file: PathBuf,
    answer_file: PathBuf,
    bind_address: String,
}

#[derive(Debug)]
pub enum RuntimeObservation {
    Starting,
    Active,
    Exited(String),
    Missing,
}

impl RuntimeSupervisor {
    pub fn new(config: RuntimeAdapterConfig) -> Self {
        Self {
            config,
            processes: HashMap::new(),
        }
    }

    pub fn active_count(&self) -> u32 {
        self.processes.len().try_into().unwrap_or(u32::MAX)
    }

    pub fn ensure_started(&mut self, assignment: &RuntimeSessionAssignment) -> io::Result<()> {
        if self.processes.contains_key(&assignment.session_id) {
            return Ok(());
        }
        fs::create_dir_all(&self.config.state_directory)?;
        if self.config.preview_enabled {
            fs::create_dir_all(&self.config.preview_directory)?;
        }
        let status_file = self.status_file(&assignment.session_id);
        let pid_file = self.pid_file(&assignment.session_id);
        let spectator_ports_file = self.spectator_ports_file(&assignment.session_id);
        let preview_image_file = self
            .config
            .preview_enabled
            .then(|| self.preview_image_file(&assignment.session_id));
        let webrtc_session = self.webrtc_session_runtime(assignment)?;
        write_spectator_ports(&spectator_ports_file, &assignment.spectator_media_ports)?;
        if let Some(pid) = read_live_pid(&pid_file, &assignment.session_id)? {
            let webrtc_publisher_child = if let Some(webrtc_session) = webrtc_session.as_ref() {
                self.start_webrtc_publisher(assignment, webrtc_session).ok()
            } else {
                None
            };
            self.processes.insert(
                assignment.session_id.clone(),
                ManagedRuntime {
                    child: None,
                    pid,
                    status_file,
                    pid_file,
                    spectator_ports_file,
                    preview_image_file,
                    webrtc_publisher_child,
                    webrtc_video_file: webrtc_session
                        .as_ref()
                        .map(|session| session.video_file.clone()),
                    webrtc_audio_file: webrtc_session
                        .as_ref()
                        .map(|session| session.audio_file.clone()),
                    webrtc_answer_file: webrtc_session
                        .as_ref()
                        .map(|session| session.answer_file.clone()),
                },
            );
            return Ok(());
        }
        remove_if_present(&status_file)?;
        remove_if_present(&pid_file)?;
        if let Some(preview_image_file) = preview_image_file.as_deref() {
            remove_if_present(preview_image_file)?;
        }
        if let Some(webrtc_session) = webrtc_session.as_ref() {
            prepare_webrtc_fifo(&webrtc_session.video_file)?;
            prepare_webrtc_fifo(&webrtc_session.audio_file)?;
            remove_if_present(&webrtc_session.answer_file)?;
        }
        let log_path = self
            .config
            .state_directory
            .join(format!("{}.log", assignment.session_id));
        let stdout = File::create(&log_path)?;
        let stderr = stdout.try_clone()?;
        let mut command = Command::new(&self.config.session_runtime_path);
        command
            .arg("--session-id")
            .arg(&assignment.session_id)
            .arg("--rom")
            .arg(&assignment.rom_name)
            .arg("--width")
            .arg(assignment.runtime_profile.width.to_string())
            .arg("--height")
            .arg(assignment.runtime_profile.height.to_string())
            .arg("--fps")
            .arg(assignment.runtime_profile.refresh_hz.to_string())
            .arg("--players")
            .arg(assignment.runtime_profile.max_players.to_string())
            .arg("--destination-ip")
            .arg(&assignment.destination_address)
            .arg("--udp-port")
            .arg(assignment.media_udp_port.to_string());
        for spectator_port in &assignment.spectator_media_ports {
            command
                .arg("--spectator-udp-port")
                .arg(spectator_port.to_string());
        }
        command
            .arg("--spectator-ports-file")
            .arg(&spectator_ports_file)
            .arg("--input-port")
            .arg(assignment.input_udp_port.to_string())
            .arg("--input-token")
            .arg(&assignment.input_token)
            .arg("--mame-path")
            .arg(&self.config.mame_path)
            .arg("--mame-ini-path")
            .arg(&self.config.mame_ini_path)
            .arg("--startup-media-timeout-seconds")
            .arg(self.config.startup_media_timeout_seconds.to_string())
            .arg("--status-file")
            .arg(&status_file)
            .stdin(Stdio::null())
            .stdout(Stdio::from(stdout))
            .stderr(Stdio::from(stderr));
        if let Some(preview_image_file) = preview_image_file.as_deref() {
            command
                .arg("--preview-image-path")
                .arg(preview_image_file)
                .arg("--preview-interval-ms")
                .arg(self.config.preview_interval_ms.to_string());
        }
        if let Some(webrtc_session) = webrtc_session.as_ref() {
            command
                .arg("--webrtc-video-path")
                .arg(&webrtc_session.video_file)
                .arg("--webrtc-audio-path")
                .arg(&webrtc_session.audio_file);
        }
        if assignment.runtime_profile.supports_save_state {
            command.arg("--autosave");
        }
        if input_debug_enabled() {
            command.arg("--debug-input");
        }
        let child = command.spawn()?;
        let pid = child.id();
        let webrtc_publisher_child = if let Some(webrtc_session) = webrtc_session.as_ref() {
            Some(self.start_webrtc_publisher(assignment, webrtc_session)?)
        } else {
            None
        };
        fs::write(&pid_file, format!("{pid}\n"))?;
        self.processes.insert(
            assignment.session_id.clone(),
            ManagedRuntime {
                child: Some(child),
                pid,
                status_file,
                pid_file,
                spectator_ports_file,
                preview_image_file,
                webrtc_publisher_child,
                webrtc_video_file: webrtc_session
                    .as_ref()
                    .map(|session| session.video_file.clone()),
                webrtc_audio_file: webrtc_session
                    .as_ref()
                    .map(|session| session.audio_file.clone()),
                webrtc_answer_file: webrtc_session
                    .as_ref()
                    .map(|session| session.answer_file.clone()),
            },
        );
        Ok(())
    }

    pub fn refresh_spectator_ports(
        &mut self,
        assignment: &RuntimeSessionAssignment,
    ) -> io::Result<()> {
        if let Some(process) = self.processes.get(&assignment.session_id) {
            write_spectator_ports(
                &process.spectator_ports_file,
                &assignment.spectator_media_ports,
            )?;
        }
        Ok(())
    }

    pub fn observe(&mut self, session_id: &str) -> io::Result<RuntimeObservation> {
        let Some(process) = self.processes.get_mut(session_id) else {
            return Ok(RuntimeObservation::Missing);
        };
        let exit = if let Some(child) = process.child.as_mut() {
            child.try_wait()?
        } else if process_matches_session(process.pid, session_id) {
            None
        } else {
            Some(synthetic_exit_status())
        };
        if let Some(status) = exit {
            let description = format_exit_status(status);
            stop_webrtc_publisher(process);
            cleanup_process_files(process);
            self.processes.remove(session_id);
            return Ok(RuntimeObservation::Exited(description));
        }
        let status = fs::read_to_string(&process.status_file).unwrap_or_default();
        if status.trim() == "active" {
            Ok(RuntimeObservation::Active)
        } else {
            Ok(RuntimeObservation::Starting)
        }
    }

    pub fn preview_asset_path(&self, session_id: &str) -> Option<String> {
        let process = self.processes.get(session_id)?;
        process
            .preview_image_file
            .as_ref()?
            .is_file()
            .then(|| format!("{}/{}.bmp", self.config.preview_asset_prefix, session_id))
    }

    pub fn request_stop(&mut self, session_id: &str) -> io::Result<()> {
        let Some(process) = self.processes.get(session_id) else {
            return Ok(());
        };
        if process.child.is_some() || process_matches_session(process.pid, session_id) {
            signal_terminate(process.pid)
        } else {
            Ok(())
        }
    }

    pub fn forget(&mut self, session_id: &str) {
        if let Some(mut process) = self.processes.remove(session_id) {
            if let Some(child) = process.child.as_mut() {
                let _ = child.try_wait();
            }
            stop_webrtc_publisher(&mut process);
            cleanup_process_files(&process);
        }
    }

    pub fn stop_unassigned(&mut self, assigned: &HashSet<String>) {
        let stale = self
            .processes
            .keys()
            .filter(|id| !assigned.contains(*id))
            .cloned()
            .collect::<Vec<_>>();
        for session_id in stale {
            let _ = self.request_stop(&session_id);
            self.forget(&session_id);
        }
    }

    pub fn stop_all(&mut self) {
        let sessions = self.processes.keys().cloned().collect::<Vec<_>>();
        for session_id in sessions {
            let _ = self.request_stop(&session_id);
            if let Some(process) = self.processes.get_mut(&session_id) {
                stop_webrtc_publisher(process);
            }
        }
    }

    fn status_file(&self, session_id: &str) -> PathBuf {
        self.config
            .state_directory
            .join(format!("{session_id}.status"))
    }

    fn pid_file(&self, session_id: &str) -> PathBuf {
        self.config
            .state_directory
            .join(format!("{session_id}.pid"))
    }

    fn spectator_ports_file(&self, session_id: &str) -> PathBuf {
        self.config
            .state_directory
            .join(format!("{session_id}.spectator-ports"))
    }

    fn preview_image_file(&self, session_id: &str) -> PathBuf {
        self.config
            .preview_directory
            .join(format!("{session_id}.bmp"))
    }

    fn webrtc_session_runtime(
        &self,
        assignment: &RuntimeSessionAssignment,
    ) -> io::Result<Option<WebRtcSessionRuntime>> {
        let config = &self.config.webrtc_session_publishers;
        if !config.enabled {
            return Ok(None);
        }
        let Some(bind_address) = config.bind_address_for_input(assignment.input_udp_port) else {
            return Err(io::Error::other(format!(
                "input port {} is outside WebRTC session publisher port mapping",
                assignment.input_udp_port
            )));
        };
        let directory = self
            .config
            .state_directory
            .join(format!("{}-webrtc", assignment.session_id));
        Ok(Some(WebRtcSessionRuntime {
            video_file: directory.join("video.raw"),
            audio_file: directory.join("audio.pcm"),
            answer_file: config
                .answer_directory
                .join(format!("{}.sdp", assignment.session_id)),
            bind_address,
        }))
    }

    fn start_webrtc_publisher(
        &self,
        assignment: &RuntimeSessionAssignment,
        session: &WebRtcSessionRuntime,
    ) -> io::Result<Child> {
        let config = &self.config.webrtc_session_publishers;
        if !config.script_path.is_file() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!(
                    "WebRTC raw-session publisher script was not found: {}",
                    config.script_path.display()
                ),
            ));
        }
        if let Some(parent) = session.answer_file.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)?;
        }
        let log_path = self
            .config
            .state_directory
            .join(format!("{}.webrtc.log", assignment.session_id));
        let stdout = File::create(&log_path)?;
        let stderr = stdout.try_clone()?;
        let mut command = Command::new(&config.python_path);
        command
            .arg(&config.script_path)
            .arg("--session-id")
            .arg(&assignment.session_id)
            .arg("--video-path")
            .arg(&session.video_file)
            .arg("--audio-path")
            .arg(&session.audio_file)
            .arg("--width")
            .arg(assignment.runtime_profile.width.to_string())
            .arg("--height")
            .arg(assignment.runtime_profile.height.to_string())
            .arg("--fps-num")
            .arg(fps_num(assignment.runtime_profile.refresh_hz).to_string())
            .arg("--fps-den")
            .arg("1000")
            .arg("--video-bitrate-kbps")
            .arg(webrtc_video_bitrate_kbps(&assignment.runtime_profile).to_string())
            .arg("--http-signal")
            .arg(&session.bind_address)
            .arg("--answer-file")
            .arg(&session.answer_file)
            .stdin(Stdio::null())
            .stdout(Stdio::from(stdout))
            .stderr(Stdio::from(stderr));
        if let Some(browser_host_ip) = &config.browser_host_ip {
            command.arg("--browser-host-ip").arg(browser_host_ip);
        }
        let child = command.spawn()?;
        println!(
            "Started WebRTC raw-session publisher pid={} session={} bind={}",
            child.id(),
            assignment.session_id,
            session.bind_address
        );
        Ok(child)
    }
}

fn webrtc_video_bitrate_kbps(profile: &control_protocol::GameRuntimeProfile) -> u32 {
    match profile.width.saturating_mul(profile.height) {
        0..=65_000 => 2_000,
        65_001..=130_000 => 3_000,
        _ => 4_000,
    }
}

fn input_debug_enabled() -> bool {
    input_debug_value_enabled(std::env::var("FOURPLAY_INPUT_DEBUG").ok().as_deref())
}

fn input_debug_value_enabled(value: Option<&str>) -> bool {
    value
        .map(|value| matches!(value, "1" | "true" | "TRUE" | "yes" | "YES" | "on" | "ON"))
        .unwrap_or(false)
}

fn preview_enabled_value(value: Option<&str>) -> bool {
    !matches!(
        value,
        Some("0" | "false" | "FALSE" | "no" | "NO" | "off" | "OFF")
    )
}

fn normalize_preview_asset_prefix(value: &str) -> Option<String> {
    let trimmed = value.trim().trim_matches(['/', '\\']);
    let valid = !trimmed.is_empty()
        && trimmed.len() <= 256
        && !trimmed.contains("..")
        && !trimmed.contains(':')
        && !trimmed.contains('\\')
        && !trimmed.chars().any(char::is_control);
    valid.then(|| trimmed.to_owned())
}

fn read_live_pid(path: &Path, session_id: &str) -> io::Result<Option<u32>> {
    let Some(contents) = fs::read_to_string(path).ok() else {
        return Ok(None);
    };
    let pid = contents
        .trim()
        .parse::<u32>()
        .map_err(|_| io::Error::other(format!("invalid runtime PID file: {}", path.display())))?;
    Ok(process_matches_session(pid, session_id).then_some(pid))
}

fn remove_if_present(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

fn cleanup_process_files(process: &ManagedRuntime) {
    let _ = remove_if_present(&process.pid_file);
    let _ = remove_if_present(&process.status_file);
    let _ = remove_if_present(&process.spectator_ports_file);
    if let Some(preview_image_file) = process.preview_image_file.as_deref() {
        let _ = remove_if_present(preview_image_file);
    }
    if let Some(webrtc_video_file) = process.webrtc_video_file.as_deref() {
        let _ = remove_if_present(webrtc_video_file);
    }
    if let Some(webrtc_audio_file) = process.webrtc_audio_file.as_deref() {
        let _ = remove_if_present(webrtc_audio_file);
    }
    if let Some(webrtc_answer_file) = process.webrtc_answer_file.as_deref() {
        let _ = remove_if_present(webrtc_answer_file);
    }
}

fn write_spectator_ports(path: &Path, ports: &[u16]) -> io::Result<()> {
    let body = ports
        .iter()
        .map(u16::to_string)
        .collect::<Vec<_>>()
        .join("\n");
    fs::write(
        path,
        if body.is_empty() {
            body
        } else {
            format!("{body}\n")
        },
    )
}

fn fps_num(refresh_hz: f64) -> u32 {
    (refresh_hz * 1000.0).round().clamp(1.0, u32::MAX as f64) as u32
}

fn stop_child(child: &mut Child) {
    if child.try_wait().ok().flatten().is_some() {
        return;
    }
    let _ = child.kill();
    let _ = child.wait();
}

fn stop_webrtc_publisher(process: &mut ManagedRuntime) {
    if let Some(child) = process.webrtc_publisher_child.as_mut() {
        stop_child(child);
    }
    process.webrtc_publisher_child = None;
}

fn prepare_webrtc_fifo(path: &Path) -> io::Result<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    remove_if_present(path)?;
    create_fifo(path)
}

#[cfg(unix)]
fn create_fifo(path: &Path) -> io::Result<()> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;

    let c_path = CString::new(path.as_os_str().as_bytes())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "FIFO path contains NUL"))?;
    let result = unsafe { libc::mkfifo(c_path.as_ptr(), 0o600) };
    if result == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

#[cfg(not(unix))]
fn create_fifo(_path: &Path) -> io::Result<()> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "WebRTC session raw FIFO creation is supported only on Unix hosts",
    ))
}

#[cfg(unix)]
fn process_exists(pid: u32) -> bool {
    let result = unsafe { libc::kill(pid as libc::pid_t, 0) };
    result == 0 || io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
}

#[cfg(unix)]
fn process_matches_session(pid: u32, session_id: &str) -> bool {
    if !process_exists(pid) {
        return false;
    }
    let Ok(command_line) = fs::read(format!("/proc/{pid}/cmdline")) else {
        return false;
    };
    let arguments = command_line
        .split(|byte| *byte == 0)
        .filter(|argument| !argument.is_empty())
        .collect::<Vec<_>>();
    arguments
        .windows(2)
        .any(|window| window[0] == b"--session-id" && window[1] == session_id.as_bytes())
}

#[cfg(not(unix))]
fn process_matches_session(_pid: u32, _session_id: &str) -> bool {
    false
}

#[cfg(unix)]
fn signal_terminate(pid: u32) -> io::Result<()> {
    let result = unsafe { libc::kill(pid as libc::pid_t, libc::SIGTERM) };
    if result == 0 || io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH) {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

#[cfg(not(unix))]
fn signal_terminate(_pid: u32) -> io::Result<()> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "runtime process signaling is currently supported only on Unix hosts",
    ))
}

#[cfg(unix)]
fn synthetic_exit_status() -> ExitStatus {
    use std::os::unix::process::ExitStatusExt;
    ExitStatus::from_raw(1 << 8)
}

#[cfg(windows)]
fn synthetic_exit_status() -> ExitStatus {
    use std::os::windows::process::ExitStatusExt;
    ExitStatus::from_raw(1)
}

fn format_exit_status(status: ExitStatus) -> String {
    match status.code() {
        Some(code) => format!("session runtime exited with code {code}"),
        None => format!("session runtime exited: {status}"),
    }
}

#[cfg(test)]
mod tests {
    use super::{input_debug_value_enabled, normalize_preview_asset_prefix, preview_enabled_value, webrtc_video_bitrate_kbps};
    use control_protocol::GameRuntimeProfile;

    fn profile(width: u32, height: u32) -> GameRuntimeProfile {
        GameRuntimeProfile {
            width, height, refresh_hz: 60.0, rotation_degrees: 0,
            max_players: 2, buttons_per_player: 3, supports_save_state: false,
        }
    }

    #[test]
    fn webrtc_bitrate_tracks_frame_size() {
        assert_eq!(webrtc_video_bitrate_kbps(&profile(256, 224)), 2_000);
        assert_eq!(webrtc_video_bitrate_kbps(&profile(384, 224)), 3_000);
        assert_eq!(webrtc_video_bitrate_kbps(&profile(512, 480)), 4_000);
    }

    #[test]
    fn input_debug_accepts_common_truthy_values() {
        for value in [
            Some("1"),
            Some("true"),
            Some("TRUE"),
            Some("yes"),
            Some("YES"),
            Some("on"),
            Some("ON"),
        ] {
            assert!(input_debug_value_enabled(value));
        }
    }

    #[test]
    fn input_debug_rejects_missing_or_false_values() {
        for value in [None, Some("0"), Some("false"), Some("off"), Some("")] {
            assert!(!input_debug_value_enabled(value));
        }
    }

    #[test]
    fn preview_asset_prefix_is_normalized_for_control_plane_assets() {
        assert_eq!(
            normalize_preview_asset_prefix("/runtime/previews/").as_deref(),
            Some("runtime/previews")
        );
        assert!(normalize_preview_asset_prefix("../previews").is_none());
        assert!(normalize_preview_asset_prefix("C:/previews").is_none());
        assert!(normalize_preview_asset_prefix("").is_none());
    }

    #[test]
    fn preview_enabled_defaults_on_and_accepts_common_off_values() {
        assert!(preview_enabled_value(None));
        assert!(preview_enabled_value(Some("true")));
        for value in [
            Some("0"),
            Some("false"),
            Some("FALSE"),
            Some("no"),
            Some("off"),
        ] {
            assert!(!preview_enabled_value(value));
        }
    }
}
