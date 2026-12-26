mod browser_seats;
mod wan_media;
/// Local deployment check only; never exposes credential contents or starts HTTP.
pub fn validate_wan_turn_systemd_credential() -> Result<(), String> {
    if std::env::var("FOURPLAY_WAN_TURN_CREDENTIAL").as_deref() != Ok("4play-turn.conf")
        || std::env::var_os("FOURPLAY_WAN_TURN_SECRET").is_some()
    {
        return Err(
            "Expected systemd TURN credential without a plaintext environment secret".into(),
        );
    }
    wan_media::WanMedia::from_environment()?
        .ok_or_else(|| "WAN TURN credential is not configured".to_string())
        .map(|_| ())
}
mod wan_testers;
pub use wan_testers::WanTesterConfig;
mod game_imports;
pub use game_imports::{GameImportConfig, with_game_imports};
mod store;
pub mod tester_access;
mod thegamesdb;
pub use browser_seats::{with_browser_seats, with_wan_browser_seats};
pub use thegamesdb::with_thegamesdb;
mod remote_admin;
pub use remote_admin::with_remote_admin;

use std::{
    net::{IpAddr, SocketAddr},
    path::{Component, Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use axum::{
    Extension, Json, Router,
    body::{Body, Bytes},
    extract::{ConnectInfo, DefaultBodyLimit, Path as AxumPath, State},
    http::{HeaderMap, Request, StatusCode, header::CONTENT_TYPE},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{delete, get, post},
};
use control_protocol::{
    ApiInfo, CatalogGame, CatalogGameList, CreateSessionRequest, CreateSpectatorGrantRequest,
    ErrorResponse, GameMetadata, MediaTransport, PlayerSlotState, PreviewStatus,
    RegisterRuntimeHost, ReservePlayerSlotRequest, RuntimeHost, RuntimeHostCatalog,
    RuntimeHostHeartbeat, RuntimeHostList, RuntimeSessionAssignmentList, ServiceStatus, Session,
    SessionList, SessionSummary, SessionSummaryList, SpectatorGrant, StatusResponse,
    UpdateGameMetadataRequest, UpdateSessionState, WebRtcAnswerResponse, WebRtcInputLeaseRequest,
    WebRtcOfferRequest, WebRtcSeatRole, WebRtcSignalingGrant,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use store::RuntimeHostStore;
pub use store::StoreError;

pub const DEFAULT_OFFLINE_AFTER: Duration = Duration::from_secs(15);
pub const DEFAULT_GRANT_TTL: Duration = Duration::from_secs(300);
/// How long a disconnected player slot is held for the same seat to reconnect.
pub const DEFAULT_RECONNECT_GRACE: Duration = DEFAULT_GRANT_TTL;
/// Longest reconnect grace the control plane accepts.
pub const MAX_RECONNECT_GRACE: Duration = Duration::from_secs(60 * 60);
pub const DEFAULT_PREVIEW_STALE_AFTER: Duration = Duration::from_secs(5);
const MAX_ASSET_UPLOAD_BYTES: usize = 10 * 1024 * 1024;
const MAX_WEBRTC_SDP_BYTES: usize = 256 * 1024;
const WEBRTC_PUBLISHER_TIMEOUT: Duration = Duration::from_secs(10);
const DEFAULT_WEBRTC_SESSION_PORT_START: u16 = 43_000;
const WEBRTC_INPUT_LEASE_MS: u64 = 60_000;
/// Presence lease a browser player's occupied slot receives on each successful
/// WebRTC offer or input-lease renewal. Browsers renew every 20 seconds, so this
/// tolerates two missed renewals before reconciliation starts reconnect grace.
const PLAYER_PRESENCE_LEASE_MS: u64 = WEBRTC_INPUT_LEASE_MS;
type BrowserConnectInfo = Option<Extension<ConnectInfo<SocketAddr>>>;
#[derive(Clone)]
struct WanMediaRequest {
    admission_hash: String,
}

fn browser_source_ip(peer: BrowserConnectInfo) -> Option<IpAddr> {
    let Extension(ConnectInfo(address)) = peer?;
    let ip = match address.ip() {
        IpAddr::V6(ip) => ip
            .to_ipv4_mapped()
            .map(IpAddr::V4)
            .unwrap_or(IpAddr::V6(ip)),
        ip => ip,
    };
    // Reverse proxies need an explicit trust policy; never guess from HTTP headers.
    (!ip.is_loopback() && !ip.is_unspecified() && !ip.is_multicast()).then_some(ip)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PortPoolConfig {
    pub media_port_start: u16,
    pub media_port_count: u16,
    pub input_port_start: u16,
    pub input_port_count: u16,
}

impl Default for PortPoolConfig {
    fn default() -> Self {
        Self {
            media_port_start: 41_000,
            media_port_count: 1_000,
            input_port_start: 42_000,
            input_port_count: 1_000,
        }
    }
}

#[derive(Clone)]
pub struct AppState {
    runtime_hosts: RuntimeHostStore,
    offline_after_ms: u64,
    grant_ttl_ms: u64,
    reconnect_grace_ms: u64,
    port_pools: PortPoolConfig,
    seat_api_token: String,
    runtime_host_api_token: String,
    asset_root: Option<PathBuf>,
    preview_stale_after_ms: u64,
    webrtc_test_pattern_publisher_url: Option<String>,
    webrtc_session_publisher_url_template: Option<String>,
}

impl AppState {
    async fn in_memory(offline_after: Duration) -> Result<Self, StoreError> {
        Ok(Self {
            runtime_hosts: RuntimeHostStore::in_memory().await?,
            offline_after_ms: duration_ms(offline_after),
            grant_ttl_ms: duration_ms(DEFAULT_GRANT_TTL),
            reconnect_grace_ms: duration_ms(DEFAULT_RECONNECT_GRACE),
            port_pools: PortPoolConfig::default(),
            seat_api_token: "test-seat-token".to_owned(),
            runtime_host_api_token: "test-runtime-host-token".to_owned(),
            asset_root: None,
            preview_stale_after_ms: duration_ms(DEFAULT_PREVIEW_STALE_AFTER),
            webrtc_test_pattern_publisher_url: None,
            webrtc_session_publisher_url_template: None,
        })
    }

    async fn persistent(
        path: impl AsRef<Path>,
        offline_after: Duration,
        seat_api_token: String,
        runtime_host_api_token: String,
        port_pools: PortPoolConfig,
        asset_root: Option<PathBuf>,
        preview_stale_after: Duration,
        webrtc_test_pattern_publisher_url: Option<String>,
        webrtc_session_publisher_url_template: Option<String>,
        reconnect_grace: Duration,
    ) -> Result<Self, StoreError> {
        Ok(Self {
            runtime_hosts: RuntimeHostStore::open(path).await?,
            offline_after_ms: duration_ms(offline_after),
            grant_ttl_ms: duration_ms(DEFAULT_GRANT_TTL),
            reconnect_grace_ms: duration_ms(reconnect_grace),
            port_pools,
            seat_api_token,
            runtime_host_api_token,
            asset_root,
            preview_stale_after_ms: duration_ms(preview_stale_after),
            webrtc_test_pattern_publisher_url,
            webrtc_session_publisher_url_template,
        })
    }
}

pub async fn app() -> Result<Router, StoreError> {
    Ok(app_with_state(
        AppState::in_memory(DEFAULT_OFFLINE_AFTER).await?,
    ))
}

pub async fn app_with_database(
    path: impl AsRef<Path>,
    offline_after: Duration,
) -> Result<Router, StoreError> {
    Ok(app_with_state(
        AppState::persistent(
            path,
            offline_after,
            "test-seat-token".to_owned(),
            "test-runtime-host-token".to_owned(),
            PortPoolConfig::default(),
            None,
            DEFAULT_PREVIEW_STALE_AFTER,
            None,
            None,
            DEFAULT_RECONNECT_GRACE,
        )
        .await?,
    ))
}

pub async fn app_with_database_and_tokens(
    path: impl AsRef<Path>,
    offline_after: Duration,
    seat_api_token: String,
    runtime_host_api_token: String,
) -> Result<Router, StoreError> {
    app_with_database_tokens_and_ports(
        path,
        offline_after,
        seat_api_token,
        runtime_host_api_token,
        PortPoolConfig::default(),
    )
    .await
}

pub async fn app_with_database_tokens_and_ports(
    path: impl AsRef<Path>,
    offline_after: Duration,
    seat_api_token: String,
    runtime_host_api_token: String,
    port_pools: PortPoolConfig,
) -> Result<Router, StoreError> {
    app_with_database_tokens_ports_and_assets(
        path,
        offline_after,
        seat_api_token,
        runtime_host_api_token,
        port_pools,
        None,
    )
    .await
}

pub async fn app_with_database_tokens_ports_and_assets(
    path: impl AsRef<Path>,
    offline_after: Duration,
    seat_api_token: String,
    runtime_host_api_token: String,
    port_pools: PortPoolConfig,
    asset_root: Option<PathBuf>,
) -> Result<Router, StoreError> {
    app_with_database_tokens_ports_assets_and_preview(
        path,
        offline_after,
        seat_api_token,
        runtime_host_api_token,
        port_pools,
        asset_root,
        DEFAULT_PREVIEW_STALE_AFTER,
    )
    .await
}

pub async fn app_with_database_tokens_ports_assets_and_preview(
    path: impl AsRef<Path>,
    offline_after: Duration,
    seat_api_token: String,
    runtime_host_api_token: String,
    port_pools: PortPoolConfig,
    asset_root: Option<PathBuf>,
    preview_stale_after: Duration,
) -> Result<Router, StoreError> {
    app_with_database_tokens_ports_assets_preview_and_webrtc(
        path,
        offline_after,
        seat_api_token,
        runtime_host_api_token,
        port_pools,
        asset_root,
        preview_stale_after,
        None,
        None,
        None,
    )
    .await
}

pub async fn app_with_database_tokens_ports_assets_preview_and_webrtc(
    path: impl AsRef<Path>,
    offline_after: Duration,
    seat_api_token: String,
    runtime_host_api_token: String,
    port_pools: PortPoolConfig,
    asset_root: Option<PathBuf>,
    preview_stale_after: Duration,
    webrtc_test_pattern_publisher_url: Option<String>,
    webrtc_session_publisher_url_template: Option<String>,
    session_reconcile: Option<SessionReconcileConfig>,
) -> Result<Router, StoreError> {
    app_with_database_tokens_ports_assets_preview_webrtc_and_reconnect_grace(
        path,
        offline_after,
        seat_api_token,
        runtime_host_api_token,
        port_pools,
        asset_root,
        preview_stale_after,
        webrtc_test_pattern_publisher_url,
        webrtc_session_publisher_url_template,
        session_reconcile,
        DEFAULT_RECONNECT_GRACE,
    )
    .await
}

/// Like [`app_with_database_tokens_ports_assets_preview_and_webrtc`], with an
/// explicit reconnect grace for disconnected player slots, used both when a
/// seat reports a disconnect and when reconciliation expires lapsed presence.
/// The grace must be greater than zero and at most [`MAX_RECONNECT_GRACE`].
#[allow(clippy::too_many_arguments)]
pub async fn app_with_database_tokens_ports_assets_preview_webrtc_and_reconnect_grace(
    path: impl AsRef<Path>,
    offline_after: Duration,
    seat_api_token: String,
    runtime_host_api_token: String,
    port_pools: PortPoolConfig,
    asset_root: Option<PathBuf>,
    preview_stale_after: Duration,
    webrtc_test_pattern_publisher_url: Option<String>,
    webrtc_session_publisher_url_template: Option<String>,
    session_reconcile: Option<SessionReconcileConfig>,
    reconnect_grace: Duration,
) -> Result<Router, StoreError> {
    let state = AppState::persistent(
        path,
        offline_after,
        seat_api_token,
        runtime_host_api_token,
        port_pools,
        asset_root,
        preview_stale_after,
        webrtc_test_pattern_publisher_url,
        webrtc_session_publisher_url_template,
        reconnect_grace,
    )
    .await?;
    if let Some(config) = session_reconcile {
        spawn_session_reconciler(&state, config);
    }
    Ok(app_with_state(state))
}

/// Timing for the control plane's periodic session reconciliation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SessionReconcileConfig {
    /// How often reconciliation runs.
    pub interval: Duration,
    /// How long a launch may sit in requested/allocating/starting/ready.
    /// Keep this above the host's startup media timeout.
    pub transition_timeout: Duration,
    /// How long a graceful stop may go unacknowledged before termination.
    pub stopping_timeout: Duration,
}

impl Default for SessionReconcileConfig {
    fn default() -> Self {
        Self {
            interval: Duration::from_secs(30),
            transition_timeout: Duration::from_secs(120),
            stopping_timeout: Duration::from_secs(120),
        }
    }
}

/// Millisecond timings one reconciliation pass uses. Reconnect grace comes from
/// the same setting that explicit disconnects use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ReconcileTimings {
    transition_timeout_ms: u64,
    stopping_timeout_ms: u64,
    disconnect_grace_ms: u64,
}

impl ReconcileTimings {
    fn new(state: &AppState, config: &SessionReconcileConfig) -> Self {
        Self {
            transition_timeout_ms: duration_ms(config.transition_timeout),
            stopping_timeout_ms: duration_ms(config.stopping_timeout),
            disconnect_grace_ms: state.reconnect_grace_ms,
        }
    }
}

/// Runs reconciliation in-process against the shared store, so it needs no
/// credential, loopback listener, or HTTP round trip.
fn spawn_session_reconciler(state: &AppState, config: SessionReconcileConfig) {
    let store = state.runtime_hosts.clone();
    let ReconcileTimings {
        transition_timeout_ms,
        stopping_timeout_ms,
        disconnect_grace_ms,
    } = ReconcileTimings::new(state, &config);
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(config.interval);
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            interval.tick().await;
            match store
                .reconcile_sessions(
                    unix_time_ms(),
                    transition_timeout_ms,
                    stopping_timeout_ms,
                    disconnect_grace_ms,
                )
                .await
            {
                Ok(summary) if !summary.is_empty() => eprintln!(
                    "session reconciliation: presence_expired={} stop_requested={} terminated={}",
                    summary.presence_expired, summary.stop_requested, summary.terminated
                ),
                Ok(_) => {}
                Err(error) => eprintln!("session reconciliation failed: {error}"),
            }
        }
    });
}

pub fn app_with_state(state: AppState) -> Router {
    let protected = Router::new()
        .merge(game_imports::routes())
        .merge(thegamesdb::routes())
        .route("/api/v1/runtime-hosts", get(list_runtime_hosts))
        .route("/api/v1/games", get(list_catalog_games))
        .route("/api/v1/games/{game_id}", get(get_catalog_game))
        .route(
            "/api/v1/games/{game_id}/metadata",
            get(get_game_metadata).put(update_game_metadata),
        )
        .route(
            "/api/v1/assets/{*asset_path}",
            get(get_asset)
                .put(put_asset)
                .layer(DefaultBodyLimit::max(MAX_ASSET_UPLOAD_BYTES)),
        )
        .route(
            "/api/v1/active-sessions",
            get(list_active_session_summaries),
        )
        .route("/api/v1/sessions", get(list_sessions).post(create_session))
        .route(
            "/api/v1/sessions/cleanup-stale",
            post(cleanup_stale_sessions),
        )
        .route(
            "/api/v1/experimental/webrtc/test-pattern/offer",
            post(signal_webrtc_test_pattern),
        )
        .route(
            "/api/v1/experimental/webrtc/status",
            get(get_webrtc_experimental_status),
        )
        .route(
            "/api/v1/sessions/{session_id}/webrtc/offer",
            post(signal_session_webrtc_offer),
        )
        .route(
            "/api/v1/sessions/{session_id}/player-slots/{player_number}/webrtc-input/lease",
            post(renew_webrtc_input_lease),
        )
        .route("/api/v1/sessions/{session_id}", get(get_session))
        .route(
            "/api/v1/sessions/{session_id}/notes",
            get(get_session_notes).put(update_session_notes),
        )
        .route(
            "/api/v1/sessions/{session_id}/spectators",
            post(create_spectator_grant),
        )
        .route(
            "/api/v1/sessions/{session_id}/spectators/{grant_id}",
            delete(release_spectator_grant),
        )
        .route(
            "/api/v1/sessions/{session_id}/player-slots/{player_number}/reserve",
            post(reserve_player_slot),
        )
        .route(
            "/api/v1/sessions/{session_id}/player-slots/{player_number}/connect",
            post(connect_player_slot),
        )
        .route(
            "/api/v1/sessions/{session_id}/player-slots/{player_number}/disconnect",
            post(disconnect_player_slot),
        )
        .route(
            "/api/v1/sessions/{session_id}/player-slots/{player_number}/release",
            post(release_player_slot),
        )
        .route(
            "/api/v1/sessions/{session_id}/stop",
            post(request_session_stop),
        )
        .route(
            "/api/v1/runtime-hosts/{host_id}",
            get(get_runtime_host).put(register_runtime_host),
        )
        .route(
            "/api/v1/runtime-hosts/{host_id}/heartbeat",
            post(record_runtime_host_heartbeat),
        )
        .route(
            "/api/v1/runtime-hosts/{host_id}/catalog",
            axum::routing::put(replace_runtime_host_catalog),
        )
        .route(
            "/api/v1/runtime-hosts/{host_id}/sessions",
            get(list_runtime_assignments),
        )
        .route(
            "/api/v1/runtime-hosts/{host_id}/sessions/{session_id}/state",
            axum::routing::put(update_runtime_session_state),
        )
        .route(
            "/api/v1/attract",
            get(get_attract_settings).put(update_attract_settings),
        )
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            require_api_auth,
        ));

    Router::new()
        .route("/health", get(health))
        .route("/ready", get(readiness))
        .route("/admin", get(admin_index))
        .route("/admin/", get(admin_index))
        .route("/admin/app.js", get(admin_script))
        .route("/admin/asset-upload.js", get(admin_asset_upload_script))
        .route("/admin/attract.js", get(admin_attract_script))
        .route("/admin/game-import.js", get(game_imports::script))
        .route(
            "/admin/metadata-provider.js",
            get(admin_metadata_provider_script),
        )
        .route("/admin/capture", get(admin_capture))
        .route("/admin/capture.js", get(admin_capture_script))
        .route("/admin/styles.css", get(admin_styles))
        .route("/admin/app-logo.png", get(admin_logo))
        .route("/client", get(client_index))
        .route("/client/", get(client_index))
        .route("/client/app.js", get(client_script))
        .route("/client/input.js", get(client_input_script))
        .route("/client/media.js", get(client_media_script))
        .route("/client/spectator.js", get(client_spectator_script))
        .route("/client/carousel.js", get(client_carousel_script))
        .route("/client/styles.css", get(client_styles))
        .route("/webrtc-test", get(webrtc_test_index))
        .route("/webrtc-test/", get(webrtc_test_index))
        .route("/webrtc-test/app.js", get(webrtc_test_script))
        .route("/webrtc-test/styles.css", get(webrtc_test_styles))
        .route("/api/v1", get(api_info))
        .merge(protected)
        .with_state(state)
}

async fn require_api_auth(
    State(state): State<AppState>,
    headers: HeaderMap,
    request: Request<axum::body::Body>,
    next: Next,
) -> Result<Response, ApiError> {
    let token = headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "));
    let authenticated = token.is_some_and(|token| {
        constant_time_equal(token, &state.seat_api_token)
            || constant_time_equal(token, &state.runtime_host_api_token)
    });
    if !authenticated {
        return Err(ApiError::new(
            StatusCode::UNAUTHORIZED,
            "authentication_required",
            "a valid seat or runtime-host bearer token is required",
        ));
    }
    Ok(next.run(request).await)
}

fn constant_time_equal(candidate: &str, expected: &str) -> bool {
    if candidate.len() != expected.len() {
        return false;
    }
    candidate
        .bytes()
        .zip(expected.bytes())
        .fold(0_u8, |difference, (candidate, expected)| {
            difference | (candidate ^ expected)
        })
        == 0
}

async fn health() -> Json<StatusResponse> {
    Json(StatusResponse {
        status: ServiceStatus::Ok,
    })
}

async fn readiness(State(state): State<AppState>) -> Result<Json<StatusResponse>, ApiError> {
    state.runtime_hosts.ping().await.map_err(ApiError::store)?;
    Ok(Json(StatusResponse {
        status: ServiceStatus::Ready,
    }))
}

async fn api_info() -> Json<ApiInfo> {
    Json(ApiInfo::control_plane())
}

async fn admin_index() -> Response {
    static_response(
        "text/html; charset=utf-8",
        include_str!("../static/admin/index.html"),
    )
}

async fn admin_script() -> Response {
    static_response(
        "text/javascript; charset=utf-8",
        include_str!("../static/admin/app.js"),
    )
}

async fn admin_asset_upload_script() -> Response {
    static_response(
        "text/javascript; charset=utf-8",
        include_str!("../static/admin/asset-upload.js"),
    )
}

async fn admin_attract_script() -> Response {
    static_response(
        "text/javascript; charset=utf-8",
        include_str!("../static/admin/attract.js"),
    )
}

async fn admin_metadata_provider_script() -> Response {
    static_response(
        "text/javascript; charset=utf-8",
        include_str!("../static/admin/metadata-provider.js"),
    )
}

async fn admin_capture() -> Response {
    static_response(
        "text/html; charset=utf-8",
        include_str!("../static/admin/capture.html"),
    )
}

async fn admin_capture_script() -> Response {
    static_response(
        "text/javascript; charset=utf-8",
        include_str!("../static/admin/capture.js"),
    )
}

async fn admin_styles() -> Response {
    static_response(
        "text/css; charset=utf-8",
        include_str!("../static/admin/styles.css"),
    )
}

async fn admin_logo() -> Response {
    (
        [("content-type", "image/png")],
        Body::from(include_bytes!("../static/client-v5/app-logo.png").as_slice()),
    )
        .into_response()
}

async fn client_index() -> Response {
    static_response(
        "text/html; charset=utf-8",
        include_str!("../static/client/index.html"),
    )
}

async fn client_script() -> Response {
    static_response(
        "text/javascript; charset=utf-8",
        include_str!("../static/client/app.js"),
    )
}

async fn client_styles() -> Response {
    static_response(
        "text/css; charset=utf-8",
        include_str!("../static/client/styles.css"),
    )
}

async fn client_input_script() -> Response {
    static_response(
        "text/javascript; charset=utf-8",
        include_str!("../static/client/input.js"),
    )
}

async fn client_media_script() -> Response {
    static_response(
        "text/javascript; charset=utf-8",
        include_str!("../static/client/media.js"),
    )
}

async fn client_spectator_script() -> Response {
    static_response(
        "text/javascript; charset=utf-8",
        include_str!("../static/client/spectator.js"),
    )
}

async fn client_carousel_script() -> Response {
    static_response(
        "text/javascript; charset=utf-8",
        include_str!("../static/client/carousel.js"),
    )
}

async fn webrtc_test_index() -> Response {
    static_response(
        "text/html; charset=utf-8",
        include_str!("../static/webrtc-test/index.html"),
    )
}

async fn webrtc_test_script() -> Response {
    static_response(
        "text/javascript; charset=utf-8",
        include_str!("../static/webrtc-test/app.js"),
    )
}

async fn webrtc_test_styles() -> Response {
    static_response(
        "text/css; charset=utf-8",
        include_str!("../static/webrtc-test/styles.css"),
    )
}

fn static_response(content_type: &'static str, body: &'static str) -> Response {
    ([(CONTENT_TYPE, content_type)], Body::from(body)).into_response()
}

async fn list_runtime_hosts(
    State(state): State<AppState>,
) -> Result<Json<RuntimeHostList>, ApiError> {
    let hosts = state
        .runtime_hosts
        .list(unix_time_ms(), state.offline_after_ms)
        .await
        .map_err(ApiError::store)?;
    Ok(Json(RuntimeHostList { hosts }))
}

async fn get_runtime_host(
    State(state): State<AppState>,
    AxumPath(host_id): AxumPath<String>,
) -> Result<Json<RuntimeHost>, ApiError> {
    state
        .runtime_hosts
        .get(host_id, unix_time_ms(), state.offline_after_ms)
        .await
        .map(Json)
        .map_err(ApiError::store)
}

async fn register_runtime_host(
    State(state): State<AppState>,
    AxumPath(host_id): AxumPath<String>,
    Json(registration): Json<RegisterRuntimeHost>,
) -> Result<(StatusCode, Json<RuntimeHost>), ApiError> {
    validate_host_id(&host_id)?;
    validate_registration(&registration)?;

    let (created, host) = state
        .runtime_hosts
        .upsert_registration(host_id, registration, unix_time_ms())
        .await
        .map_err(ApiError::store)?;
    let status = if created {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    Ok((status, Json(host)))
}

async fn record_runtime_host_heartbeat(
    State(state): State<AppState>,
    AxumPath(host_id): AxumPath<String>,
    Json(heartbeat): Json<RuntimeHostHeartbeat>,
) -> Result<Json<RuntimeHost>, ApiError> {
    state
        .runtime_hosts
        .heartbeat(host_id, heartbeat, unix_time_ms())
        .await
        .map(Json)
        .map_err(ApiError::store)
}

async fn replace_runtime_host_catalog(
    State(state): State<AppState>,
    AxumPath(host_id): AxumPath<String>,
    Json(catalog): Json<RuntimeHostCatalog>,
) -> Result<Json<RuntimeHostCatalog>, ApiError> {
    validate_catalog(&catalog)?;
    state
        .runtime_hosts
        .replace_host_catalog(host_id, catalog.clone())
        .await
        .map_err(ApiError::store)?;
    Ok(Json(catalog))
}

async fn list_catalog_games(
    State(state): State<AppState>,
) -> Result<Json<CatalogGameList>, ApiError> {
    let games = state
        .runtime_hosts
        .list_catalog(unix_time_ms(), state.offline_after_ms)
        .await
        .map_err(ApiError::store)?;
    Ok(Json(CatalogGameList { games }))
}

async fn get_catalog_game(
    State(state): State<AppState>,
    AxumPath(game_id): AxumPath<String>,
) -> Result<Json<CatalogGame>, ApiError> {
    state
        .runtime_hosts
        .get_catalog_game(game_id, unix_time_ms(), state.offline_after_ms)
        .await
        .map(Json)
        .map_err(ApiError::store)
}

async fn get_game_metadata(
    State(state): State<AppState>,
    AxumPath(game_id): AxumPath<String>,
) -> Result<Json<GameMetadata>, ApiError> {
    state
        .runtime_hosts
        .get_game_metadata(game_id)
        .await
        .map(Json)
        .map_err(ApiError::store)
}

async fn update_game_metadata(
    State(state): State<AppState>,
    AxumPath(game_id): AxumPath<String>,
    Json(request): Json<UpdateGameMetadataRequest>,
) -> Result<Json<CatalogGame>, ApiError> {
    validate_game_metadata(&request.metadata)?;
    state
        .runtime_hosts
        .update_game_metadata(game_id, request.metadata)
        .await
        .map(Json)
        .map_err(ApiError::store)
}

async fn get_asset(
    State(state): State<AppState>,
    AxumPath(asset_path): AxumPath<String>,
) -> Result<Response, ApiError> {
    let Some(asset_root) = state.asset_root.as_ref() else {
        return Err(ApiError::new(
            StatusCode::NOT_FOUND,
            "asset_root_not_configured",
            "asset serving is not configured",
        ));
    };
    let relative_path = safe_relative_asset_path(&asset_path)?;
    let full_path = asset_root.join(&relative_path);
    if relative_path.starts_with("thumbnails") {
        generate_thumbnail_if_needed(asset_root, &relative_path).await;
    }
    let bytes = tokio::fs::read(&full_path).await.map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            ApiError::new(
                StatusCode::NOT_FOUND,
                "asset_not_found",
                "asset was not found",
            )
        } else {
            ApiError::new(
                StatusCode::INTERNAL_SERVER_ERROR,
                "asset_read_failed",
                "asset could not be read",
            )
        }
    })?;
    let cache_control = if relative_path.starts_with("thumbnails") {
        "private, max-age=86400"
    } else {
        "private, max-age=300"
    };
    Ok((
        [
            (CONTENT_TYPE, content_type_for_asset(&relative_path)),
            (axum::http::header::CACHE_CONTROL, cache_control),
        ],
        Body::from(bytes),
    )
        .into_response())
}

async fn generate_thumbnail_if_needed(asset_root: &Path, relative_path: &Path) {
    let Ok(thumbnail_relative) = relative_path.strip_prefix("thumbnails") else {
        return;
    };
    let Some(thumbnail_name) = thumbnail_relative.file_name().and_then(|name| name.to_str()) else {
        return;
    };
    let Some(source_name) = thumbnail_name.strip_suffix(".webp") else {
        return;
    };
    if source_name.is_empty() {
        return;
    }
    let mut source_relative = thumbnail_relative.to_path_buf();
    source_relative.set_file_name(source_name);
    let source = asset_root.join(source_relative);
    let destination = asset_root.join(relative_path);
    let Ok(source_metadata) = tokio::fs::metadata(&source).await else {
        return;
    };
    if !source_metadata.is_file() || source_metadata.len() > MAX_ASSET_UPLOAD_BYTES as u64 {
        return;
    }
    if let Ok(destination_metadata) = tokio::fs::metadata(&destination).await
        && destination_metadata.is_file()
        && destination_metadata.len() > 0
        && destination_metadata.modified().ok() >= source_metadata.modified().ok()
    {
        return;
    }
    let Some(parent) = destination.parent() else {
        return;
    };
    if tokio::fs::create_dir_all(parent).await.is_err() {
        return;
    }
    let temporary = parent.join(format!(".thumbnail-{}.webp", uuid::Uuid::new_v4()));
    let status = tokio::process::Command::new("ffmpeg")
        .args(["-v", "error", "-nostdin", "-y", "-i"])
        .arg(&source)
        .args([
            "-vf",
            "scale=480:360:force_original_aspect_ratio=decrease",
            "-frames:v",
            "1",
            "-c:v",
            "libwebp",
            "-quality",
            "72",
            "-compression_level",
            "6",
        ])
        .arg(&temporary)
        .status()
        .await;
    if status.is_ok_and(|status| status.success())
        && tokio::fs::metadata(&temporary)
            .await
            .is_ok_and(|metadata| metadata.len() > 0)
    {
        let _ = tokio::fs::rename(&temporary, &destination).await;
    } else {
        let _ = tokio::fs::remove_file(&temporary).await;
    }
}

async fn put_asset(
    State(state): State<AppState>,
    AxumPath(asset_path): AxumPath<String>,
    body: Bytes,
) -> Result<Response, ApiError> {
    let Some(asset_root) = state.asset_root.as_ref() else {
        return Err(ApiError::new(
            StatusCode::NOT_FOUND,
            "asset_root_not_configured",
            "asset serving is not configured",
        ));
    };
    if body.is_empty() {
        return Err(ApiError::bad_request(
            "empty_asset",
            "asset upload body must not be empty",
        ));
    }
    if body.len() > MAX_ASSET_UPLOAD_BYTES {
        return Err(ApiError::bad_request(
            "asset_too_large",
            "asset upload body exceeds the maximum allowed size",
        ));
    }
    let relative_path = safe_relative_asset_path(&asset_path)?;
    let full_path = asset_root.join(relative_path);
    if let Some(parent) = full_path.parent() {
        tokio::fs::create_dir_all(parent).await.map_err(|_| {
            ApiError::new(
                StatusCode::INTERNAL_SERVER_ERROR,
                "asset_write_failed",
                "asset directory could not be created",
            )
        })?;
    }
    tokio::fs::write(&full_path, body).await.map_err(|_| {
        ApiError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "asset_write_failed",
            "asset could not be written",
        )
    })?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

async fn create_session(
    State(state): State<AppState>,
    wan: Option<Extension<WanMediaRequest>>,
    Json(request): Json<CreateSessionRequest>,
) -> Result<(StatusCode, Json<Session>), ApiError> {
    validate_session_request(&request)?;
    let now = unix_time_ms();
    let session = state
        .runtime_hosts
        .allocate_session(
            uuid::Uuid::new_v4().to_string(),
            uuid::Uuid::new_v4().to_string(),
            request,
            now,
            now.saturating_add(state.grant_ttl_ms),
            state.offline_after_ms,
            state.port_pools.media_port_start,
            state.port_pools.media_port_count,
            state.port_pools.input_port_start,
            state.port_pools.input_port_count,
            wan.is_some(),
        )
        .await
        .map_err(ApiError::store)?;
    Ok((
        StatusCode::CREATED,
        Json(attach_webrtc_signaling_to_session(&state, session)),
    ))
}

async fn list_sessions(State(state): State<AppState>) -> Result<Json<SessionList>, ApiError> {
    state
        .runtime_hosts
        .list_sessions()
        .await
        .map(|sessions| {
            Json(SessionList {
                sessions: sessions
                    .into_iter()
                    .map(|session| attach_webrtc_signaling_to_session(&state, session))
                    .collect(),
            })
        })
        .map_err(ApiError::store)
}

async fn cleanup_stale_sessions(
    State(state): State<AppState>,
    request: Option<Json<Value>>,
) -> Result<Json<Value>, ApiError> {
    let stale_after_ms = request
        .as_ref()
        .and_then(|Json(value)| value.get("stale_after_ms"))
        .and_then(Value::as_u64)
        .unwrap_or(10 * 60 * 1000);
    if !(1_000..=24 * 60 * 60 * 1000).contains(&stale_after_ms) {
        return Err(ApiError::bad_request(
            "invalid_stale_after_ms",
            "stale_after_ms must be between 1000 and 86400000",
        ));
    }

    let now = unix_time_ms();
    let sessions = state
        .runtime_hosts
        .list_sessions()
        .await
        .map_err(ApiError::store)?;
    let mut requested = Vec::new();
    let mut skipped = Vec::new();

    for session in sessions {
        let age_ms = now.saturating_sub(session.updated_unix_ms);
        if session.state.is_terminal() || age_ms <= stale_after_ms {
            skipped.push(json!({
                "session_id": session.id,
                "game_id": session.game_id,
                "state": session.state,
                "age_ms": age_ms,
                "reason": if session.state.is_terminal() { "terminal" } else { "fresh" },
            }));
            continue;
        }

        let previous_state = session.state;
        match state
            .runtime_hosts
            .request_session_stop(session.id.clone(), now)
            .await
        {
            Ok(updated) => requested.push(json!({
                "session_id": updated.id,
                "game_id": updated.game_id,
                "previous_state": previous_state,
                "state": updated.state,
                "age_ms": age_ms,
            })),
            Err(error) => skipped.push(json!({
                "session_id": session.id,
                "game_id": session.game_id,
                "state": previous_state,
                "age_ms": age_ms,
                "reason": format!("stop request failed: {error}"),
            })),
        }
    }

    Ok(Json(json!({
        "stale_after_ms": stale_after_ms,
        "requested_count": requested.len(),
        "skipped_count": skipped.len(),
        "requested": requested,
        "skipped": skipped,
    })))
}

async fn list_active_session_summaries(
    State(state): State<AppState>,
) -> Result<Json<SessionSummaryList>, ApiError> {
    let mut sessions = state
        .runtime_hosts
        .list_active_session_summaries()
        .await
        .map_err(ApiError::store)?;
    mark_stale_previews(&mut sessions, unix_time_ms(), state.preview_stale_after_ms);
    let games = state
        .runtime_hosts
        .list_catalog(unix_time_ms(), state.offline_after_ms)
        .await
        .map_err(ApiError::store)?;
    apply_preview_fallbacks(&mut sessions, &games);
    Ok(Json(SessionSummaryList { sessions }))
}

fn mark_stale_previews(sessions: &mut [SessionSummary], now_unix_ms: u64, stale_after_ms: u64) {
    for session in sessions {
        if session.preview_status != PreviewStatus::StillAvailable {
            continue;
        }
        let Some(preview_updated_unix_ms) = session.preview_updated_unix_ms else {
            session.preview_status = PreviewStatus::StaleAvailable;
            continue;
        };
        if now_unix_ms.saturating_sub(preview_updated_unix_ms) > stale_after_ms {
            session.preview_status = PreviewStatus::StaleAvailable;
        }
    }
}

fn apply_preview_fallbacks(sessions: &mut [SessionSummary], games: &[CatalogGame]) {
    for session in sessions {
        if session.preview_asset_path.is_some() {
            continue;
        }
        let Some(game) = games.iter().find(|game| game.id == session.game_id) else {
            continue;
        };
        let fallback = game
            .metadata
            .screenshot_path
            .as_deref()
            .or(game.metadata.artwork_path.as_deref())
            .or(game.metadata.marquee_path.as_deref())
            .or(game.metadata.logo_path.as_deref());
        if let Some(path) = fallback {
            session.preview_asset_path = Some(path.to_owned());
            if session.preview_status == PreviewStatus::Unavailable {
                session.preview_status = PreviewStatus::ArtworkAvailable;
            }
        }
    }
}

async fn get_session(
    State(state): State<AppState>,
    AxumPath(session_id): AxumPath<String>,
) -> Result<Json<Session>, ApiError> {
    state
        .runtime_hosts
        .get_session(session_id)
        .await
        .map(|session| Json(attach_webrtc_signaling_to_session(&state, session)))
        .map_err(ApiError::store)
}

async fn get_session_notes(
    State(state): State<AppState>,
    AxumPath(session_id): AxumPath<String>,
) -> Result<Json<Value>, ApiError> {
    let (notes, updated_unix_ms) = state
        .runtime_hosts
        .get_session_notes(session_id.clone())
        .await
        .map_err(ApiError::store)?;
    Ok(Json(json!({
        "session_id": session_id,
        "notes": notes,
        "updated_unix_ms": updated_unix_ms,
    })))
}

async fn update_session_notes(
    State(state): State<AppState>,
    AxumPath(session_id): AxumPath<String>,
    Json(request): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    let notes = request
        .get("notes")
        .and_then(Value::as_str)
        .ok_or_else(|| ApiError::bad_request("invalid_session_notes", "notes must be a string"))?
        .trim()
        .to_owned();
    validate_session_notes(&notes)?;
    let (notes, updated_unix_ms) = state
        .runtime_hosts
        .update_session_notes(session_id.clone(), notes, unix_time_ms())
        .await
        .map_err(ApiError::store)?;
    Ok(Json(json!({
        "session_id": session_id,
        "notes": notes,
        "updated_unix_ms": updated_unix_ms,
    })))
}

/// Admin overrides for Client V5 attract mode. `None` keeps the server setting:
/// `FOURPLAY_ATTRACT_IDLE_SECONDS`, `FOURPLAY_ATTRACT_SLIDE_SECONDS`,
/// `FOURPLAY_ATTRACT_TRANSITION`, `FOURPLAY_ATTRACT_TRANSITION_MS`,
/// `FOURPLAY_ATTRACT_EASING`, `FOURPLAY_ATTRACT_ORDER`, and every game.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct AttractSettings {
    #[serde(default)]
    idle_seconds: Option<u32>,
    #[serde(default)]
    slide_seconds: Option<u32>,
    /// `rise`, `fade` or `cut`; settings saved before this field read as `None`.
    #[serde(default)]
    transition: Option<browser_seats::AttractTransition>,
    /// Transition length in milliseconds; also `None` in settings saved before it existed.
    #[serde(default)]
    transition_ms: Option<u32>,
    /// A CSS easing keyword such as `ease-in-out`; `None` in older saved settings.
    #[serde(default)]
    easing: Option<browser_seats::AttractEasing>,
    /// `library`, `alphabetical` or `shuffle`; `None` in older saved settings.
    #[serde(default)]
    order: Option<browser_seats::AttractOrder>,
    /// Games shown as slides, in this order; `None` shows the whole library.
    #[serde(default)]
    game_ids: Option<Vec<String>>,
    /// Per-seat attract priorities: seat name (from `?seat=` in the seat's V5
    /// address) to game ID to priority. A seat's priority for a game replaces the
    /// game's own on that seat only.
    #[serde(default)]
    seat_priorities: Option<SeatPriorities>,
    /// Attract priorities for times of day, on every seat. A seat's own priority
    /// for a game beats these; these beat the game's own.
    #[serde(default)]
    time_priorities: Option<Vec<AttractTimeWindow>>,
}

/// A daily window, on each seat's own clock, during which `priorities` apply.
/// It includes `start` but not `end`; a window that ends before it starts runs
/// overnight, and `days` are the days it starts on (none means every day).
/// `from` and `until` are the first and last dates, `YYYY-MM-DD`, it may start
/// on; either may be left out to leave that side open. A `yearly` window has
/// both, as `MM-DD`, and repeats them every year: one whose last date comes
/// before its first runs over the new year. Where windows overlap, the first
/// listed wins for a game both name.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct AttractTimeWindow {
    start: String,
    end: String,
    #[serde(default)]
    days: Vec<AttractDay>,
    #[serde(default)]
    from: Option<String>,
    #[serde(default)]
    until: Option<String>,
    #[serde(default)]
    yearly: bool,
    priorities: std::collections::BTreeMap<String, u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum AttractDay {
    Mon,
    Tue,
    Wed,
    Thu,
    Fri,
    Sat,
    Sun,
}

/// Seat name to game ID to attract priority.
type SeatPriorities = std::collections::BTreeMap<String, std::collections::BTreeMap<String, u32>>;

const MAX_ATTRACT_GAMES: usize = 200;
/// Per-game attract priorities run 1 (shown first) to this.
const MAX_ATTRACT_PRIORITY: u32 = 999;
const MAX_ATTRACT_SEATS: usize = 50;
const MAX_ATTRACT_TIME_WINDOWS: usize = 20;
const MAX_ATTRACT_SEAT_NAME_BYTES: usize = 32;
const MAX_ATTRACT_GAME_ID_BYTES: usize = 128;

fn attract_settings_response(settings: &AttractSettings, updated_unix_ms: u64) -> Value {
    json!({
        "idle_seconds": settings.idle_seconds,
        "slide_seconds": settings.slide_seconds,
        "transition": settings.transition,
        "transition_ms": settings.transition_ms,
        "easing": settings.easing,
        "order": settings.order,
        "game_ids": settings.game_ids,
        "seat_priorities": settings.seat_priorities,
        "time_priorities": settings.time_priorities,
        "updated_unix_ms": updated_unix_ms,
    })
}

fn stored_attract_settings_error() -> ApiError {
    ApiError::new(
        StatusCode::INTERNAL_SERVER_ERROR,
        "invalid_stored_attract_settings",
        "stored attract settings could not be read",
    )
}

async fn get_attract_settings(State(state): State<AppState>) -> Result<Json<Value>, ApiError> {
    let stored = state
        .runtime_hosts
        .get_attract_settings()
        .await
        .map_err(ApiError::store)?;
    let Some((settings, updated_unix_ms)) = stored else {
        return Ok(Json(attract_settings_response(
            &AttractSettings::default(),
            0,
        )));
    };
    let settings: AttractSettings =
        serde_json::from_str(&settings).map_err(|_| stored_attract_settings_error())?;
    Ok(Json(attract_settings_response(&settings, updated_unix_ms)))
}

async fn update_attract_settings(
    State(state): State<AppState>,
    Json(request): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    // serde would also accept an array here, silently clearing every override.
    if !request.is_object() {
        return Err(ApiError::bad_request(
            "invalid_attract_settings",
            "attract settings must be a JSON object",
        ));
    }
    let settings: AttractSettings = serde_json::from_value(request).map_err(|error| {
        ApiError::bad_request(
            "invalid_attract_settings",
            &format!("attract settings are invalid: {error}"),
        )
    })?;
    validate_attract_settings(&settings)?;
    // Every game the settings name, from the chosen list and every seat, checked once.
    let mut named_games: std::collections::BTreeSet<String> =
        settings.game_ids.iter().flatten().cloned().collect();
    named_games.extend(
        settings
            .seat_priorities
            .iter()
            .flat_map(|seats| seats.values())
            .chain(
                settings
                    .time_priorities
                    .iter()
                    .flatten()
                    .map(|window| &window.priorities),
            )
            .flat_map(|games| games.keys())
            .cloned(),
    );
    if !named_games.is_empty() {
        let missing = state
            .runtime_hosts
            .missing_game_ids(named_games.into_iter().collect())
            .await
            .map_err(ApiError::store)?;
        if !missing.is_empty() {
            return Err(ApiError::bad_request(
                "unknown_attract_game",
                &format!("unknown game IDs: {}", missing.join(", ")),
            ));
        }
    }
    let stored = serde_json::to_string(&settings).map_err(|_| stored_attract_settings_error())?;
    let updated_unix_ms = state
        .runtime_hosts
        .update_attract_settings(stored, unix_time_ms())
        .await
        .map_err(ApiError::store)?;
    Ok(Json(attract_settings_response(&settings, updated_unix_ms)))
}

fn validate_attract_settings(settings: &AttractSettings) -> Result<(), ApiError> {
    if let Some(seconds) = settings.idle_seconds
        && !browser_seats::valid_attract_idle_seconds(seconds)
    {
        return Err(ApiError::bad_request(
            "invalid_attract_idle_seconds",
            &format!(
                "idle_seconds must be 0 (attract mode off) or whole seconds from {} to {}",
                browser_seats::MIN_ATTRACT_IDLE_SECONDS,
                browser_seats::MAX_ATTRACT_IDLE_SECONDS
            ),
        ));
    }
    if let Some(seconds) = settings.slide_seconds
        && !browser_seats::valid_attract_slide_seconds(seconds)
    {
        return Err(ApiError::bad_request(
            "invalid_attract_slide_seconds",
            &format!(
                "slide_seconds must be whole seconds from {} to {}",
                browser_seats::MIN_ATTRACT_SLIDE_SECONDS,
                browser_seats::MAX_ATTRACT_SLIDE_SECONDS
            ),
        ));
    }
    if let Some(milliseconds) = settings.transition_ms
        && !browser_seats::valid_attract_transition_ms(milliseconds)
    {
        return Err(ApiError::bad_request(
            "invalid_attract_transition_ms",
            &format!(
                "transition_ms must be whole milliseconds from {} to {}",
                browser_seats::MIN_ATTRACT_TRANSITION_MS,
                browser_seats::MAX_ATTRACT_TRANSITION_MS
            ),
        ));
    }
    validate_attract_games(settings.game_ids.as_deref())?;
    validate_attract_seat_priorities(settings.seat_priorities.as_ref())?;
    validate_attract_time_priorities(settings.time_priorities.as_deref())
}

/// Minutes after midnight for a 24-hour `HH:MM` time.
fn valid_attract_date(date: &str) -> bool {
    let bytes = date.as_bytes();
    let digits = |range: std::ops::Range<usize>| -> Option<u32> {
        let part = date.get(range)?;
        part.bytes()
            .all(|byte| byte.is_ascii_digit())
            .then(|| part.parse().ok())?
    };
    if bytes.len() != 10 || bytes[4] != b'-' || bytes[7] != b'-' {
        return false;
    }
    let (Some(year), Some(month), Some(day)) = (digits(0..4), digits(5..7), digits(8..10)) else {
        return false;
    };
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days_in_month = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return false,
    };
    year >= 1 && (1..=days_in_month).contains(&day)
}

/// A day of the year as `MM-DD`, checked as a day of 2000, a leap year, so that
/// 02-29 counts: it comes only in leap years.
fn valid_attract_month_day(day: &str) -> bool {
    valid_attract_date(&format!("2000-{day}"))
}

fn attract_clock_minutes(time: &str) -> Option<u32> {
    let (hours, minutes) = time.split_once(':')?;
    let two_digits = |part: &str| part.len() == 2 && part.bytes().all(|byte| byte.is_ascii_digit());
    if !two_digits(hours) || !two_digits(minutes) {
        return None;
    }
    let hours = hours.parse::<u32>().ok().filter(|hours| *hours < 24)?;
    let minutes = minutes
        .parse::<u32>()
        .ok()
        .filter(|minutes| *minutes < 60)?;
    Some(hours * 60 + minutes)
}

fn validate_attract_time_priorities(windows: Option<&[AttractTimeWindow]>) -> Result<(), ApiError> {
    let Some(windows) = windows else {
        return Ok(());
    };
    let invalid = |message: &str| ApiError::bad_request("invalid_attract_time_priorities", message);
    if windows.is_empty() {
        return Err(invalid(
            "time_priorities must list at least one window, or be null",
        ));
    }
    if windows.len() > MAX_ATTRACT_TIME_WINDOWS {
        return Err(invalid(&format!(
            "time_priorities must not list more than {MAX_ATTRACT_TIME_WINDOWS} windows"
        )));
    }
    for (index, window) in windows.iter().enumerate() {
        let number = index + 1;
        let (Some(start), Some(end)) = (
            attract_clock_minutes(&window.start),
            attract_clock_minutes(&window.end),
        ) else {
            return Err(invalid(&format!(
                "window {number} start and end must be 24-hour HH:MM times"
            )));
        };
        if start == end {
            return Err(invalid(&format!(
                "window {number} must not start and end at the same time"
            )));
        }
        let mut days = window.days.clone();
        days.sort();
        days.dedup();
        if days.len() != window.days.len() {
            return Err(invalid(&format!("window {number} lists a day twice")));
        }
        if window.yearly {
            let (Some(from), Some(until)) = (&window.from, &window.until) else {
                return Err(invalid(&format!(
                    "yearly window {number} must have a first and a last date"
                )));
            };
            if !valid_attract_month_day(from) || !valid_attract_month_day(until) {
                return Err(invalid(&format!(
                    "yearly window {number} dates must be real MM-DD days"
                )));
            }
        }
        for date in [&window.from, &window.until].into_iter().flatten() {
            if !window.yearly && !valid_attract_date(date) {
                return Err(invalid(&format!(
                    "window {number} dates must be real YYYY-MM-DD dates"
                )));
            }
        }
        // Valid dates in this form sort by their text; yearly ones may wrap.
        if let (Some(from), Some(until)) = (&window.from, &window.until)
            && !window.yearly
            && from > until
        {
            return Err(invalid(&format!(
                "window {number} must not end its dates before it starts them"
            )));
        }
        if window.priorities.is_empty() || window.priorities.len() > MAX_ATTRACT_GAMES {
            return Err(invalid(&format!(
                "window {number} must give 1 to {MAX_ATTRACT_GAMES} games a priority"
            )));
        }
        for (game_id, priority) in &window.priorities {
            if !valid_attract_game_id(game_id) {
                return Err(invalid("each game ID must be 1 to 128 bytes"));
            }
            if !(1..=MAX_ATTRACT_PRIORITY).contains(priority) {
                return Err(invalid(&format!(
                    "window {number} priority for {game_id} must be between 1 and {MAX_ATTRACT_PRIORITY}"
                )));
            }
        }
    }
    Ok(())
}

fn valid_attract_game_id(game_id: &str) -> bool {
    !game_id.is_empty() && game_id.len() <= MAX_ATTRACT_GAME_ID_BYTES
}

fn validate_attract_games(game_ids: Option<&[String]>) -> Result<(), ApiError> {
    let Some(game_ids) = game_ids else {
        return Ok(());
    };
    let invalid = |message: &str| ApiError::bad_request("invalid_attract_games", message);
    if game_ids.is_empty() {
        return Err(invalid(
            "game_ids must name at least one game, or be null to show every game",
        ));
    }
    if game_ids.len() > MAX_ATTRACT_GAMES {
        return Err(invalid(&format!(
            "game_ids must not name more than {MAX_ATTRACT_GAMES} games"
        )));
    }
    let mut seen = std::collections::HashSet::new();
    for game_id in game_ids {
        if !valid_attract_game_id(game_id) {
            return Err(invalid("each game ID must be 1 to 128 bytes"));
        }
        if !seen.insert(game_id.as_str()) {
            return Err(invalid(&format!("game ID {game_id} is listed twice")));
        }
    }
    Ok(())
}

/// A seat name as written in `?seat=`: 1 to 32 lowercase letters, digits or
/// hyphens, not starting or ending with a hyphen.
fn valid_attract_seat_name(name: &str) -> bool {
    (1..=MAX_ATTRACT_SEAT_NAME_BYTES).contains(&name.len())
        && name
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        && !name.starts_with('-')
        && !name.ends_with('-')
}

fn validate_attract_seat_priorities(seats: Option<&SeatPriorities>) -> Result<(), ApiError> {
    let Some(seats) = seats else {
        return Ok(());
    };
    let invalid = |message: &str| ApiError::bad_request("invalid_attract_seat_priorities", message);
    if seats.is_empty() {
        return Err(invalid(
            "seat_priorities must name at least one seat, or be null",
        ));
    }
    if seats.len() > MAX_ATTRACT_SEATS {
        return Err(invalid(&format!(
            "seat_priorities must not name more than {MAX_ATTRACT_SEATS} seats"
        )));
    }
    for (seat, games) in seats {
        if !valid_attract_seat_name(seat) {
            return Err(invalid(
                "seat names must be 1 to 32 lowercase letters, digits or hyphens, \
                 not starting or ending with a hyphen",
            ));
        }
        if games.is_empty() || games.len() > MAX_ATTRACT_GAMES {
            return Err(invalid(&format!(
                "seat {seat} must give 1 to {MAX_ATTRACT_GAMES} games a priority"
            )));
        }
        for (game_id, priority) in games {
            if !valid_attract_game_id(game_id) {
                return Err(invalid("each game ID must be 1 to 128 bytes"));
            }
            if !(1..=MAX_ATTRACT_PRIORITY).contains(priority) {
                return Err(invalid(&format!(
                    "seat {seat} priority for {game_id} must be between 1 and {MAX_ATTRACT_PRIORITY}"
                )));
            }
        }
    }
    Ok(())
}

async fn request_session_stop(
    State(state): State<AppState>,
    AxumPath(session_id): AxumPath<String>,
) -> Result<Json<Session>, ApiError> {
    state
        .runtime_hosts
        .request_session_stop(session_id, unix_time_ms())
        .await
        .map(Json)
        .map_err(ApiError::store)
}

async fn signal_webrtc_test_pattern(
    State(state): State<AppState>,
    peer: BrowserConnectInfo,
    Json(request): Json<WebRtcOfferRequest>,
) -> Result<Json<WebRtcAnswerResponse>, ApiError> {
    validate_webrtc_offer_request(&request)?;
    let publisher_url = state
        .webrtc_test_pattern_publisher_url
        .as_deref()
        .ok_or_else(|| {
            ApiError::new(
                StatusCode::SERVICE_UNAVAILABLE,
                "webrtc_test_publisher_unavailable",
                "experimental WebRTC test-pattern publisher URL is not configured",
            )
        })?;

    let answer = post_sdp_offer_to_publisher(
        publisher_url,
        request.sdp_offer,
        "test-pattern",
        None,
        None,
        browser_source_ip(peer),
        None,
    )
    .await?;
    validate_sdp("invalid_sdp_answer", "SDP answer", &answer)?;

    Ok(Json(WebRtcAnswerResponse {
        session_id: "experimental-test-pattern".to_owned(),
        media_transport: MediaTransport::WebRtc,
        sdp_answer: answer,
        expires_unix_ms: unix_time_ms().saturating_add(state.grant_ttl_ms),
        input_peer_id: None,
    }))
}

async fn get_webrtc_experimental_status(
    State(state): State<AppState>,
) -> Result<Json<Value>, ApiError> {
    let hosts = state
        .runtime_hosts
        .list(unix_time_ms(), state.offline_after_ms)
        .await
        .map_err(ApiError::store)?;
    let web_rtc_hosts = hosts
        .iter()
        .filter(|host| {
            host.capabilities
                .media_transports
                .contains(&MediaTransport::WebRtc)
        })
        .map(|host| host.id.clone())
        .collect::<Vec<_>>();

    Ok(Json(json!({
        "test_pattern_proxy_configured": state.webrtc_test_pattern_publisher_url.is_some(),
        "test_pattern_offer_path": "/api/v1/experimental/webrtc/test-pattern/offer",
        "session_offer_endpoint_available": true,
        "session_offer_path_template": "/api/v1/sessions/{session_id}/webrtc/offer",
        "session_publisher_available": state.webrtc_session_publisher_url_template.is_some(),
        "session_publisher_status": if state.webrtc_session_publisher_url_template.is_some() {
            "configured"
        } else if web_rtc_hosts.is_empty() {
            "no_advertising_hosts"
        } else {
            "offer_routing_not_implemented"
        },
        "web_rtc_runtime_hosts": web_rtc_hosts,
    })))
}

async fn signal_session_webrtc_offer(
    State(state): State<AppState>,
    AxumPath(session_id): AxumPath<String>,
    peer: BrowserConnectInfo,
    wan: Option<Extension<WanMediaRequest>>,
    Json(request): Json<WebRtcOfferRequest>,
) -> Result<Json<WebRtcAnswerResponse>, ApiError> {
    validate_webrtc_offer_request(&request)?;
    let session = state
        .runtime_hosts
        .get_session(session_id.clone())
        .await
        .map_err(ApiError::store)?;
    if session.state.is_terminal() {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "session_not_active",
            "WebRTC signaling requires an active or starting session",
        ));
    }

    let publisher_url = state
        .webrtc_session_publisher_url_template
        .as_deref()
        .map(|template| session_webrtc_publisher_url(template, &session, state.port_pools))
        .ok_or_else(|| {
            ApiError::new(
                StatusCode::SERVICE_UNAVAILABLE,
                "webrtc_session_publisher_unavailable",
                "session WebRTC publishers are planned but are not available yet",
            )
        })?;
    let input = if request.role == WebRtcSeatRole::Player {
        let player = request.player_number.ok_or_else(|| {
            ApiError::bad_request(
                "missing_player_number",
                "player input requires a player number",
            )
        })?;
        Some(authorize_browser_input(
            &session,
            &request.seat_id,
            player,
            uuid::Uuid::new_v4().to_string(),
        )?)
    } else {
        None
    };
    // The publisher receives a server-built view identity, not a browser header.
    // Spectator reconnects replace only this seat/grant, never a player slot.
    let viewer_key = if input.is_none() || request.spectator_grant_id.is_some() {
        Some(format!(
            "{}:{}",
            request.seat_id,
            request.spectator_grant_id.as_deref().unwrap_or("seat-view")
        ))
    } else {
        None
    };
    let answer = post_sdp_offer_to_publisher(
        &publisher_url,
        request.sdp_offer,
        "session",
        input.as_ref(),
        viewer_key.as_deref(),
        browser_source_ip(peer),
        wan.as_ref()
            .map(|Extension(context)| context.admission_hash.as_str()),
    )
    .await?;
    validate_sdp("invalid_sdp_answer", "SDP answer", &answer)?;
    if let Some(input) = input.as_ref() {
        // Presence starts with the offer, not the first 20-second renewal.
        renew_player_presence(&state, &session.id, input.player, &request.seat_id).await?;
    }

    Ok(Json(WebRtcAnswerResponse {
        session_id: session.id,
        media_transport: MediaTransport::WebRtc,
        sdp_answer: answer,
        expires_unix_ms: unix_time_ms().saturating_add(state.grant_ttl_ms),
        input_peer_id: input.map(|input| input.peer_id),
    }))
}

struct PublisherInput {
    token: String,
    port: u16,
    player: u32,
    peer_id: String,
    expires: u64,
}

fn authorize_browser_input(
    session: &Session,
    seat_id: &str,
    player: u32,
    peer_id: String,
) -> Result<PublisherInput, ApiError> {
    let owns_slot = session.player_slots.iter().any(|slot| {
        slot.player_number == player
            && slot.state == PlayerSlotState::Occupied
            && slot.seat_id.as_deref() == Some(seat_id)
    });
    if session.state.is_terminal() || !owns_slot {
        return Err(ApiError::new(
            StatusCode::FORBIDDEN,
            "webrtc_input_not_authorized",
            "browser input requires an occupied player slot owned by this seat",
        ));
    }
    Ok(PublisherInput {
        token: session.connection_grant.token.clone(),
        port: session.connection_grant.input_udp_port,
        player,
        peer_id,
        expires: unix_time_ms().saturating_add(WEBRTC_INPUT_LEASE_MS),
    })
}

impl PublisherInput {
    fn headers(&self) -> Result<HeaderMap, ApiError> {
        let mut headers = HeaderMap::new();
        for (name, value) in [
            ("x-4play-input-token", self.token.clone()),
            ("x-4play-input-port", self.port.to_string()),
            ("x-4play-input-player", self.player.to_string()),
            ("x-4play-input-peer", self.peer_id.clone()),
            ("x-4play-input-expires", self.expires.to_string()),
        ] {
            headers.insert(
                name,
                value.parse().map_err(|_| {
                    ApiError::new(
                        StatusCode::INTERNAL_SERVER_ERROR,
                        "invalid_input_authorization",
                        "invalid publisher authorization",
                    )
                })?,
            );
        }
        Ok(headers)
    }
}

async fn renew_webrtc_input_lease(
    State(state): State<AppState>,
    AxumPath((session_id, player)): AxumPath<(String, u32)>,
    Json(request): Json<WebRtcInputLeaseRequest>,
) -> Result<Json<Value>, ApiError> {
    validate_seat_id(&request.seat_id)?;
    validate_identity("invalid_peer_id", "input peer ID", &request.peer_id)?;
    let session = state
        .runtime_hosts
        .get_session(session_id)
        .await
        .map_err(ApiError::store)?;
    let input = authorize_browser_input(&session, &request.seat_id, player, request.peer_id)?;
    let template = state
        .webrtc_session_publisher_url_template
        .as_deref()
        .ok_or_else(|| {
            ApiError::new(
                StatusCode::SERVICE_UNAVAILABLE,
                "webrtc_session_publisher_unavailable",
                "publisher unavailable",
            )
        })?;
    let offer_url = session_webrtc_publisher_url(template, &session, state.port_pools);
    let lease_url = format!("{}/input-lease", offer_url.trim_end_matches("/offer"));
    let response = reqwest::Client::new()
        .post(lease_url)
        .headers(input.headers()?)
        .timeout(WEBRTC_PUBLISHER_TIMEOUT)
        .send()
        .await
        .map_err(|_| {
            ApiError::new(
                StatusCode::BAD_GATEWAY,
                "webrtc_input_lease_failed",
                "input publisher unavailable",
            )
        })?;
    if !response.status().is_success() {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "webrtc_input_lease_failed",
            "browser input peer is no longer active",
        ));
    }
    renew_player_presence(&state, &session.id, player, &request.seat_id).await?;
    Ok(Json(json!({"expires_unix_ms": input.expires})))
}

/// A browser player proves presence by keeping its WebRTC input peer alive.
/// Native seats never call this, so their occupied slots keep no lease.
async fn renew_player_presence(
    state: &AppState,
    session_id: &str,
    player: u32,
    seat_id: &str,
) -> Result<(), ApiError> {
    state
        .runtime_hosts
        .renew_player_slot_lease(
            session_id.to_owned(),
            player,
            seat_id.to_owned(),
            unix_time_ms(),
            PLAYER_PRESENCE_LEASE_MS,
        )
        .await
        .map(|_| ())
        .map_err(ApiError::store)
}

fn attach_webrtc_signaling_to_session(state: &AppState, mut session: Session) -> Session {
    if state.webrtc_session_publisher_url_template.is_some() && !session.state.is_terminal() {
        session.connection_grant.webrtc_signaling = Some(session_webrtc_signaling_grant(
            &session.id,
            session.connection_grant.expires_unix_ms,
        ));
    }
    session
}

fn attach_webrtc_signaling_to_spectator_grant(
    state: &AppState,
    mut grant: SpectatorGrant,
) -> SpectatorGrant {
    if state.webrtc_session_publisher_url_template.is_some() {
        grant.webrtc_signaling = Some(session_webrtc_signaling_grant(
            &grant.session_id,
            grant.expires_unix_ms,
        ));
    }
    grant
}

fn session_webrtc_signaling_grant(session_id: &str, expires_unix_ms: u64) -> WebRtcSignalingGrant {
    WebRtcSignalingGrant {
        offer_path: format!("/api/v1/sessions/{session_id}/webrtc/offer"),
        expires_unix_ms,
    }
}

fn session_webrtc_publisher_url(
    template: &str,
    session: &Session,
    port_pools: PortPoolConfig,
) -> String {
    if template.contains('{') {
        let mut output = template
            .replace("{session_id}", &session.id)
            .replace("{runtime_host_id}", &session.runtime_host_id)
            .replace(
                "{media_udp_port}",
                &session.connection_grant.media_udp_port.to_string(),
            )
            .replace(
                "{input_udp_port}",
                &session.connection_grant.input_udp_port.to_string(),
            );
        if let Some(port) = session_webrtc_signal_port(session, port_pools) {
            output = output.replace("{webrtc_signal_port}", &port.to_string());
        }
        return output;
    }
    format!(
        "{}/sessions/{}/offer",
        template.trim_end_matches('/'),
        session.id
    )
}

fn session_webrtc_signal_port(session: &Session, port_pools: PortPoolConfig) -> Option<u16> {
    let input_offset = session
        .connection_grant
        .input_udp_port
        .checked_sub(port_pools.input_port_start)?;
    if input_offset >= port_pools.input_port_count {
        return None;
    }
    DEFAULT_WEBRTC_SESSION_PORT_START.checked_add(input_offset)
}

async fn post_sdp_offer_to_publisher(
    publisher_url: &str,
    sdp_offer: String,
    publisher_label: &str,
    input: Option<&PublisherInput>,
    viewer_key: Option<&str>,
    browser_ip: Option<IpAddr>,
    wan_admission: Option<&str>,
) -> Result<String, ApiError> {
    let client = reqwest::Client::builder()
        .timeout(WEBRTC_PUBLISHER_TIMEOUT)
        .build()
        .map_err(|error| {
            eprintln!("Failed to build WebRTC publisher HTTP client: {error}");
            ApiError::new(
                StatusCode::INTERNAL_SERVER_ERROR,
                "webrtc_publisher_client_error",
                "failed to initialize WebRTC publisher client",
            )
        })?;
    let mut publisher_request = client
        .post(publisher_url)
        .header("content-type", "application/sdp; charset=utf-8")
        .body(sdp_offer);
    if let Some(input) = input {
        publisher_request = publisher_request.headers(input.headers()?);
    }
    if let Some(viewer_key) = viewer_key {
        publisher_request = publisher_request.header("x-4play-viewer-key", viewer_key);
    }
    if let Some(browser_ip) = browser_ip {
        publisher_request = publisher_request.header("x-4play-browser-ip", browser_ip.to_string());
    }
    if let Some(admission_hash) = wan_admission {
        publisher_request = publisher_request
            .header("x-4play-media-profile", "wan")
            .header("x-4play-admission-hash", admission_hash);
    }
    let response = publisher_request.send().await.map_err(|error| {
        eprintln!("WebRTC {publisher_label} publisher request failed: {error}");
        ApiError::new(
            StatusCode::BAD_GATEWAY,
            "webrtc_publisher_failed",
            "WebRTC publisher request failed",
        )
    })?;

    let status = response.status();
    let answer = response.text().await.map_err(|error| {
        eprintln!("Failed reading WebRTC {publisher_label} publisher response: {error}");
        ApiError::new(
            StatusCode::BAD_GATEWAY,
            "webrtc_publisher_failed",
            "failed to read WebRTC publisher response",
        )
    })?;
    if !status.is_success() {
        eprintln!("WebRTC {publisher_label} publisher returned {status}: {answer}");
        let message = if answer.trim().is_empty() {
            "WebRTC publisher returned an error".to_owned()
        } else {
            format!("WebRTC publisher returned {status}: {}", answer.trim())
        };
        return Err(ApiError::new(
            StatusCode::BAD_GATEWAY,
            "webrtc_publisher_failed",
            &message,
        ));
    }
    Ok(answer)
}

async fn create_spectator_grant(
    State(state): State<AppState>,
    AxumPath(session_id): AxumPath<String>,
    wan: Option<Extension<WanMediaRequest>>,
    Json(request): Json<CreateSpectatorGrantRequest>,
) -> Result<(StatusCode, Json<SpectatorGrant>), ApiError> {
    validate_seat_id(&request.seat_id)?;
    validate_supported_media_transport(request.media_transport)?;
    request.destination_address.parse::<IpAddr>().map_err(|_| {
        ApiError::bad_request(
            "invalid_destination_address",
            "destination address must be an IP address",
        )
    })?;
    let now = unix_time_ms();
    let grant = state
        .runtime_hosts
        .create_spectator_grant(
            uuid::Uuid::new_v4().to_string(),
            session_id,
            request.seat_id,
            request.destination_address,
            now,
            now.saturating_add(state.grant_ttl_ms),
            state.port_pools.media_port_start,
            state.port_pools.media_port_count,
            wan.is_some(),
        )
        .await
        .map_err(ApiError::store)?;
    Ok((
        StatusCode::CREATED,
        Json(attach_webrtc_signaling_to_spectator_grant(&state, grant)),
    ))
}

async fn release_spectator_grant(
    State(state): State<AppState>,
    AxumPath((session_id, grant_id)): AxumPath<(String, String)>,
    Json(request): Json<ReservePlayerSlotRequest>,
) -> Result<Json<Session>, ApiError> {
    validate_seat_id(&request.seat_id)?;
    state
        .runtime_hosts
        .release_spectator_grant(session_id, grant_id, request.seat_id, unix_time_ms())
        .await
        .map(|session| Json(attach_webrtc_signaling_to_session(&state, session)))
        .map_err(ApiError::store)
}

async fn reserve_player_slot(
    State(state): State<AppState>,
    AxumPath((session_id, player_number)): AxumPath<(String, u32)>,
    Json(request): Json<ReservePlayerSlotRequest>,
) -> Result<Json<Session>, ApiError> {
    validate_seat_id(&request.seat_id)?;
    state
        .runtime_hosts
        .reserve_player_slot(
            session_id,
            player_number,
            request.seat_id,
            unix_time_ms(),
            state.grant_ttl_ms,
        )
        .await
        .map(|session| Json(attach_webrtc_signaling_to_session(&state, session)))
        .map_err(ApiError::store)
}

async fn release_player_slot(
    State(state): State<AppState>,
    AxumPath((session_id, player_number)): AxumPath<(String, u32)>,
    Json(request): Json<ReservePlayerSlotRequest>,
) -> Result<Json<Session>, ApiError> {
    validate_seat_id(&request.seat_id)?;
    state
        .runtime_hosts
        .release_player_slot(session_id, player_number, request.seat_id, unix_time_ms())
        .await
        .map(|session| Json(attach_webrtc_signaling_to_session(&state, session)))
        .map_err(ApiError::store)
}

async fn connect_player_slot(
    State(state): State<AppState>,
    AxumPath((session_id, player_number)): AxumPath<(String, u32)>,
    Json(request): Json<ReservePlayerSlotRequest>,
) -> Result<Json<Session>, ApiError> {
    validate_seat_id(&request.seat_id)?;
    state
        .runtime_hosts
        .connect_player_slot(session_id, player_number, request.seat_id, unix_time_ms())
        .await
        .map(|session| Json(attach_webrtc_signaling_to_session(&state, session)))
        .map_err(ApiError::store)
}

async fn disconnect_player_slot(
    State(state): State<AppState>,
    AxumPath((session_id, player_number)): AxumPath<(String, u32)>,
    Json(request): Json<ReservePlayerSlotRequest>,
) -> Result<Json<Session>, ApiError> {
    validate_seat_id(&request.seat_id)?;
    state
        .runtime_hosts
        .disconnect_player_slot(
            session_id,
            player_number,
            request.seat_id,
            unix_time_ms(),
            state.reconnect_grace_ms,
        )
        .await
        .map(|session| Json(attach_webrtc_signaling_to_session(&state, session)))
        .map_err(ApiError::store)
}

async fn list_runtime_assignments(
    State(state): State<AppState>,
    AxumPath(host_id): AxumPath<String>,
) -> Result<Json<RuntimeSessionAssignmentList>, ApiError> {
    state
        .runtime_hosts
        .list_runtime_assignments(host_id)
        .await
        .map(|sessions| Json(RuntimeSessionAssignmentList { sessions }))
        .map_err(ApiError::store)
}

async fn update_runtime_session_state(
    State(state): State<AppState>,
    AxumPath((host_id, session_id)): AxumPath<(String, String)>,
    Json(update): Json<UpdateSessionState>,
) -> Result<Json<Session>, ApiError> {
    if update
        .failure_reason
        .as_ref()
        .is_some_and(|reason| reason.len() > 1_024)
    {
        return Err(ApiError::bad_request(
            "failure_reason_too_long",
            "failure reason must not exceed 1024 bytes",
        ));
    }
    if let Some(path) = update.preview_asset_path.as_deref() {
        validate_asset_path("preview_asset_path", path)?;
    }
    state
        .runtime_hosts
        .update_session_state(
            host_id,
            session_id,
            update.state,
            update.failure_reason,
            update.preview_asset_path,
            unix_time_ms(),
        )
        .await
        .map(Json)
        .map_err(ApiError::store)
}

fn validate_host_id(host_id: &str) -> Result<(), ApiError> {
    let valid = !host_id.is_empty()
        && host_id.len() <= 64
        && host_id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'));
    if valid {
        Ok(())
    } else {
        Err(ApiError::bad_request(
            "invalid_runtime_host_id",
            "runtime host ID must contain 1-64 ASCII letters, digits, dots, dashes, or underscores",
        ))
    }
}

fn validate_registration(registration: &RegisterRuntimeHost) -> Result<(), ApiError> {
    if registration.display_name.trim().is_empty() {
        return Err(ApiError::bad_request(
            "invalid_display_name",
            "display name must not be empty",
        ));
    }
    if registration.agent_version.trim().is_empty() {
        return Err(ApiError::bad_request(
            "invalid_agent_version",
            "agent version must not be empty",
        ));
    }
    if registration.capabilities.logical_cpu_count == 0 {
        return Err(ApiError::bad_request(
            "invalid_logical_cpu_count",
            "logical CPU count must be greater than zero",
        ));
    }
    if registration
        .capabilities
        .data_plane_address
        .trim()
        .is_empty()
        || registration.capabilities.data_plane_address.len() > 253
        || registration
            .capabilities
            .data_plane_address
            .chars()
            .any(char::is_whitespace)
    {
        return Err(ApiError::bad_request(
            "invalid_data_plane_address",
            "data-plane address must be a nonempty IP address or hostname without whitespace",
        ));
    }
    Ok(())
}

fn validate_session_request(request: &CreateSessionRequest) -> Result<(), ApiError> {
    validate_identity("invalid_game_id", "game ID", &request.game_id)?;
    validate_seat_id(&request.seat_id)?;
    validate_supported_media_transport(request.media_transport)?;
    request.destination_address.parse::<IpAddr>().map_err(|_| {
        ApiError::bad_request(
            "invalid_destination_address",
            "destination address must be an IPv4 or IPv6 address",
        )
    })?;
    Ok(())
}

fn validate_supported_media_transport(media_transport: MediaTransport) -> Result<(), ApiError> {
    match media_transport {
        MediaTransport::UdpMpegTs => Ok(()),
        MediaTransport::WebRtc => Err(ApiError::bad_request(
            "unsupported_media_transport",
            "WebRTC media transport is planned but is not available yet",
        )),
    }
}

fn validate_webrtc_offer_request(request: &WebRtcOfferRequest) -> Result<(), ApiError> {
    validate_seat_id(&request.seat_id)?;
    if matches!(request.player_number, Some(0)) {
        return Err(ApiError::bad_request(
            "invalid_player_number",
            "player number must be greater than zero",
        ));
    }
    if let Some(grant_id) = request.spectator_grant_id.as_deref() {
        validate_identity("invalid_spectator_grant_id", "spectator grant ID", grant_id)?;
    }
    validate_sdp("invalid_sdp_offer", "SDP offer", &request.sdp_offer)
}

fn validate_sdp(code: &str, label: &str, sdp: &str) -> Result<(), ApiError> {
    let trimmed = sdp.trim();
    if trimmed.is_empty()
        || trimmed.len() > MAX_WEBRTC_SDP_BYTES
        || !trimmed.starts_with("v=0")
        || !trimmed.contains("\nm=")
    {
        return Err(ApiError::bad_request(
            code,
            &format!("{label} must be a nonempty SDP document no larger than 256 KiB"),
        ));
    }
    Ok(())
}

fn validate_seat_id(seat_id: &str) -> Result<(), ApiError> {
    validate_identity("invalid_seat_id", "seat ID", seat_id)
}

fn validate_identity(code: &str, label: &str, value: &str) -> Result<(), ApiError> {
    let valid = !value.is_empty()
        && value.len() <= 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'));
    if valid {
        Ok(())
    } else {
        Err(ApiError::bad_request(
            code,
            &format!(
                "{label} must contain 1-64 ASCII letters, digits, dots, dashes, or underscores"
            ),
        ))
    }
}

fn validate_catalog(catalog: &RuntimeHostCatalog) -> Result<(), ApiError> {
    for game in &catalog.games {
        for (field, value) in [("game ID", &game.id), ("ROM name", &game.rom_name)] {
            let valid = !value.is_empty()
                && value.len() <= 64
                && value
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'));
            if !valid {
                return Err(ApiError::bad_request(
                    "invalid_catalog_identity",
                    &format!(
                        "{field} must contain 1-64 ASCII letters, digits, dots, dashes, or underscores"
                    ),
                ));
            }
        }
        if game.display_name.trim().is_empty()
            || game.profile.width == 0
            || game.profile.height == 0
            || !game.profile.refresh_hz.is_finite()
            || game.profile.refresh_hz <= 0.0
            || game.profile.max_players == 0
        {
            return Err(ApiError::bad_request(
                "invalid_runtime_profile",
                "catalog games require a name, dimensions, refresh rate, and player count",
            ));
        }
    }
    Ok(())
}

fn validate_game_metadata(metadata: &GameMetadata) -> Result<(), ApiError> {
    for (field, value, max_len) in [
        ("sort_title", metadata.sort_title.as_deref(), 256),
        ("description", metadata.description.as_deref(), 4_096),
        ("genre", metadata.genre.as_deref(), 128),
        ("manufacturer", metadata.manufacturer.as_deref(), 256),
        ("control_notes", metadata.control_notes.as_deref(), 2_048),
    ] {
        if let Some(value) = value
            && value.len() > max_len
        {
            return Err(ApiError::bad_request(
                "game_metadata_too_long",
                &format!("{field} must not exceed {max_len} bytes"),
            ));
        }
    }
    if metadata
        .player_count
        .is_some_and(|count| count == 0 || count > 16)
    {
        return Err(ApiError::bad_request(
            "invalid_player_count",
            "player count must be between 1 and 16",
        ));
    }
    if metadata
        .attract_priority
        .is_some_and(|priority| !(1..=MAX_ATTRACT_PRIORITY).contains(&priority))
    {
        return Err(ApiError::bad_request(
            "invalid_attract_priority",
            &format!("attract priority must be between 1 and {MAX_ATTRACT_PRIORITY}"),
        ));
    }
    match (metadata.stream_width, metadata.stream_height) {
        (None, None) => {}
        (Some(width), Some(height))
            if (64..=1920).contains(&width)
                && (64..=1080).contains(&height)
                && width % 2 == 0
                && height % 2 == 0 => {}
        (Some(_), Some(_)) => {
            return Err(ApiError::bad_request(
                "invalid_stream_dimensions",
                "stream width and height must be even values between 64x64 and 1920x1080",
            ));
        }
        _ => {
            return Err(ApiError::bad_request(
                "incomplete_stream_dimensions",
                "stream width and height must be set or cleared together",
            ));
        }
    }
    for (field, value) in [
        ("artwork_path", metadata.artwork_path.as_deref()),
        ("marquee_path", metadata.marquee_path.as_deref()),
        ("screenshot_path", metadata.screenshot_path.as_deref()),
        ("logo_path", metadata.logo_path.as_deref()),
    ] {
        if let Some(value) = value {
            validate_asset_path(field, value)?;
        }
    }
    let mut seen_player_numbers = Vec::new();
    for slot in &metadata.player_slots {
        if slot.player_number == 0 || slot.player_number > 16 {
            return Err(ApiError::bad_request(
                "invalid_player_slot",
                "player slot metadata player_number must be between 1 and 16",
            ));
        }
        if seen_player_numbers.contains(&slot.player_number) {
            return Err(ApiError::bad_request(
                "duplicate_player_slot",
                "player slot metadata must not contain duplicate player_number values",
            ));
        }
        seen_player_numbers.push(slot.player_number);
        for (field, value, max_len) in [
            ("player_slot.label", slot.label.as_deref(), 128),
            ("player_slot.position", slot.position.as_deref(), 64),
            ("player_slot.character", slot.character.as_deref(), 128),
        ] {
            if let Some(value) = value
                && (value.trim().is_empty()
                    || value.len() > max_len
                    || value.chars().any(char::is_control))
            {
                return Err(ApiError::bad_request(
                    "invalid_player_slot",
                    &format!("{field} must be nonempty text up to {max_len} bytes"),
                ));
            }
        }
        if let Some(path) = slot.artwork_path.as_deref() {
            validate_asset_path("player_slot.artwork_path", path)?;
        }
    }
    Ok(())
}

fn validate_session_notes(notes: &str) -> Result<(), ApiError> {
    if notes.len() > 16_384 {
        return Err(ApiError::bad_request(
            "session_notes_too_long",
            "session notes must not exceed 16384 bytes",
        ));
    }
    if notes
        .chars()
        .any(|character| character.is_control() && !matches!(character, '\n' | '\r' | '\t'))
    {
        return Err(ApiError::bad_request(
            "invalid_session_notes",
            "session notes must not contain control characters",
        ));
    }
    Ok(())
}

fn validate_asset_path(field: &str, value: &str) -> Result<(), ApiError> {
    let invalid = value.is_empty()
        || value.len() > 512
        || value.starts_with('/')
        || value.starts_with('\\')
        || value.contains('\\')
        || value.contains("..")
        || value.contains(':')
        || value.chars().any(char::is_control);
    if invalid {
        return Err(ApiError::bad_request(
            "invalid_asset_path",
            &format!("{field} must be a relative asset path without traversal"),
        ));
    }
    Ok(())
}

fn safe_relative_asset_path(value: &str) -> Result<PathBuf, ApiError> {
    validate_asset_path("asset_path", value)?;
    let path = Path::new(value);
    let mut relative = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Normal(segment) => relative.push(segment),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(ApiError::bad_request(
                    "invalid_asset_path",
                    "asset path must be relative and must not contain traversal",
                ));
            }
        }
    }
    if relative.as_os_str().is_empty() {
        return Err(ApiError::bad_request(
            "invalid_asset_path",
            "asset path must not be empty",
        ));
    }
    Ok(relative)
}

fn content_type_for_asset(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|extension| extension.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("gif") => "image/gif",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("png") => "image/png",
        Some("svg") => "image/svg+xml",
        Some("webp") => "image/webp",
        Some("mp4") => "video/mp4",
        Some("webm") => "video/webm",
        Some("json") => "application/json",
        Some("txt") => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

fn unix_time_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock is before the Unix epoch")
        .as_millis()
        .try_into()
        .unwrap_or(u64::MAX)
}

fn duration_ms(duration: Duration) -> u64 {
    duration.as_millis().try_into().unwrap_or(u64::MAX)
}

struct ApiError {
    status: StatusCode,
    body: ErrorResponse,
}

impl ApiError {
    fn bad_request(code: &str, message: &str) -> Self {
        Self::new(StatusCode::BAD_REQUEST, code, message)
    }

    fn store(error: StoreError) -> Self {
        match error {
            StoreError::NotFound => Self::new(
                StatusCode::NOT_FOUND,
                "runtime_host_not_found",
                "runtime host was not found",
            ),
            StoreError::GameNotFound => Self::new(
                StatusCode::NOT_FOUND,
                "catalog_game_not_found",
                "catalog game was not found",
            ),
            StoreError::GameUnavailable => Self::new(
                StatusCode::SERVICE_UNAVAILABLE,
                "catalog_game_unavailable",
                "catalog game has no online runtime host",
            ),
            StoreError::GameBusy => Self::new(
                StatusCode::CONFLICT,
                "catalog_game_busy",
                "Stop all sessions for this game before deleting it.",
            ),
            StoreError::SessionNotFound => Self::new(
                StatusCode::NOT_FOUND,
                "session_not_found",
                "session was not found",
            ),
            StoreError::SeatBusy => Self::new(
                StatusCode::CONFLICT,
                "seat_session_conflict",
                "seat already has a nonterminal session",
            ),
            StoreError::PortsExhausted => Self::new(
                StatusCode::SERVICE_UNAVAILABLE,
                "session_ports_exhausted",
                "runtime host has no available session ports",
            ),
            StoreError::PublicCapacity => Self::new(
                StatusCode::SERVICE_UNAVAILABLE,
                "tester_capacity",
                "Tester resource limit reached. Close another game or spectator view and try again.",
            ),
            StoreError::PlayerSlotNotFound => Self::new(
                StatusCode::NOT_FOUND,
                "player_slot_not_found",
                "player slot was not found",
            ),
            StoreError::PlayerSlotUnavailable => Self::new(
                StatusCode::CONFLICT,
                "player_slot_unavailable",
                "player slot is not currently open",
            ),
            StoreError::SpectatorGrantNotFound => Self::new(
                StatusCode::NOT_FOUND,
                "spectator_grant_not_found",
                "spectator grant was not found",
            ),
            StoreError::MissingDataPlaneAddress => Self::new(
                StatusCode::SERVICE_UNAVAILABLE,
                "runtime_host_address_unavailable",
                "runtime host did not advertise a usable data-plane address",
            ),
            StoreError::WrongRuntimeHost => Self::new(
                StatusCode::CONFLICT,
                "session_runtime_host_conflict",
                "session belongs to another runtime host",
            ),
            StoreError::InvalidSessionTransition => Self::new(
                StatusCode::CONFLICT,
                "invalid_session_transition",
                "session state transition is invalid",
            ),
            StoreError::MissingFailureReason => Self::new(
                StatusCode::BAD_REQUEST,
                "missing_failure_reason",
                "failure state requires a nonempty reason",
            ),
            StoreError::ConflictingStateRetry => Self::new(
                StatusCode::CONFLICT,
                "conflicting_state_retry",
                "state retry conflicts with the stored failure reason",
            ),
            StoreError::StaleHeartbeat => Self::new(
                StatusCode::CONFLICT,
                "stale_heartbeat",
                "heartbeat sequence is older than the last accepted sequence",
            ),
            StoreError::HeartbeatSequenceConflict => Self::new(
                StatusCode::CONFLICT,
                "heartbeat_sequence_conflict",
                "a heartbeat with this sequence was already accepted with different data",
            ),
            other => {
                eprintln!("Control-plane storage failure: {other}");
                Self::new(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "storage_error",
                    "control-plane storage operation failed",
                )
            }
        }
    }

    fn new(status: StatusCode, code: &str, message: &str) -> Self {
        Self {
            status,
            body: ErrorResponse {
                code: code.to_owned(),
                message: message.to_owned(),
            },
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.status, Json(self.body)).into_response()
    }
}

#[cfg(test)]
mod tests {
    use std::{path::PathBuf, time::Duration};

    use super::{
        AppState, DEFAULT_GRANT_TTL, DEFAULT_OFFLINE_AFTER, PLAYER_PRESENCE_LEASE_MS,
        PortPoolConfig, RuntimeHostStore, app, app_with_database,
        app_with_database_tokens_and_ports, app_with_database_tokens_ports_and_assets,
        app_with_database_tokens_ports_assets_and_preview, app_with_state, duration_ms,
        session_webrtc_publisher_url, store, unix_time_ms,
    };
    use axum::{
        Router,
        body::Body,
        extract::Path as TestPath,
        http::{HeaderMap, Method, Request, StatusCode},
        routing::post as axum_post,
    };
    use control_protocol::{
        ConnectionGrant, GameRuntimeProfile, MediaTransport, Session, SessionState,
    };
    use http_body_util::BodyExt;
    use serde_json::{Value, json};
    use tokio::net::TcpListener;
    use tower::ServiceExt;

    async fn active_leave_fixture() -> (Router, String) {
        active_session_on(app().await.unwrap()).await
    }

    async fn active_session_on(service: Router) -> (Router, String) {
        register_host_and_catalog(&service).await;
        let (status, session) = request_json(
            service.clone(),
            Method::POST,
            "/api/v1/sessions",
            Some(session_request("seat-one")),
        )
        .await;
        assert_eq!(status, 201);
        let id = session["id"].as_str().unwrap().to_owned();
        for state in ["starting", "ready", "active"] {
            let (status, _) = request_json(
                service.clone(),
                Method::PUT,
                &format!("/api/v1/runtime-hosts/reference-linux/sessions/{id}/state"),
                Some(json!({"state":state})),
            )
            .await;
            assert_eq!(status, 200);
        }
        (service, id)
    }

    const TEST_TRANSITION_TIMEOUT_MS: u64 = 120_000;
    const TEST_STOPPING_TIMEOUT_MS: u64 = 120_000;

    /// Like `active_leave_fixture`, but keeps the shared store so tests can run
    /// reconciliation at chosen instants. `advance_to` stops after that state.
    async fn reconcile_fixture(advance_to: &[&str]) -> (Router, RuntimeHostStore, String) {
        let state = AppState::in_memory(DEFAULT_OFFLINE_AFTER).await.unwrap();
        let store = state.runtime_hosts.clone();
        let service = app_with_state(state);
        register_host_and_catalog(&service).await;
        let (status, session) = request_json(
            service.clone(),
            Method::POST,
            "/api/v1/sessions",
            Some(session_request("seat-one")),
        )
        .await;
        assert_eq!(status, 201);
        let id = session["id"].as_str().unwrap().to_owned();
        for state in advance_to {
            let (status, _) = request_json(
                service.clone(),
                Method::PUT,
                &format!("/api/v1/runtime-hosts/reference-linux/sessions/{id}/state"),
                Some(json!({"state":state})),
            )
            .await;
            assert_eq!(status, 200, "advance to {state}");
        }
        (service, store, id)
    }

    async fn reconcile_at(
        store: &RuntimeHostStore,
        now_unix_ms: u64,
    ) -> store::SessionReconcileSummary {
        store
            .reconcile_sessions(
                now_unix_ms,
                TEST_TRANSITION_TIMEOUT_MS,
                TEST_STOPPING_TIMEOUT_MS,
                duration_ms(DEFAULT_GRANT_TTL),
            )
            .await
            .unwrap()
    }

    async fn session_json(service: &Router, id: &str) -> Value {
        let (status, session) = request_json(
            service.clone(),
            Method::GET,
            &format!("/api/v1/sessions/{id}"),
            None,
        )
        .await;
        assert_eq!(status, 200);
        session
    }

    const ACTIVE: &[&str] = &["starting", "ready", "active"];

    #[tokio::test]
    async fn reconcile_never_expires_a_native_occupied_slot_without_presence_lease() {
        let (service, store, id) = reconcile_fixture(ACTIVE).await;
        let later = unix_time_ms() + 24 * 60 * 60 * 1000;
        assert!(reconcile_at(&store, later).await.is_empty());
        let session = session_json(&service, &id).await;
        assert_eq!(session["state"], "active");
        assert_eq!(session["player_slots"][0]["state"], "occupied");
        assert!(session["player_slots"][0]["lease_expires_unix_ms"].is_null());
    }

    #[tokio::test]
    async fn lapsed_browser_presence_enters_reconnect_grace_before_shutdown() {
        let (service, store, id) = reconcile_fixture(ACTIVE).await;
        let renewed = unix_time_ms();
        store
            .renew_player_slot_lease(
                id.clone(),
                1,
                "seat-one".into(),
                renewed,
                PLAYER_PRESENCE_LEASE_MS,
            )
            .await
            .unwrap();
        let lapse = renewed + PLAYER_PRESENCE_LEASE_MS;

        assert!(reconcile_at(&store, lapse - 1).await.is_empty());
        assert_eq!(
            session_json(&service, &id).await["player_slots"][0]["state"],
            "occupied"
        );

        let summary = reconcile_at(&store, lapse).await;
        assert_eq!(summary.presence_expired, 1);
        assert_eq!(summary.stop_requested, 0);
        let session = session_json(&service, &id).await;
        assert_eq!(session["state"], "active");
        assert_eq!(session["player_slots"][0]["state"], "disconnected");
        assert_eq!(session["player_slots"][0]["seat_id"], "seat-one");
        let grace_end = session["player_slots"][0]["lease_expires_unix_ms"]
            .as_u64()
            .unwrap();
        assert_eq!(grace_end, lapse + duration_ms(DEFAULT_GRANT_TTL));

        // The same seat can still reclaim its slot during grace.
        assert!(reconcile_at(&store, grace_end - 1).await.is_empty());
        let summary = reconcile_at(&store, grace_end).await;
        assert_eq!(summary.stop_requested, 1);
        let session = session_json(&service, &id).await;
        assert_eq!(session["state"], "stopping");
        assert_eq!(session["player_slots"][0]["state"], "open");
    }

    #[tokio::test]
    async fn reconcile_honors_explicit_disconnect_grace() {
        let (service, store, id) = reconcile_fixture(ACTIVE).await;
        let (_, disconnected) = request_json(
            service.clone(),
            Method::POST,
            &format!("/api/v1/sessions/{id}/player-slots/1/disconnect"),
            Some(json!({"seat_id":"seat-one"})),
        )
        .await;
        let grace_end = disconnected["player_slots"][0]["lease_expires_unix_ms"]
            .as_u64()
            .unwrap();

        // Regression: a disconnected slot is a participant, so the very next
        // pass must not end the game while the player may still reconnect.
        assert!(
            reconcile_at(&store, unix_time_ms() + 30_000)
                .await
                .is_empty()
        );
        assert_eq!(session_json(&service, &id).await["state"], "active");

        assert_eq!(reconcile_at(&store, grace_end).await.stop_requested, 1);
        assert_eq!(session_json(&service, &id).await["state"], "stopping");
    }

    #[tokio::test]
    async fn spectator_grant_keeps_unplayed_session_until_it_expires() {
        let (service, store, id) = reconcile_fixture(ACTIVE).await;
        let (status, viewer) = request_json(
            service.clone(),
            Method::POST,
            &format!("/api/v1/sessions/{id}/spectators"),
            Some(json!({"seat_id":"viewer","destination_address":"192.0.2.25"})),
        )
        .await;
        assert_eq!(status, 201);
        let (_, left) = request_json(
            service.clone(),
            Method::POST,
            &format!("/api/v1/sessions/{id}/player-slots/1/release"),
            Some(json!({"seat_id":"seat-one"})),
        )
        .await;
        assert_eq!(left["state"], "active");
        let expires = viewer["expires_unix_ms"].as_u64().unwrap();

        assert!(reconcile_at(&store, expires - 1).await.is_empty());
        assert_eq!(reconcile_at(&store, expires).await.stop_requested, 1);
        assert_eq!(session_json(&service, &id).await["state"], "stopping");
    }

    #[tokio::test]
    async fn explicit_leave_preserves_another_players_reconnect_grace() {
        let (service, store, id) = reconcile_fixture(ACTIVE).await;
        for action in ["reserve", "connect"] {
            let (status, _) = request_json(
                service.clone(),
                Method::POST,
                &format!("/api/v1/sessions/{id}/player-slots/2/{action}"),
                Some(json!({"seat_id":"seat-two"})),
            )
            .await;
            assert_eq!(status, 200, "{action}");
        }
        let (_, disconnected) = request_json(
            service.clone(),
            Method::POST,
            &format!("/api/v1/sessions/{id}/player-slots/1/disconnect"),
            Some(json!({"seat_id":"seat-one"})),
        )
        .await;
        let grace_end = disconnected["player_slots"][0]["lease_expires_unix_ms"]
            .as_u64()
            .unwrap();
        let (_, left) = request_json(
            service.clone(),
            Method::POST,
            &format!("/api/v1/sessions/{id}/player-slots/2/release"),
            Some(json!({"seat_id":"seat-two"})),
        )
        .await;
        assert_eq!(left["state"], "active", "player 1 may still reconnect");

        assert_eq!(reconcile_at(&store, grace_end).await.stop_requested, 1);
        assert_eq!(session_json(&service, &id).await["state"], "stopping");
    }

    #[tokio::test]
    async fn stuck_launch_transitions_are_stopped_after_the_timeout() {
        for advance_to in [&[][..], &["starting"][..]] {
            let (service, store, id) = reconcile_fixture(advance_to).await;
            let updated = unix_time_ms();
            assert!(
                reconcile_at(&store, updated + TEST_TRANSITION_TIMEOUT_MS - 1_000)
                    .await
                    .is_empty()
            );
            let summary = reconcile_at(&store, updated + TEST_TRANSITION_TIMEOUT_MS + 1_000).await;
            assert_eq!(summary.stop_requested, 1, "{advance_to:?}");
            assert_eq!(session_json(&service, &id).await["state"], "stopping");
        }
    }

    #[tokio::test]
    async fn unacknowledged_stop_is_terminated_and_leaves_host_assignments() {
        let (service, store, id) = reconcile_fixture(ACTIVE).await;
        let (_, stopping) = request_json(
            service.clone(),
            Method::POST,
            &format!("/api/v1/sessions/{id}/stop"),
            None,
        )
        .await;
        assert_eq!(stopping["state"], "stopping");
        let requested = unix_time_ms();
        assert!(
            reconcile_at(&store, requested + TEST_STOPPING_TIMEOUT_MS - 1_000)
                .await
                .is_empty()
        );
        let summary = reconcile_at(&store, requested + TEST_STOPPING_TIMEOUT_MS + 1_000).await;
        assert_eq!(summary.terminated, 1);
        let session = session_json(&service, &id).await;
        assert_eq!(session["state"], "terminated");
        assert_eq!(session["failure_reason"], "graceful stop timed out");

        let (status, assignments) = request_json(
            service,
            Method::GET,
            "/api/v1/runtime-hosts/reference-linux/sessions",
            None,
        )
        .await;
        assert_eq!(status, 200);
        assert!(
            assignments["sessions"]
                .as_array()
                .unwrap()
                .iter()
                .all(|assignment| assignment["session_id"] != id.as_str()),
            "the agent reaps runtimes that are no longer assigned"
        );
    }

    #[tokio::test]
    async fn unhealthy_session_with_players_is_not_timed_out() {
        let (service, store, id) = reconcile_fixture(ACTIVE).await;
        let (status, unhealthy) = request_json(
            service.clone(),
            Method::PUT,
            &format!("/api/v1/runtime-hosts/reference-linux/sessions/{id}/state"),
            Some(json!({"state":"unhealthy","failure_reason":"encoder stalled"})),
        )
        .await;
        assert_eq!(status, 200, "{unhealthy}");
        let later = unix_time_ms() + 24 * 60 * 60 * 1000;
        assert!(reconcile_at(&store, later).await.is_empty());
        assert_eq!(session_json(&service, &id).await["state"], "unhealthy");
    }

    #[tokio::test]
    async fn upgrade_clears_unenforced_legacy_occupied_leases_once() {
        let directory = tempfile::tempdir().unwrap();
        let database = directory.path().join("control-plane.sqlite3");
        let service = app_with_database(&database, DEFAULT_OFFLINE_AFTER)
            .await
            .unwrap();
        register_host_and_catalog(&service).await;
        let (_, created) = request_json(
            service.clone(),
            Method::POST,
            "/api/v1/sessions",
            Some(session_request("seat-one")),
        )
        .await;
        let id = created["id"].as_str().unwrap().to_owned();
        drop(service);

        // Recreate a pre-upgrade row: creator lease set to the grant expiry.
        {
            let connection = tokio_rusqlite::rusqlite::Connection::open(&database).unwrap();
            let json: String = connection
                .query_row(
                    "SELECT player_slots_json FROM sessions WHERE id = ?1",
                    [&id],
                    |row| row.get(0),
                )
                .unwrap();
            let mut slots: Vec<Value> = serde_json::from_str(&json).unwrap();
            slots[0]["lease_expires_unix_ms"] = json!(1);
            connection
                .execute(
                    "UPDATE sessions SET player_slots_json = ?2 WHERE id = ?1",
                    tokio_rusqlite::params![id, serde_json::to_string(&slots).unwrap()],
                )
                .unwrap();
            connection.execute_batch("PRAGMA user_version = 0").unwrap();
        }

        let reopened = app_with_database(&database, DEFAULT_OFFLINE_AFTER)
            .await
            .unwrap();
        let session = session_json(&reopened, &id).await;
        assert_eq!(session["player_slots"][0]["state"], "occupied");
        assert!(session["player_slots"][0]["lease_expires_unix_ms"].is_null());
        let connection = tokio_rusqlite::rusqlite::Connection::open(&database).unwrap();
        let version: i64 = connection
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .unwrap();
        assert_eq!(version, 1);
    }

    #[tokio::test]
    async fn last_explicit_player_leave_requests_shutdown_and_frees_seat_immediately() {
        let (service, id) = active_leave_fixture().await;
        let path = format!("/api/v1/sessions/{id}/player-slots/1/release");
        let (wrong, _) = request_json(
            service.clone(),
            Method::POST,
            &path,
            Some(json!({"seat_id":"intruder"})),
        )
        .await;
        assert_eq!(wrong, 409);
        let (status, left) = request_json(
            service.clone(),
            Method::POST,
            &path,
            Some(json!({"seat_id":"seat-one"})),
        )
        .await;
        assert_eq!(status, 200);
        assert_eq!(left["state"], "stopping");
        assert_eq!(left["player_slots"][0]["state"], "open");
        let (status, next) = request_json(
            service.clone(),
            Method::POST,
            "/api/v1/sessions",
            Some(session_request("seat-one")),
        )
        .await;
        assert_eq!(status, 201);
        assert_ne!(next["id"], id);
        assert_ne!(
            next["connection_grant"]["input_udp_port"],
            left["connection_grant"]["input_udp_port"]
        );
        let (_, assignments) = request_json(
            service.clone(),
            Method::GET,
            "/api/v1/runtime-hosts/reference-linux/sessions",
            None,
        )
        .await;
        assert!(
            assignments["sessions"]
                .as_array()
                .unwrap()
                .iter()
                .any(|session| session["session_id"] == id && session["state"] == "stopping")
        );
        let (status, stopped) = request_json(
            service,
            Method::PUT,
            &format!("/api/v1/runtime-hosts/reference-linux/sessions/{id}/state"),
            Some(json!({"state":"stopped"})),
        )
        .await;
        assert_eq!(status, 200);
        assert_eq!(stopped["state"], "stopped");
    }

    #[tokio::test]
    async fn leaving_creator_keeps_other_player_running_without_locking_the_departed_seat() {
        let (service, id) = active_leave_fixture().await;
        for action in ["reserve", "connect"] {
            let (status, _) = request_json(
                service.clone(),
                Method::POST,
                &format!("/api/v1/sessions/{id}/player-slots/2/{action}"),
                Some(json!({"seat_id":"seat-two"})),
            )
            .await;
            assert_eq!(status, 200);
        }
        // A joined player cannot also allocate another game while still playing.
        let (busy, _) = request_json(
            service.clone(),
            Method::POST,
            "/api/v1/sessions",
            Some(session_request("seat-two")),
        )
        .await;
        assert_eq!(busy, 409);
        let (_, left) = request_json(
            service.clone(),
            Method::POST,
            &format!("/api/v1/sessions/{id}/player-slots/1/release"),
            Some(json!({"seat_id":"seat-one"})),
        )
        .await;
        assert_eq!(left["state"], "active");
        assert_eq!(left["player_slots"][1]["state"], "occupied");
        let (status, _) = request_json(
            service.clone(),
            Method::POST,
            "/api/v1/sessions",
            Some(session_request("seat-one")),
        )
        .await;
        assert_eq!(status, 201);
        let (_, final_leave) = request_json(
            service,
            Method::POST,
            &format!("/api/v1/sessions/{id}/player-slots/2/release"),
            Some(json!({"seat_id":"seat-two"})),
        )
        .await;
        assert_eq!(final_leave["state"], "stopping");
    }

    #[tokio::test]
    async fn spectators_keep_game_alive_until_the_last_spectator_leaves() {
        let (service, id) = active_leave_fixture().await;
        let mut grants = Vec::new();
        for seat in ["viewer-one", "viewer-two"] {
            let (status, grant) = request_json(
                service.clone(),
                Method::POST,
                &format!("/api/v1/sessions/{id}/spectators"),
                Some(json!({"seat_id":seat,"destination_address":"192.0.2.25"})),
            )
            .await;
            assert_eq!(status, 201);
            grants.push(grant["id"].as_str().unwrap().to_owned());
        }
        let (_, left) = request_json(
            service.clone(),
            Method::POST,
            &format!("/api/v1/sessions/{id}/player-slots/1/release"),
            Some(json!({"seat_id":"seat-one"})),
        )
        .await;
        assert_eq!(left["state"], "active");
        for (index, seat) in ["viewer-one", "viewer-two"].iter().enumerate() {
            let path = format!("/api/v1/sessions/{id}/spectators/{}", grants[index]);
            let (wrong, _) = request_json(
                service.clone(),
                Method::DELETE,
                &path,
                Some(json!({"seat_id":"wrong-viewer"})),
            )
            .await;
            assert_eq!(wrong, 404);
            let (status, left) = request_json(
                service.clone(),
                Method::DELETE,
                &path,
                Some(json!({"seat_id":seat})),
            )
            .await;
            assert_eq!(status, 200);
            assert_eq!(
                left["state"],
                if index == 0 { "active" } else { "stopping" }
            );
        }
    }

    #[tokio::test]
    async fn temporary_disconnect_retains_grace_but_explicit_leave_does_not() {
        let (service, id) = active_leave_fixture().await;
        let (_, disconnected) = request_json(
            service.clone(),
            Method::POST,
            &format!("/api/v1/sessions/{id}/player-slots/1/disconnect"),
            Some(json!({"seat_id":"seat-one"})),
        )
        .await;
        assert_eq!(disconnected["state"], "active");
        assert_eq!(disconnected["player_slots"][0]["state"], "disconnected");
        // Another seat releasing an already-open slot must not terminate the grace session.
        let (_, noop) = request_json(
            service.clone(),
            Method::POST,
            &format!("/api/v1/sessions/{id}/player-slots/2/release"),
            Some(json!({"seat_id":"intruder"})),
        )
        .await;
        assert_eq!(noop["state"], "active");
        let (_, left) = request_json(
            service,
            Method::POST,
            &format!("/api/v1/sessions/{id}/player-slots/1/release"),
            Some(json!({"seat_id":"seat-one"})),
        )
        .await;
        assert_eq!(left["state"], "stopping");
    }

    #[tokio::test]
    async fn reconciler_uses_configured_reconnect_grace() {
        let mut state = AppState::in_memory(DEFAULT_OFFLINE_AFTER).await.unwrap();
        state.reconnect_grace_ms = 45_000;
        let config = super::SessionReconcileConfig {
            interval: Duration::from_secs(30),
            transition_timeout: Duration::from_secs(120),
            stopping_timeout: Duration::from_secs(90),
        };
        assert_eq!(
            super::ReconcileTimings::new(&state, &config),
            super::ReconcileTimings {
                transition_timeout_ms: 120_000,
                stopping_timeout_ms: 90_000,
                disconnect_grace_ms: 45_000,
            }
        );
    }

    #[tokio::test]
    async fn disconnect_uses_configured_reconnect_grace_and_reserve_keeps_grant_lease() {
        let grace_ms = 45_000;
        let mut state = AppState::in_memory(DEFAULT_OFFLINE_AFTER).await.unwrap();
        state.reconnect_grace_ms = grace_ms;
        let (service, id) = active_session_on(app_with_state(state)).await;

        let before = unix_time_ms();
        let (status, disconnected) = request_json(
            service.clone(),
            Method::POST,
            &format!("/api/v1/sessions/{id}/player-slots/1/disconnect"),
            Some(json!({"seat_id":"seat-one"})),
        )
        .await;
        let after = unix_time_ms();
        assert_eq!(status, 200);
        assert_eq!(disconnected["player_slots"][0]["state"], "disconnected");
        let grace_expiry = disconnected["player_slots"][0]["lease_expires_unix_ms"]
            .as_u64()
            .unwrap();
        assert!((before + grace_ms..=after + grace_ms).contains(&grace_expiry));

        let before = unix_time_ms();
        let (status, reserved) = request_json(
            service,
            Method::POST,
            &format!("/api/v1/sessions/{id}/player-slots/2/reserve"),
            Some(json!({"seat_id":"seat-two"})),
        )
        .await;
        let after = unix_time_ms();
        assert_eq!(status, 200);
        assert_eq!(reserved["player_slots"][1]["state"], "reserved");
        let reserve_expiry = reserved["player_slots"][1]["lease_expires_unix_ms"]
            .as_u64()
            .unwrap();
        let grant_ttl_ms = duration_ms(DEFAULT_GRANT_TTL);
        assert!((before + grant_ttl_ms..=after + grant_ttl_ms).contains(&reserve_expiry));
    }

    #[tokio::test]
    async fn pending_join_is_protected_and_simultaneous_final_leaves_cannot_miss_shutdown() {
        let (service, id) = active_leave_fixture().await;
        let (_, reserved) = request_json(
            service.clone(),
            Method::POST,
            &format!("/api/v1/sessions/{id}/player-slots/2/reserve"),
            Some(json!({"seat_id":"seat-two"})),
        )
        .await;
        assert_eq!(reserved["player_slots"][1]["state"], "reserved");
        let (_, left) = request_json(
            service.clone(),
            Method::POST,
            &format!("/api/v1/sessions/{id}/player-slots/1/release"),
            Some(json!({"seat_id":"seat-one"})),
        )
        .await;
        assert_eq!(left["state"], "active");
        let (_, viewer) = request_json(
            service.clone(),
            Method::POST,
            &format!("/api/v1/sessions/{id}/spectators"),
            Some(json!({"seat_id":"viewer","destination_address":"192.0.2.25"})),
        )
        .await;
        let release = format!("/api/v1/sessions/{id}/player-slots/2/release");
        let view = format!(
            "/api/v1/sessions/{id}/spectators/{}",
            viewer["id"].as_str().unwrap()
        );
        let (player, spectator) = tokio::join!(
            request_json(
                service.clone(),
                Method::POST,
                &release,
                Some(json!({"seat_id":"seat-two"}))
            ),
            request_json(
                service.clone(),
                Method::DELETE,
                &view,
                Some(json!({"seat_id":"viewer"}))
            ),
        );
        assert_eq!(player.0, 200);
        assert_eq!(spectator.0, 200);
        let (_, final_state) = request_json(
            service,
            Method::GET,
            &format!("/api/v1/sessions/{id}"),
            None,
        )
        .await;
        assert_eq!(final_state["state"], "stopping");
    }

    fn registration() -> Value {
        json!({
            "display_name": "Reference Linux Host",
            "agent_version": "0.1.0",
            "capabilities": {
                "data_plane_address": "127.0.0.1",
                "operating_system": "linux",
                "architecture": "x86_64",
                "logical_cpu_count": 4,
                "memory_bytes": 17_179_869_184_u64,
                "encoder_names": ["libx264", "h264_qsv"],
                "emulator_adapters": ["mame"]
            }
        })
    }

    fn catalog() -> Value {
        json!({
            "games": [{
                "id": "tmnt",
                "display_name": "Teenage Mutant Ninja Turtles",
                "rom_name": "tmnt",
                "profile": {
                    "width": 320,
                    "height": 224,
                    "refresh_hz": 60.0,
                    "rotation_degrees": 0,
                    "max_players": 4,
                    "buttons_per_player": 2,
                    "supports_save_state": true
                }
            }]
        })
    }

    async fn request_json(
        app: axum::Router,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> (u16, Value) {
        let mut request = Request::builder().method(method).uri(path);
        if path.starts_with("/api/v1/") {
            request = request.header("authorization", "Bearer test-seat-token");
        }
        let body = if let Some(body) = body {
            request = request.header("content-type", "application/json");
            Body::from(serde_json::to_vec(&body).unwrap())
        } else {
            Body::empty()
        };
        let response = app.oneshot(request.body(body).unwrap()).await.unwrap();
        let status = response.status().as_u16();
        let body = response.into_body().collect().await.unwrap().to_bytes();
        (status, serde_json::from_slice(&body).unwrap())
    }

    async fn request_bytes(
        app: axum::Router,
        method: Method,
        path: &str,
    ) -> (u16, Option<String>, Vec<u8>) {
        let mut request = Request::builder().method(method).uri(path);
        if path.starts_with("/api/v1/") {
            request = request.header("authorization", "Bearer test-seat-token");
        }
        let response = app
            .oneshot(request.body(Body::empty()).unwrap())
            .await
            .unwrap();
        let status = response.status().as_u16();
        let content_type = response
            .headers()
            .get("content-type")
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned);
        let body = response.into_body().collect().await.unwrap().to_bytes();
        (status, content_type, body.to_vec())
    }

    async fn request_raw(
        app: axum::Router,
        method: Method,
        path: &str,
        body: impl Into<Body>,
    ) -> (u16, Vec<u8>) {
        let mut request = Request::builder().method(method).uri(path);
        if path.starts_with("/api/v1/") {
            request = request.header("authorization", "Bearer test-seat-token");
        }
        let response = app
            .oneshot(request.body(body.into()).unwrap())
            .await
            .unwrap();
        let status = response.status().as_u16();
        let body = response.into_body().collect().await.unwrap().to_bytes();
        (status, body.to_vec())
    }

    async fn get_json(path: &str) -> (u16, Value) {
        request_json(app().await.unwrap(), Method::GET, path, None).await
    }

    #[tokio::test]
    async fn health_endpoint_reports_ok() {
        let (status, body) = get_json("/health").await;
        assert_eq!(status, 200);
        assert_eq!(body, json!({ "status": "ok" }));
    }

    #[tokio::test]
    async fn readiness_endpoint_reports_ready() {
        let (status, body) = get_json("/ready").await;
        assert_eq!(status, 200);
        assert_eq!(body, json!({ "status": "ready" }));
    }

    #[tokio::test]
    async fn versioned_api_root_describes_the_service() {
        let (status, body) = get_json("/api/v1").await;
        assert_eq!(status, 200);
        assert_eq!(
            body,
            json!({
                "service": "4-play-control-plane",
                "api_version": "v1"
            })
        );
    }

    #[tokio::test]
    async fn admin_console_assets_are_served_without_api_auth() {
        let service = app().await.unwrap();

        let (index_status, index_content_type, index_body) =
            request_bytes(service.clone(), Method::GET, "/admin").await;
        let (script_status, script_content_type, script_body) =
            request_bytes(service.clone(), Method::GET, "/admin/app.js").await;
        let (upload_status, _, upload_body) =
            request_bytes(service.clone(), Method::GET, "/admin/asset-upload.js").await;
        let (provider_status, _, provider_body) =
            request_bytes(service.clone(), Method::GET, "/admin/metadata-provider.js").await;
        let (capture_status, capture_content_type, capture_body) =
            request_bytes(service.clone(), Method::GET, "/admin/capture").await;
        let (capture_script_status, capture_script_content_type, capture_script_body) =
            request_bytes(service.clone(), Method::GET, "/admin/capture.js").await;
        let (logo_status, logo_content_type, logo_body) =
            request_bytes(service.clone(), Method::GET, "/admin/app-logo.png").await;
        let (styles_status, styles_content_type, styles_body) =
            request_bytes(service, Method::GET, "/admin/styles.css").await;

        assert_eq!(index_status, 200);
        assert_eq!(
            index_content_type.as_deref(),
            Some("text/html; charset=utf-8")
        );
        let index_body = String::from_utf8(index_body).unwrap();
        assert!(index_body.contains("4-Play Admin"));
        assert!(index_body.contains("data-admin-view=\"overview\""));
        assert!(index_body.contains("data-admin-view=\"access\""));
        assert!(index_body.contains("id=\"delete-game-dialog\""));
        assert!(index_body.contains("/admin/asset-upload.js"));
        assert!(index_body.contains("/admin/metadata-provider.js"));
        assert!(index_body.contains("/admin/app-logo.png"));
        assert_eq!(logo_status, 200);
        assert_eq!(logo_content_type.as_deref(), Some("image/png"));
        assert!(logo_body.starts_with(b"\x89PNG\r\n\x1a\n"));
        assert_eq!(provider_status, 200);
        assert!(
            String::from_utf8(provider_body)
                .unwrap()
                .contains("approvedPatch")
        );
        assert_eq!(upload_status, 200);
        assert!(
            String::from_utf8(upload_body)
                .unwrap()
                .contains("validateUpload")
        );
        assert!(index_body.contains("id=\"webrtc-status\""));

        assert_eq!(script_status, 200);
        assert_eq!(
            script_content_type.as_deref(),
            Some("text/javascript; charset=utf-8")
        );
        let script_body = String::from_utf8(script_body).unwrap();
        assert!(script_body.contains("fourplay.adminToken"));
        assert!(
            script_body.find("let loadGameImport").unwrap()
                < script_body.find("addEventListener(\"submit\"").unwrap()
        );
        assert!(
            script_body.find("const viewMeta").unwrap()
                < script_body.find("showView(location.hash").unwrap()
        );
        assert!(script_body.contains("primaryMediaPath"));
        assert!(script_body.contains("loadMediaPreviews"));
        assert!(script_body.contains("Media not uploaded"));
        assert!(script_body.contains("Replace existing asset?"));
        assert!(script_body.contains("Upload asset"));
        assert!(script_body.contains("Save metadata"));
        assert!(script_body.contains("Player slot metadata"));
        assert!(script_body.contains("Producer notes"));
        assert!(script_body.contains("Server notes loaded"));
        assert!(script_body.contains("Copy session summary"));
        assert!(script_body.contains("Stale >10m"));
        assert!(script_body.contains("Request stale cleanup"));
        assert!(script_body.contains("Request stop"));
        assert!(script_body.contains("Strict idle smoke"));
        assert!(script_body.contains("Release production spectator feed"));
        assert!(script_body.contains("Stop session"));
        assert!(script_body.contains("/admin/capture?"));
        assert!(script_body.contains("/api/v1/experimental/webrtc/status"));
        assert!(script_body.contains("webrtcSummary"));
        assert!(script_body.contains("Hosts gated"));
        assert!(script_body.contains("web_rtc"));

        assert_eq!(capture_status, 200);
        assert_eq!(
            capture_content_type.as_deref(),
            Some("text/html; charset=utf-8")
        );
        assert!(
            String::from_utf8(capture_body)
                .unwrap()
                .contains("4-Play Production Capture")
        );

        assert_eq!(capture_script_status, 200);
        assert_eq!(
            capture_script_content_type.as_deref(),
            Some("text/javascript; charset=utf-8")
        );
        assert!(
            String::from_utf8(capture_script_body)
                .unwrap()
                .contains("capture-title")
        );

        assert_eq!(styles_status, 200);
        assert_eq!(
            styles_content_type.as_deref(),
            Some("text/css; charset=utf-8")
        );
        assert!(String::from_utf8(styles_body).unwrap().contains("--accent"));
    }

    #[tokio::test]
    async fn seat_client_assets_are_served_without_api_auth() {
        let service = app().await.unwrap();

        let (index_status, index_content_type, index_body) =
            request_bytes(service.clone(), Method::GET, "/client").await;
        let (script_status, script_content_type, script_body) =
            request_bytes(service.clone(), Method::GET, "/client/app.js").await;
        let (media_status, media_content_type, media_body) =
            request_bytes(service.clone(), Method::GET, "/client/media.js").await;
        let (spectator_status, _, spectator_body) =
            request_bytes(service.clone(), Method::GET, "/client/spectator.js").await;
        let (carousel_status, carousel_content_type, carousel_body) =
            request_bytes(service.clone(), Method::GET, "/client/carousel.js").await;
        let (styles_status, styles_content_type, styles_body) =
            request_bytes(service, Method::GET, "/client/styles.css").await;

        assert_eq!(index_status, 200);
        assert_eq!(
            index_content_type.as_deref(),
            Some("text/html; charset=utf-8")
        );
        let index_body = String::from_utf8(index_body).unwrap();
        assert!(index_body.contains("Seat Client"));
        assert!(index_body.contains("id=\"browser-media-status\""));
        assert!(index_body.contains("id=\"browser-player\""));
        assert!(index_body.contains("id=\"browser-media-video\""));
        assert!(index_body.contains("id=\"reconnect-browser-media\""));
        assert!(index_body.contains("/client/media.js"));
        assert!(index_body.contains("/client/spectator.js"));
        assert!(index_body.contains("/client/carousel.js"));
        assert!(index_body.contains("id=\"game-carousel\""));
        assert_eq!(carousel_status, 200);
        assert_eq!(
            carousel_content_type.as_deref(),
            Some("text/javascript; charset=utf-8")
        );
        assert!(
            String::from_utf8(carousel_body)
                .unwrap()
                .contains("GameSelection")
        );
        assert!(index_body.contains("id=\"spectator-actions\""));
        assert_eq!(spectator_status, 200);
        assert!(
            String::from_utf8(spectator_body)
                .unwrap()
                .contains("SpectatorOverlay")
        );
        assert_eq!(media_status, 200);
        assert_eq!(
            media_content_type.as_deref(),
            Some("text/javascript; charset=utf-8")
        );
        assert!(
            String::from_utf8(media_body)
                .unwrap()
                .contains("BrowserMediaMonitor")
        );

        assert_eq!(script_status, 200);
        assert_eq!(
            script_content_type.as_deref(),
            Some("text/javascript; charset=utf-8")
        );
        let script_body = String::from_utf8(script_body).unwrap();
        assert!(script_body.contains("fourplay.clientToken"));
        assert!(script_body.contains("const clientApi"));
        assert!(script_body.contains("fourplay.destinationIp"));
        assert!(script_body.contains("findOwnDisconnectedSlot"));
        assert!(script_body.contains("async function startGame"));
        assert!(script_body.contains("async function joinPlayerSlot"));
        assert!(script_body.contains("async function leavePlayerSlot"));
        assert!(script_body.contains("async function spectateSession"));
        assert!(script_body.contains("renderRunningGameSessions"));
        assert!(script_body.contains("renderInlineSession"));
        assert!(script_body.contains("publicPlayerHandoff"));
        assert!(script_body.contains("publicSpectatorHandoff"));
        assert!(script_body.contains("destinationAddressWarning"));
        assert!(script_body.contains("This matches the 4-Play server IP"));
        assert!(script_body.contains("destinationMismatchBadge"));
        assert!(script_body.contains("sessionStateTone"));
        assert!(script_body.contains("loadBrowserMediaStatus"));
        assert!(script_body.contains("renderBrowserMediaStatus"));
        assert!(script_body.contains("/api/v1/experimental/webrtc/status"));
        assert!(script_body.contains("Browser media ready"));
        assert!(script_body.contains("WebRTC host gated"));
        assert!(script_body.contains("startBrowserMedia"));
        assert!(script_body.contains("waitForIceGathering"));
        assert!(script_body.contains("Open in browser player"));
        assert!(script_body.contains("playerRuntimePanel"));
        assert!(script_body.contains("spectatorRuntimeCommands"));
        assert!(script_body.contains("Input token is intentionally not displayed"));
        assert!(script_body.contains("mediaReceiverCommands"));
        assert!(script_body.contains("POST"));

        assert_eq!(styles_status, 200);
        assert_eq!(
            styles_content_type.as_deref(),
            Some("text/css; charset=utf-8")
        );
        assert!(String::from_utf8(styles_body).unwrap().contains("--accent"));
    }

    #[tokio::test]
    async fn webrtc_test_assets_are_served_without_api_auth() {
        let service = app().await.unwrap();

        let (index_status, index_content_type, index_body) =
            request_bytes(service.clone(), Method::GET, "/webrtc-test").await;
        let (script_status, script_content_type, script_body) =
            request_bytes(service.clone(), Method::GET, "/webrtc-test/app.js").await;
        let (styles_status, styles_content_type, styles_body) =
            request_bytes(service, Method::GET, "/webrtc-test/styles.css").await;

        assert_eq!(index_status, 200);
        assert_eq!(
            index_content_type.as_deref(),
            Some("text/html; charset=utf-8")
        );
        let index_body = String::from_utf8(index_body).unwrap();
        assert!(index_body.contains("WebRTC browser playback test"));
        assert!(index_body.contains("Create SDP offer"));
        assert!(index_body.contains("Control-plane WebRTC readiness"));
        assert!(index_body.contains("Receiver stats"));

        assert_eq!(script_status, 200);
        assert_eq!(
            script_content_type.as_deref(),
            Some("text/javascript; charset=utf-8")
        );
        let script_body = String::from_utf8(script_body).unwrap();
        assert!(script_body.contains("RTCPeerConnection"));
        assert!(script_body.contains("addTransceiver"));
        assert!(script_body.contains("createOffer"));
        assert!(script_body.contains("signalPublisher"));
        assert!(script_body.contains("loadControlPlaneStatus"));
        assert!(script_body.contains("session_publisher_status"));
        assert!(script_body.contains("getStats"));

        assert_eq!(styles_status, 200);
        assert_eq!(
            styles_content_type.as_deref(),
            Some("text/css; charset=utf-8")
        );
        assert!(String::from_utf8(styles_body).unwrap().contains("--accent"));
    }

    #[tokio::test]
    async fn experimental_webrtc_status_reports_fail_closed_readiness() {
        let (status, body) = request_json(
            app().await.unwrap(),
            Method::GET,
            "/api/v1/experimental/webrtc/status",
            None,
        )
        .await;

        assert_eq!(status, 200);
        assert_eq!(body["test_pattern_proxy_configured"], false);
        assert_eq!(
            body["test_pattern_offer_path"],
            "/api/v1/experimental/webrtc/test-pattern/offer"
        );
        assert_eq!(body["session_offer_endpoint_available"], true);
        assert_eq!(body["session_publisher_available"], false);
        assert_eq!(body["session_publisher_status"], "no_advertising_hosts");
        assert_eq!(body["web_rtc_runtime_hosts"], json!([]));
    }

    #[tokio::test]
    async fn experimental_webrtc_status_lists_advertising_hosts() {
        let service = app().await.unwrap();
        let mut host = registration();
        host["capabilities"]["media_transports"] = json!(["udp_mpeg_ts", "web_rtc"]);
        let (register_status, _) = request_json(
            service.clone(),
            Method::PUT,
            "/api/v1/runtime-hosts/reference-linux",
            Some(host),
        )
        .await;
        assert_eq!(register_status, 201);

        let (status, body) = request_json(
            service,
            Method::GET,
            "/api/v1/experimental/webrtc/status",
            None,
        )
        .await;

        assert_eq!(status, 200);
        assert_eq!(body["session_publisher_available"], false);
        assert_eq!(
            body["session_publisher_status"],
            "offer_routing_not_implemented"
        );
        assert_eq!(body["web_rtc_runtime_hosts"], json!(["reference-linux"]));
    }

    #[tokio::test]
    async fn experimental_webrtc_status_reports_configured_session_publisher() {
        let mut state = AppState::in_memory(DEFAULT_OFFLINE_AFTER).await.unwrap();
        state.webrtc_session_publisher_url_template =
            Some("http://127.0.0.1:43000/sessions/{session_id}/offer".to_owned());
        let service = app_with_state(state);

        let (status, body) = request_json(
            service,
            Method::GET,
            "/api/v1/experimental/webrtc/status",
            None,
        )
        .await;

        assert_eq!(status, 200);
        assert_eq!(body["session_publisher_available"], true);
        assert_eq!(body["session_publisher_status"], "configured");
    }

    #[tokio::test]
    async fn protected_api_requires_a_bearer_token() {
        let response = app()
            .await
            .unwrap()
            .oneshot(Request::get("/api/v1/games").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(response.status(), 401);
        let body = response.into_body().collect().await.unwrap().to_bytes();
        let error: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(error["code"], "authentication_required");
    }

    #[tokio::test]
    async fn experimental_webrtc_proxy_requires_configured_publisher() {
        let (status, body) = request_json(
            app().await.unwrap(),
            Method::POST,
            "/api/v1/experimental/webrtc/test-pattern/offer",
            Some(json!({
                "seat_id": "webrtc-test-seat",
                "role": "spectator",
                "sdp_offer": "v=0\r\nm=video 9 UDP/TLS/RTP/SAVPF 96\r\n"
            })),
        )
        .await;

        assert_eq!(status, 503);
        assert_eq!(body["code"], "webrtc_test_publisher_unavailable");
    }

    #[tokio::test]
    async fn experimental_webrtc_proxy_validates_sdp_offer() {
        let (status, body) = request_json(
            app().await.unwrap(),
            Method::POST,
            "/api/v1/experimental/webrtc/test-pattern/offer",
            Some(json!({
                "seat_id": "webrtc-test-seat",
                "role": "spectator",
                "sdp_offer": "not sdp"
            })),
        )
        .await;

        assert_eq!(status, 400);
        assert_eq!(body["code"], "invalid_sdp_offer");
    }

    #[tokio::test]
    async fn experimental_webrtc_proxy_forwards_offer_to_configured_publisher() {
        let publisher = Router::new().route(
            "/offer",
            axum_post(|body: String| async move {
                assert!(body.starts_with("v=0"));
                "v=0\r\nm=video 9 UDP/TLS/RTP/SAVPF 96\r\n"
            }),
        );
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let publisher_url = format!("http://{}/offer", listener.local_addr().unwrap());
        tokio::spawn(async move {
            axum::serve(listener, publisher).await.unwrap();
        });

        let mut state = AppState::in_memory(DEFAULT_OFFLINE_AFTER).await.unwrap();
        state.webrtc_test_pattern_publisher_url = Some(publisher_url);
        let service = app_with_state(state);

        let (status, body) = request_json(
            service,
            Method::POST,
            "/api/v1/experimental/webrtc/test-pattern/offer",
            Some(json!({
                "seat_id": "webrtc-test-seat",
                "role": "spectator",
                "sdp_offer": "v=0\r\nm=video 9 UDP/TLS/RTP/SAVPF 96\r\n"
            })),
        )
        .await;

        assert_eq!(status, 200);
        assert_eq!(body["session_id"], "experimental-test-pattern");
        assert_eq!(body["media_transport"], "web_rtc");
        assert!(body["sdp_answer"].as_str().unwrap().starts_with("v=0"));
    }

    #[tokio::test]
    async fn session_webrtc_offer_validates_sdp_before_lookup() {
        let (status, body) = request_json(
            app().await.unwrap(),
            Method::POST,
            "/api/v1/sessions/missing-session/webrtc/offer",
            Some(json!({
                "seat_id": "seat-one",
                "role": "player",
                "player_number": 1,
                "sdp_offer": "not sdp"
            })),
        )
        .await;

        assert_eq!(status, 400);
        assert_eq!(body["code"], "invalid_sdp_offer");
    }

    #[tokio::test]
    async fn session_webrtc_offer_requires_existing_session() {
        let (status, body) = request_json(
            app().await.unwrap(),
            Method::POST,
            "/api/v1/sessions/missing-session/webrtc/offer",
            Some(json!({
                "seat_id": "seat-one",
                "role": "player",
                "player_number": 1,
                "sdp_offer": "v=0\r\nm=video 9 UDP/TLS/RTP/SAVPF 96\r\n"
            })),
        )
        .await;

        assert_eq!(status, 404);
        assert_eq!(body["code"], "session_not_found");
    }

    #[tokio::test]
    async fn session_webrtc_offer_fails_closed_until_session_publisher_exists() {
        let service = app().await.unwrap();
        register_host_and_catalog(&service).await;
        let (create_status, created) = request_json(
            service.clone(),
            Method::POST,
            "/api/v1/sessions",
            Some(session_request("seat-one")),
        )
        .await;
        assert_eq!(create_status, 201);
        let path = format!(
            "/api/v1/sessions/{}/webrtc/offer",
            created["id"].as_str().unwrap()
        );

        let (status, body) = request_json(
            service,
            Method::POST,
            &path,
            Some(json!({
                "seat_id": "seat-one",
                "role": "player",
                "player_number": 1,
                "sdp_offer": "v=0\r\nm=video 9 UDP/TLS/RTP/SAVPF 96\r\n"
            })),
        )
        .await;

        assert_eq!(status, 503);
        assert_eq!(body["code"], "webrtc_session_publisher_unavailable");
    }

    #[tokio::test]
    async fn session_webrtc_offer_forwards_to_configured_publisher() {
        let publisher = Router::new().route(
            "/sessions/{session_id}/offer",
            axum_post(
                |TestPath(session_id): TestPath<String>, headers: HeaderMap, body: String| async move {
                    assert!(!session_id.is_empty());
                    assert!(body.starts_with("v=0"));
                    assert_eq!(headers["x-4play-input-player"], "1");
                    assert_eq!(headers["x-4play-input-port"], "42000");
                    assert!(uuid::Uuid::parse_str(headers["x-4play-input-token"].to_str().unwrap()).is_ok());
                    assert!(uuid::Uuid::parse_str(headers["x-4play-input-peer"].to_str().unwrap()).is_ok());
                    if let Some(viewer) = headers.get("x-4play-viewer-key") {
                        assert_eq!(viewer, "seat-one:promote-grant");
                    }
                    "v=0\r\nm=video 9 UDP/TLS/RTP/SAVPF 96\r\n"
                },
            ),
        );
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let publisher_template = format!(
            "http://{}/sessions/{{session_id}}/offer",
            listener.local_addr().unwrap()
        );
        tokio::spawn(async move {
            axum::serve(listener, publisher).await.unwrap();
        });

        let mut state = AppState::in_memory(DEFAULT_OFFLINE_AFTER).await.unwrap();
        state.webrtc_session_publisher_url_template = Some(publisher_template);
        let service = app_with_state(state);
        register_host_and_catalog(&service).await;
        let (create_status, created) = request_json(
            service.clone(),
            Method::POST,
            "/api/v1/sessions",
            Some(session_request("seat-one")),
        )
        .await;
        assert_eq!(create_status, 201);
        assert_eq!(
            created["connection_grant"]["webrtc_signaling"]["offer_path"],
            format!(
                "/api/v1/sessions/{}/webrtc/offer",
                created["id"].as_str().unwrap()
            )
        );
        let session_id = created["id"].as_str().unwrap();
        let path = format!("/api/v1/sessions/{session_id}/webrtc/offer");

        let (status, body) = request_json(
            service.clone(),
            Method::POST,
            &path,
            Some(json!({
                "seat_id": "seat-one",
                "role": "player",
                "player_number": 1,
                "sdp_offer": "v=0\r\nm=video 9 UDP/TLS/RTP/SAVPF 96\r\n"
            })),
        )
        .await;

        assert_eq!(status, 200);
        assert_eq!(body["session_id"], session_id);
        assert_eq!(body["media_transport"], "web_rtc");
        assert!(body["sdp_answer"].as_str().unwrap().starts_with("v=0"));
        assert!(body["input_peer_id"].is_string());
        let (promotion_status, _) = request_json(
            service,
            Method::POST,
            &path,
            Some(json!({
                "seat_id": "seat-one", "role": "player", "player_number": 1,
                "spectator_grant_id": "promote-grant",
                "sdp_offer": "v=0\r\nm=video 9 UDP/TLS/RTP/SAVPF 96\r\n"
            })),
        )
        .await;
        assert_eq!(promotion_status, 200);
        assert!(
            !body
                .to_string()
                .contains(created["connection_grant"]["token"].as_str().unwrap())
        );
    }

    #[tokio::test]
    async fn browser_input_rejects_wrong_seat_or_slot_and_spectators_get_no_input() {
        let publisher = Router::new().route(
            "/sessions/{id}/offer",
            axum_post(|headers: HeaderMap| async move {
                assert!(!headers.contains_key("x-4play-input-token"));
                assert_eq!(headers["x-4play-viewer-key"], "seat-two:seat-view");
                "v=0\r\nm=video 9 UDP/TLS/RTP/SAVPF 96\r\n"
            }),
        );
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut state = AppState::in_memory(DEFAULT_OFFLINE_AFTER).await.unwrap();
        state.webrtc_session_publisher_url_template = Some(format!(
            "http://{}/sessions/{{session_id}}/offer",
            listener.local_addr().unwrap()
        ));
        tokio::spawn(async move {
            axum::serve(listener, publisher).await.unwrap();
        });
        let service = app_with_state(state);
        register_host_and_catalog(&service).await;
        let (_, created) = request_json(
            service.clone(),
            Method::POST,
            "/api/v1/sessions",
            Some(session_request("seat-one")),
        )
        .await;
        let id = created["id"].as_str().unwrap();
        let path = format!("/api/v1/sessions/{id}/webrtc/offer");
        for (seat, player) in [("seat-two", 1), ("seat-one", 2)] {
            let (status, _) = request_json(
                service.clone(),
                Method::POST,
                &path,
                Some(json!({
                    "seat_id": seat, "role": "player", "player_number": player,
                    "sdp_offer": "v=0\r\nm=video 9 UDP/TLS/RTP/SAVPF 96\r\n"
                })),
            )
            .await;
            assert_eq!(status, StatusCode::FORBIDDEN);
        }
        let (status, answer) = request_json(
            service.clone(),
            Method::POST,
            &path,
            Some(json!({
                "seat_id": "seat-two", "role": "spectator", "player_number": 1,
                "sdp_offer": "v=0\r\nm=video 9 UDP/TLS/RTP/SAVPF 96\r\n"
            })),
        )
        .await;
        assert_eq!(status, 200);
        assert!(answer["input_peer_id"].is_null());
        let (status, _) = request_json(
            service,
            Method::POST,
            &format!("/api/v1/sessions/{id}/player-slots/1/webrtc-input/lease"),
            Some(json!({"seat_id":"seat-two", "peer_id":uuid::Uuid::new_v4().to_string()})),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn webrtc_proxy_uses_transport_peer_not_spoofed_address_headers() {
        use std::sync::{Arc, Mutex};
        let addresses = Arc::new(Mutex::new(Vec::new()));
        let captured = addresses.clone();
        let publisher = Router::new().route(
            "/sessions/{id}/offer",
            axum_post(move |headers: HeaderMap| {
                let captured = captured.clone();
                async move {
                    captured.lock().unwrap().push(
                        headers
                            .get("x-4play-browser-ip")
                            .map(|value| value.to_str().unwrap().to_owned()),
                    );
                    "v=0\r\nm=video 9 UDP/TLS/RTP/SAVPF 96\r\n"
                }
            }),
        );
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut state = AppState::in_memory(DEFAULT_OFFLINE_AFTER).await.unwrap();
        state.webrtc_session_publisher_url_template = Some(format!(
            "http://{}/sessions/{{session_id}}/offer",
            listener.local_addr().unwrap()
        ));
        tokio::spawn(async move {
            axum::serve(listener, publisher).await.unwrap();
        });
        let service = app_with_state(state);
        register_host_and_catalog(&service).await;
        let (_, created) = request_json(
            service.clone(),
            Method::POST,
            "/api/v1/sessions",
            Some(session_request("seat-one")),
        )
        .await;
        let path = format!(
            "/api/v1/sessions/{}/webrtc/offer",
            created["id"].as_str().unwrap()
        );
        for peer in [
            Some("192.168.20.10:1234"),
            Some("192.168.0.186:1234"),
            Some("[::ffff:192.168.0.186]:1234"),
            Some("127.0.0.1:1234"),
            None,
        ] {
            let app = match peer {
                Some(address) => {
                    service
                        .clone()
                        .layer(axum::Extension(axum::extract::ConnectInfo(
                            address.parse::<std::net::SocketAddr>().unwrap(),
                        )))
                }
                None => service.clone(),
            };
            let request = Request::builder()
                .method(Method::POST)
                .uri(&path)
                .header("authorization", "Bearer test-seat-token")
                .header("content-type", "application/json")
                .header("x-4play-browser-ip", "10.0.0.99")
                .header("x-forwarded-for", "10.0.0.99")
                .header("forwarded", "for=10.0.0.99")
                .body(Body::from(
                    serde_json::to_vec(&json!({
                        "seat_id": "seat-one", "role": "player", "player_number": 1,
                        "sdp_offer": "v=0\r\nm=video 9 UDP/TLS/RTP/SAVPF 96\r\n"
                    }))
                    .unwrap(),
                ))
                .unwrap();
            let response = app.oneshot(request).await.unwrap();
            assert_eq!(response.status(), 200);
        }
        assert_eq!(
            *addresses.lock().unwrap(),
            vec![
                Some("192.168.20.10".to_owned()),
                Some("192.168.0.186".to_owned()),
                Some("192.168.0.186".to_owned()),
                None,
                None,
            ]
        );
    }

    #[tokio::test]
    async fn browser_input_lease_forwards_authorization_and_reports_stale_peer() {
        let peer = uuid::Uuid::new_v4().to_string();
        let expected_peer = peer.clone();
        let publisher = Router::new().route(
            "/sessions/{id}/input-lease",
            axum_post(move |headers: HeaderMap| {
                let expected_peer = expected_peer.clone();
                async move {
                    assert_eq!(headers["x-4play-input-player"], "1");
                    if headers["x-4play-input-peer"] == expected_peer {
                        StatusCode::NO_CONTENT
                    } else {
                        StatusCode::CONFLICT
                    }
                }
            }),
        );
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut state = AppState::in_memory(DEFAULT_OFFLINE_AFTER).await.unwrap();
        state.webrtc_session_publisher_url_template = Some(format!(
            "http://{}/sessions/{{session_id}}/offer",
            listener.local_addr().unwrap()
        ));
        tokio::spawn(async move {
            axum::serve(listener, publisher).await.unwrap();
        });
        let service = app_with_state(state);
        register_host_and_catalog(&service).await;
        let (_, created) = request_json(
            service.clone(),
            Method::POST,
            "/api/v1/sessions",
            Some(session_request("seat-one")),
        )
        .await;
        let path = format!(
            "/api/v1/sessions/{}/player-slots/1/webrtc-input/lease",
            created["id"].as_str().unwrap()
        );
        let id = created["id"].as_str().unwrap().to_owned();
        assert!(created["player_slots"][0]["lease_expires_unix_ms"].is_null());
        let before_renewal = unix_time_ms();
        let (status, _) = request_json(
            service.clone(),
            Method::POST,
            &path,
            Some(json!({"seat_id":"seat-one", "peer_id":peer})),
        )
        .await;
        assert_eq!(status, 200);
        // A confirmed live input peer is browser presence for the slot.
        let presence =
            session_json(&service, &id).await["player_slots"][0]["lease_expires_unix_ms"]
                .as_u64()
                .expect("renewal sets a presence lease");
        assert!(presence >= before_renewal + PLAYER_PRESENCE_LEASE_MS);
        assert!(presence <= unix_time_ms() + PLAYER_PRESENCE_LEASE_MS);
        let (status, _) = request_json(
            service.clone(),
            Method::POST,
            &path,
            Some(json!({"seat_id":"seat-one", "peer_id":uuid::Uuid::new_v4().to_string()})),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT);
        // A stale peer must not extend presence.
        assert_eq!(
            session_json(&service, &id).await["player_slots"][0]["lease_expires_unix_ms"],
            presence
        );
    }

    #[test]
    fn session_webrtc_publisher_template_supports_deterministic_port_placeholders() {
        let session = Session {
            id: "session-one".to_owned(),
            game_id: "tmnt".to_owned(),
            seat_id: "seat-one".to_owned(),
            destination_address: "192.0.2.10".to_owned(),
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
            connection_grant: ConnectionGrant {
                token: "private-token".to_owned(),
                expires_unix_ms: 999,
                runtime_host_id: "reference-linux".to_owned(),
                runtime_host_address: "192.0.2.68".to_owned(),
                media_transport: MediaTransport::UdpMpegTs,
                media_udp_port: 41_003,
                input_udp_port: 42_003,
                webrtc_signaling: None,
            },
            player_slots: Vec::new(),
            active_spectator_count: 0,
            created_unix_ms: 1,
            updated_unix_ms: 1,
            failure_reason: None,
        };

        let url = session_webrtc_publisher_url(
            "http://127.0.0.1:{webrtc_signal_port}/sessions/{session_id}/offer?input={input_udp_port}&media={media_udp_port}&host={runtime_host_id}",
            &session,
            PortPoolConfig::default(),
        );

        assert_eq!(
            url,
            "http://127.0.0.1:43003/sessions/session-one/offer?input=42003&media=41003&host=reference-linux"
        );
    }

    #[tokio::test]
    async fn runtime_host_registration_is_idempotent_and_listed() {
        let service = app().await.unwrap();
        let (created_status, created) = request_json(
            service.clone(),
            Method::PUT,
            "/api/v1/runtime-hosts/reference-linux",
            Some(registration()),
        )
        .await;
        assert_eq!(created_status, 201);
        assert_eq!(created["id"], "reference-linux");
        assert_eq!(created["status"], "online");

        let (updated_status, updated) = request_json(
            service.clone(),
            Method::PUT,
            "/api/v1/runtime-hosts/reference-linux",
            Some(registration()),
        )
        .await;
        assert_eq!(updated_status, 200);
        assert_eq!(updated["id"], created["id"]);

        let (list_status, list) =
            request_json(service, Method::GET, "/api/v1/runtime-hosts", None).await;
        assert_eq!(list_status, 200);
        assert_eq!(list["hosts"].as_array().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn heartbeat_updates_registered_host_and_accepts_exact_retry() {
        let service = app().await.unwrap();
        request_json(
            service.clone(),
            Method::PUT,
            "/api/v1/runtime-hosts/reference-linux",
            Some(registration()),
        )
        .await;
        let heartbeat = json!({ "sequence": 1, "active_session_count": 2 });

        let (status, host) = request_json(
            service.clone(),
            Method::POST,
            "/api/v1/runtime-hosts/reference-linux/heartbeat",
            Some(heartbeat.clone()),
        )
        .await;
        assert_eq!(status, 200);
        assert_eq!(host["heartbeat_sequence"], 1);
        assert_eq!(host["active_session_count"], 2);

        let (retry_status, _) = request_json(
            service,
            Method::POST,
            "/api/v1/runtime-hosts/reference-linux/heartbeat",
            Some(heartbeat),
        )
        .await;
        assert_eq!(retry_status, 200);
    }

    #[tokio::test]
    async fn stale_or_conflicting_heartbeats_are_rejected() {
        let service = app().await.unwrap();
        request_json(
            service.clone(),
            Method::PUT,
            "/api/v1/runtime-hosts/reference-linux",
            Some(registration()),
        )
        .await;
        request_json(
            service.clone(),
            Method::POST,
            "/api/v1/runtime-hosts/reference-linux/heartbeat",
            Some(json!({ "sequence": 2, "active_session_count": 1 })),
        )
        .await;

        let (stale_status, stale) = request_json(
            service.clone(),
            Method::POST,
            "/api/v1/runtime-hosts/reference-linux/heartbeat",
            Some(json!({ "sequence": 1, "active_session_count": 1 })),
        )
        .await;
        assert_eq!(stale_status, 409);
        assert_eq!(stale["code"], "stale_heartbeat");

        let (conflict_status, conflict) = request_json(
            service,
            Method::POST,
            "/api/v1/runtime-hosts/reference-linux/heartbeat",
            Some(json!({ "sequence": 2, "active_session_count": 3 })),
        )
        .await;
        assert_eq!(conflict_status, 409);
        assert_eq!(conflict["code"], "heartbeat_sequence_conflict");
    }

    #[tokio::test]
    async fn heartbeat_requires_a_registered_host() {
        let (status, body) = request_json(
            app().await.unwrap(),
            Method::POST,
            "/api/v1/runtime-hosts/missing/heartbeat",
            Some(json!({ "sequence": 1, "active_session_count": 0 })),
        )
        .await;
        assert_eq!(status, 404);
        assert_eq!(body["code"], "runtime_host_not_found");
    }

    #[tokio::test]
    async fn registration_validates_host_identity_and_capabilities() {
        let (invalid_id_status, invalid_id) = request_json(
            app().await.unwrap(),
            Method::PUT,
            "/api/v1/runtime-hosts/not%20safe",
            Some(registration()),
        )
        .await;
        assert_eq!(invalid_id_status, 400);
        assert_eq!(invalid_id["code"], "invalid_runtime_host_id");

        let mut invalid_registration = registration();
        invalid_registration["capabilities"]["logical_cpu_count"] = json!(0);
        let (invalid_capabilities_status, invalid_capabilities) = request_json(
            app().await.unwrap(),
            Method::PUT,
            "/api/v1/runtime-hosts/reference-linux",
            Some(invalid_registration),
        )
        .await;
        assert_eq!(invalid_capabilities_status, 400);
        assert_eq!(invalid_capabilities["code"], "invalid_logical_cpu_count");
    }

    #[tokio::test]
    async fn registrations_survive_database_reopen() {
        let directory = tempfile::tempdir().unwrap();
        let database = directory.path().join("control-plane.sqlite3");
        let service = app_with_database(&database, Duration::from_secs(15))
            .await
            .unwrap();
        request_json(
            service,
            Method::PUT,
            "/api/v1/runtime-hosts/reference-linux",
            Some(registration()),
        )
        .await;

        let reopened = app_with_database(&database, Duration::from_secs(15))
            .await
            .unwrap();
        let (status, host) = request_json(
            reopened,
            Method::GET,
            "/api/v1/runtime-hosts/reference-linux",
            None,
        )
        .await;
        assert_eq!(status, 200);
        assert_eq!(host["id"], "reference-linux");
    }

    #[tokio::test]
    async fn expired_host_is_offline_until_the_next_heartbeat() {
        let directory = tempfile::tempdir().unwrap();
        let service = app_with_database(
            directory.path().join("control-plane.sqlite3"),
            Duration::from_millis(10),
        )
        .await
        .unwrap();
        request_json(
            service.clone(),
            Method::PUT,
            "/api/v1/runtime-hosts/reference-linux",
            Some(registration()),
        )
        .await;
        tokio::time::sleep(Duration::from_millis(20)).await;

        let (_, offline) = request_json(
            service.clone(),
            Method::GET,
            "/api/v1/runtime-hosts/reference-linux",
            None,
        )
        .await;
        assert_eq!(offline["status"], "offline");

        let (_, online) = request_json(
            service,
            Method::POST,
            "/api/v1/runtime-hosts/reference-linux/heartbeat",
            Some(json!({ "sequence": 1, "active_session_count": 0 })),
        )
        .await;
        assert_eq!(online["status"], "online");
    }

    #[tokio::test]
    async fn host_catalog_is_persisted_and_exposes_liveness() {
        let directory = tempfile::tempdir().unwrap();
        let database = directory.path().join("control-plane.sqlite3");
        let service = app_with_database(&database, Duration::from_millis(200))
            .await
            .unwrap();
        request_json(
            service.clone(),
            Method::PUT,
            "/api/v1/runtime-hosts/reference-linux",
            Some(registration()),
        )
        .await;
        let (publish_status, _) = request_json(
            service.clone(),
            Method::PUT,
            "/api/v1/runtime-hosts/reference-linux/catalog",
            Some(catalog()),
        )
        .await;
        assert_eq!(publish_status, 200);

        let reopened = app_with_database(&database, Duration::from_millis(200))
            .await
            .unwrap();
        let (game_status, game) =
            request_json(reopened.clone(), Method::GET, "/api/v1/games/tmnt", None).await;
        assert_eq!(game_status, 200);
        assert_eq!(game["availability"][0]["runtime_host_status"], "online");
        assert_eq!(game["availability"][0]["profile"]["width"], 320);

        tokio::time::sleep(Duration::from_millis(250)).await;
        let (_, expired_game) =
            request_json(reopened, Method::GET, "/api/v1/games/tmnt", None).await;
        assert_eq!(
            expired_game["availability"][0]["runtime_host_status"],
            "offline"
        );
    }

    #[tokio::test]
    async fn game_metadata_can_override_player_count_and_stream_dimensions() {
        let service = app().await.unwrap();
        register_host_and_catalog(&service).await;

        let metadata_path = "/api/v1/games/tmnt/metadata";
        let (metadata_status, metadata) =
            request_json(service.clone(), Method::GET, metadata_path, None).await;
        assert_eq!(metadata_status, 200);
        assert!(metadata["player_count"].is_null());

        let (update_status, updated_game) = request_json(
            service.clone(),
            Method::PUT,
            metadata_path,
            Some(json!({
                "metadata": {
                    "sort_title": "Teenage Mutant Ninja Turtles",
                    "description": "Four-player arcade brawler.",
                    "genre": "Beat 'em up",
                    "release_year": 1989,
                    "manufacturer": "Konami",
                    "player_count": 3,
                    "stream_width": 256,
                    "stream_height": 180,
                    "artwork_path": "media/tmnt/artwork.png",
                    "marquee_path": "media/tmnt/marquee.png",
                    "screenshot_path": "media/tmnt/screen.png",
                    "logo_path": "media/tmnt/logo.png",
                    "control_notes": "Jump and attack."
                }
            })),
        )
        .await;
        assert_eq!(update_status, 200);
        assert_eq!(updated_game["metadata"]["player_count"], 3);
        assert_eq!(updated_game["availability"][0]["profile"]["max_players"], 3);
        assert_eq!(updated_game["availability"][0]["profile"]["width"], 256);
        assert_eq!(updated_game["availability"][0]["profile"]["height"], 180);

        let (_, created) = request_json(
            service,
            Method::POST,
            "/api/v1/sessions",
            Some(session_request("seat-one")),
        )
        .await;
        assert_eq!(created["player_slots"].as_array().unwrap().len(), 3);
        assert_eq!(created["runtime_profile"]["max_players"], 3);
        assert_eq!(created["runtime_profile"]["width"], 256);
        assert_eq!(created["runtime_profile"]["height"], 180);
    }

    #[tokio::test]
    async fn active_session_summaries_include_artwork_preview_fallbacks() {
        let service = app().await.unwrap();
        register_host_and_catalog(&service).await;
        let (_, _) = request_json(
            service.clone(),
            Method::PUT,
            "/api/v1/games/tmnt/metadata",
            Some(json!({
                "metadata": {
                    "screenshot_path": "media/tmnt/screenshot.svg"
                }
            })),
        )
        .await;
        let (_, _) = request_json(
            service.clone(),
            Method::POST,
            "/api/v1/sessions",
            Some(session_request("seat-one")),
        )
        .await;

        let (status, summaries) =
            request_json(service, Method::GET, "/api/v1/active-sessions", None).await;

        assert_eq!(status, 200);
        assert_eq!(
            summaries["sessions"][0]["preview_asset_path"],
            "media/tmnt/screenshot.svg"
        );
        assert_eq!(
            summaries["sessions"][0]["preview_status"],
            "artwork_available"
        );
    }

    #[tokio::test]
    async fn active_session_summaries_publish_runtime_still_previews() {
        let service = app().await.unwrap();
        register_host_and_catalog(&service).await;
        let (_, created) = request_json(
            service.clone(),
            Method::POST,
            "/api/v1/sessions",
            Some(session_request("seat-one")),
        )
        .await;
        let session_id = created["id"].as_str().unwrap();
        let state_path =
            format!("/api/v1/runtime-hosts/reference-linux/sessions/{session_id}/state");
        for state in ["starting", "ready"] {
            request_json(
                service.clone(),
                Method::PUT,
                &state_path,
                Some(json!({ "state": state, "failure_reason": null })),
            )
            .await;
        }
        let (active_status, _) = request_json(
            service.clone(),
            Method::PUT,
            &state_path,
            Some(json!({
                "state": "active",
                "failure_reason": null,
                "preview_asset_path": format!("previews/{session_id}.bmp")
            })),
        )
        .await;
        assert_eq!(active_status, 200);

        let (status, summaries) =
            request_json(service, Method::GET, "/api/v1/active-sessions", None).await;

        assert_eq!(status, 200);
        assert_eq!(
            summaries["sessions"][0]["preview_status"],
            "still_available"
        );
        assert_eq!(
            summaries["sessions"][0]["preview_asset_path"],
            format!("previews/{session_id}.bmp")
        );
        assert!(summaries["sessions"][0]["preview_updated_unix_ms"].is_number());
    }

    #[tokio::test]
    async fn active_session_summaries_mark_old_still_previews_stale() {
        let directory = tempfile::tempdir().unwrap();
        let service = app_with_database_tokens_ports_assets_and_preview(
            directory.path().join("control-plane.sqlite3"),
            Duration::from_secs(15),
            "test-seat-token".to_owned(),
            "test-runtime-host-token".to_owned(),
            PortPoolConfig::default(),
            None,
            Duration::from_millis(1),
        )
        .await
        .unwrap();
        register_host_and_catalog(&service).await;
        let (_, created) = request_json(
            service.clone(),
            Method::POST,
            "/api/v1/sessions",
            Some(session_request("seat-one")),
        )
        .await;
        let session_id = created["id"].as_str().unwrap();
        let state_path =
            format!("/api/v1/runtime-hosts/reference-linux/sessions/{session_id}/state");
        for state in ["starting", "ready", "active"] {
            request_json(
                service.clone(),
                Method::PUT,
                &state_path,
                Some(json!({
                    "state": state,
                    "failure_reason": null,
                    "preview_asset_path": format!("previews/{session_id}.bmp")
                })),
            )
            .await;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;

        let (status, summaries) =
            request_json(service, Method::GET, "/api/v1/active-sessions", None).await;

        assert_eq!(status, 200);
        assert_eq!(
            summaries["sessions"][0]["preview_status"],
            "stale_available"
        );
    }

    #[tokio::test]
    async fn runtime_state_update_rejects_unsafe_preview_paths() {
        let service = app().await.unwrap();
        register_host_and_catalog(&service).await;
        let (_, created) = request_json(
            service.clone(),
            Method::POST,
            "/api/v1/sessions",
            Some(session_request("seat-one")),
        )
        .await;
        let session_id = created["id"].as_str().unwrap();
        let state_path =
            format!("/api/v1/runtime-hosts/reference-linux/sessions/{session_id}/state");

        let (status, error) = request_json(
            service,
            Method::PUT,
            &state_path,
            Some(json!({
                "state": "starting",
                "failure_reason": null,
                "preview_asset_path": "../outside.bmp"
            })),
        )
        .await;

        assert_eq!(status, 400);
        assert_eq!(error["code"], "invalid_asset_path");
    }

    #[tokio::test]
    async fn game_metadata_can_label_player_slots_for_new_sessions() {
        let service = app().await.unwrap();
        register_host_and_catalog(&service).await;
        let (update_status, _) = request_json(
            service.clone(),
            Method::PUT,
            "/api/v1/games/tmnt/metadata",
            Some(json!({
                "metadata": {
                    "player_count": 4,
                    "player_slots": [
                        {
                            "player_number": 2,
                            "label": "Donatello",
                            "position": "P2",
                            "character": "Donatello",
                            "artwork_path": "media/tmnt/p2.svg"
                        }
                    ]
                }
            })),
        )
        .await;
        assert_eq!(update_status, 200);

        let (_, created) = request_json(
            service,
            Method::POST,
            "/api/v1/sessions",
            Some(session_request("seat-one")),
        )
        .await;

        assert_eq!(
            created["player_slots"][1]["presentation"]["label"],
            "Donatello"
        );
        assert_eq!(created["player_slots"][1]["presentation"]["position"], "P2");
        assert_eq!(
            created["player_slots"][1]["presentation"]["character"],
            "Donatello"
        );
        assert_eq!(
            created["player_slots"][1]["presentation"]["artwork_path"],
            "media/tmnt/p2.svg"
        );
    }

    #[tokio::test]
    async fn game_metadata_carries_an_attract_priority_to_the_catalog() {
        let service = app().await.unwrap();
        register_host_and_catalog(&service).await;
        let metadata_path = "/api/v1/games/tmnt/metadata";
        let (status, updated) = request_json(
            service.clone(),
            Method::PUT,
            metadata_path,
            Some(json!({ "metadata": { "sort_title": "TMNT", "attract_priority": 2 } })),
        )
        .await;
        assert_eq!(status, 200);
        assert_eq!(updated["metadata"]["attract_priority"], 2);
        let (_, catalog) = request_json(service.clone(), Method::GET, "/api/v1/games", None).await;
        assert_eq!(catalog["games"][0]["metadata"]["attract_priority"], 2);

        for priority in [0, 1000] {
            let (status, error) = request_json(
                service.clone(),
                Method::PUT,
                metadata_path,
                Some(json!({ "metadata": { "attract_priority": priority } })),
            )
            .await;
            assert_eq!(status, 400, "{priority}");
            assert_eq!(error["code"], "invalid_attract_priority");
        }

        // Saving without a priority clears it, like every other metadata field.
        let (_, cleared) = request_json(
            service,
            Method::PUT,
            metadata_path,
            Some(json!({ "metadata": { "sort_title": "TMNT" } })),
        )
        .await;
        assert!(cleared["metadata"].get("attract_priority").is_none());
    }

    #[tokio::test]
    async fn game_metadata_rejects_invalid_player_slot_metadata() {
        let service = app().await.unwrap();
        register_host_and_catalog(&service).await;

        let (status, error) = request_json(
            service,
            Method::PUT,
            "/api/v1/games/tmnt/metadata",
            Some(json!({
                "metadata": {
                    "player_slots": [
                        { "player_number": 2, "label": "P2" },
                        { "player_number": 2, "label": "Duplicate" }
                    ]
                }
            })),
        )
        .await;

        assert_eq!(status, 400);
        assert_eq!(error["code"], "duplicate_player_slot");
    }

    #[tokio::test]
    async fn game_metadata_rejects_unsafe_asset_paths() {
        let service = app().await.unwrap();
        register_host_and_catalog(&service).await;

        let (status, error) = request_json(
            service,
            Method::PUT,
            "/api/v1/games/tmnt/metadata",
            Some(json!({
                "metadata": {
                    "player_count": 4,
                    "marquee_path": "../secret.png"
                }
            })),
        )
        .await;
        assert_eq!(status, 400);
        assert_eq!(error["code"], "invalid_asset_path");
    }

    #[tokio::test]
    async fn asset_endpoint_serves_files_from_configured_root() {
        let directory = tempfile::tempdir().unwrap();
        let database = directory.path().join("control-plane.sqlite3");
        let asset_root = directory.path().join("assets");
        std::fs::create_dir_all(asset_root.join("media/tmnt")).unwrap();
        std::fs::write(asset_root.join("media/tmnt/marquee.png"), b"fake-png").unwrap();
        let service = app_with_database_tokens_ports_and_assets(
            &database,
            Duration::from_secs(15),
            "test-seat-token".to_owned(),
            "test-runtime-host-token".to_owned(),
            PortPoolConfig::default(),
            Some(asset_root),
        )
        .await
        .unwrap();

        let (status, content_type, body) = request_bytes(
            service,
            Method::GET,
            "/api/v1/assets/media/tmnt/marquee.png",
        )
        .await;

        assert_eq!(status, 200);
        assert_eq!(content_type.as_deref(), Some("image/png"));
        assert_eq!(body, b"fake-png");
    }

    #[tokio::test]
    async fn asset_upload_uses_the_advertised_ten_mib_limit() {
        let directory = tempfile::tempdir().unwrap();
        let service = app_with_database_tokens_ports_and_assets(
            directory.path().join("control-plane.sqlite3"),
            Duration::from_secs(15),
            "test-seat-token".to_owned(),
            "test-runtime-host-token".to_owned(),
            PortPoolConfig::default(),
            Some(directory.path().join("assets")),
        )
        .await
        .unwrap();
        let (status, _) = request_raw(
            service.clone(),
            Method::PUT,
            "/api/v1/assets/large.jpg",
            Body::from(vec![0u8; 3 * 1024 * 1024]),
        )
        .await;
        assert_eq!(status, 204);
        let (status, _) = request_raw(
            service,
            Method::PUT,
            "/api/v1/assets/too-large.jpg",
            Body::from(vec![0u8; super::MAX_ASSET_UPLOAD_BYTES + 1]),
        )
        .await;
        assert_eq!(status, 413);
        assert!(!directory.path().join("assets/too-large.jpg").exists());
    }

    #[tokio::test]
    async fn asset_endpoint_accepts_authenticated_uploads() {
        let directory = tempfile::tempdir().unwrap();
        let database = directory.path().join("control-plane.sqlite3");
        let asset_root = directory.path().join("assets");
        let service = app_with_database_tokens_ports_and_assets(
            &database,
            Duration::from_secs(15),
            "test-seat-token".to_owned(),
            "test-runtime-host-token".to_owned(),
            PortPoolConfig::default(),
            Some(asset_root.clone()),
        )
        .await
        .unwrap();

        let (upload_status, upload_body) = request_raw(
            service.clone(),
            Method::PUT,
            "/api/v1/assets/media/tmnt/uploaded.txt",
            Body::from("uploaded asset"),
        )
        .await;
        assert_eq!(upload_status, 204);
        assert!(upload_body.is_empty());
        assert_eq!(
            std::fs::read_to_string(asset_root.join("media/tmnt/uploaded.txt")).unwrap(),
            "uploaded asset"
        );

        let (download_status, content_type, body) = request_bytes(
            service,
            Method::GET,
            "/api/v1/assets/media/tmnt/uploaded.txt",
        )
        .await;
        assert_eq!(download_status, 200);
        assert_eq!(content_type.as_deref(), Some("text/plain; charset=utf-8"));
        assert_eq!(body, b"uploaded asset");
    }

    #[tokio::test]
    async fn asset_endpoint_rejects_traversal_and_reports_missing_root() {
        let no_root = app().await.unwrap();
        let (missing_root_status, _, _) = request_bytes(
            no_root,
            Method::GET,
            "/api/v1/assets/media/tmnt/marquee.png",
        )
        .await;
        assert_eq!(missing_root_status, 404);

        let directory = tempfile::tempdir().unwrap();
        let service = app_with_database_tokens_ports_and_assets(
            directory.path().join("control-plane.sqlite3"),
            Duration::from_secs(15),
            "test-seat-token".to_owned(),
            "test-runtime-host-token".to_owned(),
            PortPoolConfig::default(),
            Some(PathBuf::from(directory.path())),
        )
        .await
        .unwrap();

        let (status, _, _) = request_bytes(
            service,
            Method::GET,
            "/api/v1/assets/media/%2e%2e/secret.png",
        )
        .await;

        assert_eq!(status, 400);
    }

    #[tokio::test]
    async fn asset_upload_rejects_empty_and_unsafe_paths() {
        let directory = tempfile::tempdir().unwrap();
        let service = app_with_database_tokens_ports_and_assets(
            directory.path().join("control-plane.sqlite3"),
            Duration::from_secs(15),
            "test-seat-token".to_owned(),
            "test-runtime-host-token".to_owned(),
            PortPoolConfig::default(),
            Some(directory.path().join("assets")),
        )
        .await
        .unwrap();

        let (empty_status, empty_body) = request_raw(
            service.clone(),
            Method::PUT,
            "/api/v1/assets/media/tmnt/empty.txt",
            Body::empty(),
        )
        .await;
        assert_eq!(empty_status, 400);
        assert_eq!(
            serde_json::from_slice::<Value>(&empty_body).unwrap()["code"],
            "empty_asset"
        );

        let (unsafe_status, unsafe_body) = request_raw(
            service,
            Method::PUT,
            "/api/v1/assets/media/%2e%2e/secret.txt",
            Body::from("nope"),
        )
        .await;
        assert_eq!(unsafe_status, 400);
        assert_eq!(
            serde_json::from_slice::<Value>(&unsafe_body).unwrap()["code"],
            "invalid_asset_path"
        );
    }

    #[tokio::test]
    async fn catalog_publish_requires_registered_host() {
        let (status, error) = request_json(
            app().await.unwrap(),
            Method::PUT,
            "/api/v1/runtime-hosts/missing/catalog",
            Some(catalog()),
        )
        .await;
        assert_eq!(status, 404);
        assert_eq!(error["code"], "runtime_host_not_found");
    }

    async fn register_host_and_catalog(service: &axum::Router) {
        let (host_status, _) = request_json(
            service.clone(),
            Method::PUT,
            "/api/v1/runtime-hosts/reference-linux",
            Some(registration()),
        )
        .await;
        assert!(matches!(host_status, 200 | 201));
        let (catalog_status, _) = request_json(
            service.clone(),
            Method::PUT,
            "/api/v1/runtime-hosts/reference-linux/catalog",
            Some(catalog()),
        )
        .await;
        assert_eq!(catalog_status, 200);
    }

    fn session_request(seat_id: &str) -> Value {
        json!({
            "game_id": "tmnt",
            "seat_id": seat_id,
            "destination_address": "192.0.2.25"
        })
    }

    async fn wan_json(service: axum::Router, path: &str, value: Value) -> (u16, Value) {
        let mut request = Request::builder()
            .method(Method::POST)
            .uri(path)
            .header("authorization", "Bearer test-seat-token")
            .header("content-type", "application/json")
            .body(Body::from(value.to_string()))
            .unwrap();
        request.extensions_mut().insert(super::WanMediaRequest {
            admission_hash: "a".repeat(64),
        });
        let response = service.oneshot(request).await.unwrap();
        let status = response.status().as_u16();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        (status, serde_json::from_slice(&bytes).unwrap())
    }

    #[tokio::test]
    async fn wan_session_capacity_is_transactional_and_lan_is_unchanged() {
        let service = app().await.unwrap();
        register_host_and_catalog(&service).await;
        let (a, b, c, d) = tokio::join!(
            wan_json(
                service.clone(),
                "/api/v1/sessions",
                session_request("public-a")
            ),
            wan_json(
                service.clone(),
                "/api/v1/sessions",
                session_request("public-b")
            ),
            wan_json(
                service.clone(),
                "/api/v1/sessions",
                session_request("public-c")
            ),
            wan_json(
                service.clone(),
                "/api/v1/sessions",
                session_request("public-d")
            )
        );
        let results = [a, b, c, d];
        assert_eq!(results.iter().filter(|r| r.0 == 201).count(), 3);
        assert_eq!(
            results
                .iter()
                .filter(|r| r.1["code"] == "tester_capacity")
                .count(),
            1
        );
        let (status, _) = request_json(
            service,
            Method::POST,
            "/api/v1/sessions",
            Some(session_request("local-seat")),
        )
        .await;
        assert_eq!(status, 201);
    }

    #[tokio::test]
    async fn wan_spectator_capacity_is_bounded_reconnects_reuse_grants() {
        let service = app().await.unwrap();
        register_host_and_catalog(&service).await;
        let (_, session) = wan_json(
            service.clone(),
            "/api/v1/sessions",
            session_request("creator"),
        )
        .await;
        let (_, other) = request_json(
            service.clone(),
            Method::POST,
            "/api/v1/sessions",
            Some(session_request("other")),
        )
        .await;
        let path = format!(
            "/api/v1/sessions/{}/spectators",
            session["id"].as_str().unwrap()
        );
        let other_path = format!(
            "/api/v1/sessions/{}/spectators",
            other["id"].as_str().unwrap()
        );
        let view = |seat: &str| json!({"seat_id":seat,"destination_address":"192.0.2.25"});
        let (status, first) = wan_json(service.clone(), &path, view("public-viewer")).await;
        assert_eq!(status, 201);
        let (status, retry) = wan_json(service.clone(), &path, view("public-viewer")).await;
        assert_eq!(status, 201);
        assert_eq!(first["id"], retry["id"]);
        let (status, _) = wan_json(service.clone(), &other_path, view("public-viewer")).await;
        assert_eq!(status, 503);
        for i in 0..6 {
            let (status, _) = wan_json(service.clone(), &path, view(&format!("viewer-{i}"))).await;
            assert_eq!(status, 201);
        }
        let (a, b) = tokio::join!(
            wan_json(service.clone(), &path, view("last-a")),
            wan_json(service.clone(), &path, view("last-b"))
        );
        assert_eq!(usize::from(a.0 == 201) + usize::from(b.0 == 201), 1);
        assert_eq!(usize::from(a.0 == 503) + usize::from(b.0 == 503), 1);
        let (status, _) =
            request_json(service, Method::POST, &path, Some(view("local-viewer"))).await;
        assert_eq!(status, 201);
    }

    #[tokio::test]
    async fn session_allocation_returns_persisted_grant_and_isolates_ports() {
        let directory = tempfile::tempdir().unwrap();
        let database = directory.path().join("control-plane.sqlite3");
        let service = app_with_database(&database, Duration::from_secs(15))
            .await
            .unwrap();
        register_host_and_catalog(&service).await;

        let (first_status, first) = request_json(
            service.clone(),
            Method::POST,
            "/api/v1/sessions",
            Some(session_request("seat-one")),
        )
        .await;
        assert_eq!(first_status, 201);
        assert_eq!(first["state"], "allocating");
        assert_eq!(first["runtime_host_id"], "reference-linux");
        assert_eq!(
            first["connection_grant"]["runtime_host_address"],
            "127.0.0.1"
        );
        assert_eq!(first["connection_grant"]["media_udp_port"], 41_000);
        assert_eq!(first["connection_grant"]["media_transport"], "udp_mpeg_ts");
        assert_eq!(first["connection_grant"]["input_udp_port"], 42_000);
        assert!(first["connection_grant"]["token"].as_str().unwrap().len() >= 32);
        assert_eq!(first["player_slots"].as_array().unwrap().len(), 4);
        assert_eq!(first["player_slots"][0]["player_number"], 1);
        assert_eq!(first["player_slots"][0]["state"], "occupied");
        assert_eq!(first["player_slots"][0]["seat_id"], "seat-one");
        assert!(first["player_slots"][0]["lease_expires_unix_ms"].is_null());
        assert_eq!(first["player_slots"][1]["player_number"], 2);
        assert_eq!(first["player_slots"][1]["state"], "open");
        assert!(first["player_slots"][1]["seat_id"].is_null());

        let (busy_status, busy) = request_json(
            service.clone(),
            Method::POST,
            "/api/v1/sessions",
            Some(session_request("seat-one")),
        )
        .await;
        assert_eq!(busy_status, 409);
        assert_eq!(busy["code"], "seat_session_conflict");

        let (second_status, second) = request_json(
            service,
            Method::POST,
            "/api/v1/sessions",
            Some(session_request("seat-two")),
        )
        .await;
        assert_eq!(second_status, 201);
        assert_eq!(second["connection_grant"]["media_udp_port"], 41_001);
        assert_eq!(second["connection_grant"]["input_udp_port"], 42_001);

        let reopened = app_with_database(&database, Duration::from_secs(15))
            .await
            .unwrap();
        let path = format!("/api/v1/sessions/{}", first["id"].as_str().unwrap());
        let (get_status, persisted) =
            request_json(reopened.clone(), Method::GET, &path, None).await;
        assert_eq!(get_status, 200);
        assert_eq!(persisted["connection_grant"], first["connection_grant"]);
        assert_eq!(persisted["player_slots"], first["player_slots"]);

        let (list_status, list) =
            request_json(reopened, Method::GET, "/api/v1/sessions", None).await;
        assert_eq!(list_status, 200);
        assert_eq!(list["sessions"].as_array().unwrap().len(), 2);
        assert_eq!(list["sessions"][0]["player_slots"], first["player_slots"]);
    }

    #[tokio::test]
    async fn session_allocation_rejects_invalid_unknown_and_unavailable_requests() {
        let service = app().await.unwrap();
        let (invalid_status, invalid) = request_json(
            service.clone(),
            Method::POST,
            "/api/v1/sessions",
            Some(json!({
                "game_id": "tmnt",
                "seat_id": "seat-one",
                "destination_address": "not an ip"
            })),
        )
        .await;
        assert_eq!(invalid_status, 400);
        assert_eq!(invalid["code"], "invalid_destination_address");

        let (webrtc_status, webrtc) = request_json(
            service.clone(),
            Method::POST,
            "/api/v1/sessions",
            Some(json!({
                "game_id": "tmnt",
                "seat_id": "seat-one",
                "destination_address": "192.0.2.25",
                "media_transport": "web_rtc"
            })),
        )
        .await;
        assert_eq!(webrtc_status, 400);
        assert_eq!(webrtc["code"], "unsupported_media_transport");

        let (unknown_status, unknown) = request_json(
            service.clone(),
            Method::POST,
            "/api/v1/sessions",
            Some(session_request("seat-one")),
        )
        .await;
        assert_eq!(unknown_status, 404);
        assert_eq!(unknown["code"], "catalog_game_not_found");

        register_host_and_catalog(&service).await;
        request_json(
            service.clone(),
            Method::POST,
            "/api/v1/runtime-hosts/reference-linux/heartbeat",
            Some(json!({ "sequence": 1, "active_session_count": 0 })),
        )
        .await;
        let (_, created) = request_json(
            service.clone(),
            Method::POST,
            "/api/v1/sessions",
            Some(session_request("seat-one")),
        )
        .await;
        assert_eq!(created["state"], "allocating");

        let (missing_status, missing) =
            request_json(service, Method::GET, "/api/v1/sessions/missing", None).await;
        assert_eq!(missing_status, 404);
        assert_eq!(missing["code"], "session_not_found");

        let expiry_directory = tempfile::tempdir().unwrap();
        let expiring = app_with_database(
            expiry_directory.path().join("control-plane.sqlite3"),
            Duration::from_millis(100),
        )
        .await
        .unwrap();
        register_host_and_catalog(&expiring).await;
        tokio::time::sleep(Duration::from_millis(150)).await;
        let (unavailable_status, unavailable) = request_json(
            expiring,
            Method::POST,
            "/api/v1/sessions",
            Some(session_request("seat-two")),
        )
        .await;
        assert_eq!(unavailable_status, 503);
        assert_eq!(unavailable["code"], "catalog_game_unavailable");
    }

    #[tokio::test]
    async fn spectator_grants_allocate_distinct_media_ports_without_claiming_slots() {
        let service = app().await.unwrap();
        register_host_and_catalog(&service).await;
        let (_, created) = request_json(
            service.clone(),
            Method::POST,
            "/api/v1/sessions",
            Some(session_request("seat-one")),
        )
        .await;
        let session_id = created["id"].as_str().unwrap();
        let state_path =
            format!("/api/v1/runtime-hosts/reference-linux/sessions/{session_id}/state");
        for state in ["starting", "ready", "active"] {
            request_json(
                service.clone(),
                Method::PUT,
                &state_path,
                Some(json!({ "state": state, "failure_reason": null })),
            )
            .await;
        }

        let (summary_status, summaries) = request_json(
            service.clone(),
            Method::GET,
            "/api/v1/active-sessions",
            None,
        )
        .await;
        assert_eq!(summary_status, 200);
        assert_eq!(summaries["sessions"][0]["id"], session_id);
        assert_eq!(
            summaries["sessions"][0]["preview_status"],
            "spectator_available"
        );
        assert!(summaries["sessions"][0]["connection_grant"].is_null());

        let spectator_path = format!("/api/v1/sessions/{session_id}/spectators");
        let (first_status, first) = request_json(
            service.clone(),
            Method::POST,
            &spectator_path,
            Some(json!({
                "seat_id": "seat-two",
                "destination_address": "192.0.2.26"
            })),
        )
        .await;
        assert_eq!(first_status, 201);
        assert_eq!(first["session_id"], session_id);
        assert_eq!(first["seat_id"], "seat-two");
        assert_eq!(first["runtime_host_id"], "reference-linux");
        assert_eq!(first["runtime_host_address"], "127.0.0.1");
        assert_eq!(first["media_transport"], "udp_mpeg_ts");
        assert_eq!(first["media_udp_port"], 41_001);

        let (webrtc_status, webrtc) = request_json(
            service.clone(),
            Method::POST,
            &spectator_path,
            Some(json!({
                "seat_id": "seat-webrtc",
                "destination_address": "192.0.2.28",
                "media_transport": "web_rtc"
            })),
        )
        .await;
        assert_eq!(webrtc_status, 400);
        assert_eq!(webrtc["code"], "unsupported_media_transport");

        let (second_status, second) = request_json(
            service.clone(),
            Method::POST,
            &spectator_path,
            Some(json!({
                "seat_id": "seat-three",
                "destination_address": "192.0.2.27"
            })),
        )
        .await;
        assert_eq!(second_status, 201);
        assert_eq!(second["media_udp_port"], 41_002);

        let (next_session_status, next_session) = request_json(
            service.clone(),
            Method::POST,
            "/api/v1/sessions",
            Some(session_request("seat-four")),
        )
        .await;
        assert_eq!(next_session_status, 201);
        assert_eq!(next_session["connection_grant"]["media_udp_port"], 41_003);
        assert_eq!(next_session["connection_grant"]["input_udp_port"], 42_001);

        let (assignments_status, assignments) = request_json(
            service.clone(),
            Method::GET,
            "/api/v1/runtime-hosts/reference-linux/sessions",
            None,
        )
        .await;
        assert_eq!(assignments_status, 200);
        assert_eq!(
            assignments["sessions"][0]["spectator_media_ports"],
            json!([41_001, 41_002])
        );

        let session_path = format!("/api/v1/sessions/{session_id}");
        let (_, session) = request_json(service.clone(), Method::GET, &session_path, None).await;
        assert_eq!(session["player_slots"][0]["state"], "occupied");
        assert_eq!(session["player_slots"][1]["state"], "open");
        assert_eq!(session["active_spectator_count"], 2);

        let release_path = format!(
            "/api/v1/sessions/{session_id}/spectators/{}",
            first["id"].as_str().unwrap()
        );
        let (wrong_seat_status, wrong_seat) = request_json(
            service.clone(),
            Method::DELETE,
            &release_path,
            Some(json!({ "seat_id": "seat-three" })),
        )
        .await;
        assert_eq!(wrong_seat_status, 404);
        assert_eq!(wrong_seat["code"], "spectator_grant_not_found");

        let (release_status, released) = request_json(
            service.clone(),
            Method::DELETE,
            &release_path,
            Some(json!({ "seat_id": "seat-two" })),
        )
        .await;
        assert_eq!(release_status, 200);
        assert_eq!(released["active_spectator_count"], 1);

        let (_, assignments_after_release) = request_json(
            service,
            Method::GET,
            "/api/v1/runtime-hosts/reference-linux/sessions",
            None,
        )
        .await;
        assert_eq!(
            assignments_after_release["sessions"][0]["spectator_media_ports"],
            json!([41_002])
        );
    }

    #[tokio::test]
    async fn session_port_pools_are_configurable_and_bounded() {
        let directory = tempfile::tempdir().unwrap();
        let service = app_with_database_tokens_and_ports(
            directory.path().join("control-plane.sqlite3"),
            Duration::from_secs(15),
            "test-seat-token".to_owned(),
            "test-runtime-host-token".to_owned(),
            PortPoolConfig {
                media_port_start: 45_000,
                media_port_count: 2,
                input_port_start: 46_000,
                input_port_count: 2,
            },
        )
        .await
        .unwrap();
        register_host_and_catalog(&service).await;

        let (first_status, first) = request_json(
            service.clone(),
            Method::POST,
            "/api/v1/sessions",
            Some(session_request("seat-one")),
        )
        .await;
        assert_eq!(first_status, 201);
        assert_eq!(first["connection_grant"]["media_udp_port"], 45_000);
        assert_eq!(first["connection_grant"]["input_udp_port"], 46_000);

        let (second_status, second) = request_json(
            service.clone(),
            Method::POST,
            "/api/v1/sessions",
            Some(session_request("seat-two")),
        )
        .await;
        assert_eq!(second_status, 201);
        assert_eq!(second["connection_grant"]["media_udp_port"], 45_001);
        assert_eq!(second["connection_grant"]["input_udp_port"], 46_001);

        let (exhausted_status, exhausted) = request_json(
            service,
            Method::POST,
            "/api/v1/sessions",
            Some(session_request("seat-three")),
        )
        .await;
        assert_eq!(exhausted_status, 503);
        assert_eq!(exhausted["code"], "session_ports_exhausted");
    }

    #[tokio::test]
    async fn runtime_host_drives_versioned_session_lifecycle_and_stop_is_idempotent() {
        let service = app().await.unwrap();
        register_host_and_catalog(&service).await;
        let (_, created) = request_json(
            service.clone(),
            Method::POST,
            "/api/v1/sessions",
            Some(session_request("seat-one")),
        )
        .await;
        let session_id = created["id"].as_str().unwrap();

        let (assignments_status, assignments) = request_json(
            service.clone(),
            Method::GET,
            "/api/v1/runtime-hosts/reference-linux/sessions",
            None,
        )
        .await;
        assert_eq!(assignments_status, 200);
        assert_eq!(assignments["sessions"][0]["session_id"], session_id);
        assert_eq!(assignments["sessions"][0]["rom_name"], "tmnt");
        assert_eq!(assignments["sessions"][0]["state"], "allocating");
        assert_eq!(
            assignments["sessions"][0]["input_token"],
            created["connection_grant"]["token"]
        );

        let state_path =
            format!("/api/v1/runtime-hosts/reference-linux/sessions/{session_id}/state");
        for expected in ["starting", "ready", "active"] {
            let (status, session) = request_json(
                service.clone(),
                Method::PUT,
                &state_path,
                Some(json!({ "state": expected, "failure_reason": null })),
            )
            .await;
            assert_eq!(status, 200);
            assert_eq!(session["state"], expected);
        }
        let (retry_status, retried) = request_json(
            service.clone(),
            Method::PUT,
            &state_path,
            Some(json!({ "state": "active", "failure_reason": null })),
        )
        .await;
        assert_eq!(retry_status, 200);
        assert_eq!(retried["state"], "active");

        let (invalid_status, invalid) = request_json(
            service.clone(),
            Method::PUT,
            &state_path,
            Some(json!({ "state": "ready", "failure_reason": null })),
        )
        .await;
        assert_eq!(invalid_status, 409);
        assert_eq!(invalid["code"], "invalid_session_transition");

        let stop_path = format!("/api/v1/sessions/{session_id}/stop");
        let (stop_status, stopping) =
            request_json(service.clone(), Method::POST, &stop_path, None).await;
        assert_eq!(stop_status, 200);
        assert_eq!(stopping["state"], "stopping");
        let (_, stopping_retry) =
            request_json(service.clone(), Method::POST, &stop_path, None).await;
        assert_eq!(stopping_retry["state"], "stopping");

        let (_, stopped) = request_json(
            service.clone(),
            Method::PUT,
            &state_path,
            Some(json!({ "state": "stopped", "failure_reason": null })),
        )
        .await;
        assert_eq!(stopped["state"], "stopped");
        let (_, assignments_after_stop) = request_json(
            service,
            Method::GET,
            "/api/v1/runtime-hosts/reference-linux/sessions",
            None,
        )
        .await;
        assert!(
            assignments_after_stop["sessions"]
                .as_array()
                .unwrap()
                .is_empty()
        );
    }

    #[tokio::test]
    async fn session_notes_are_persisted_by_session() {
        let service = app().await.unwrap();
        register_host_and_catalog(&service).await;
        let (_, created) = request_json(
            service.clone(),
            Method::POST,
            "/api/v1/sessions",
            Some(session_request("seat-one")),
        )
        .await;
        let session_id = created["id"].as_str().unwrap();
        let notes_path = format!("/api/v1/sessions/{session_id}/notes");

        let (initial_status, initial_notes) =
            request_json(service.clone(), Method::GET, &notes_path, None).await;
        assert_eq!(initial_status, 200);
        assert_eq!(initial_notes["notes"], "");

        let (update_status, updated_notes) = request_json(
            service.clone(),
            Method::PUT,
            &notes_path,
            Some(json!({ "notes": "Winner: Leo\nGood audio sync." })),
        )
        .await;
        assert_eq!(update_status, 200);
        assert_eq!(updated_notes["notes"], "Winner: Leo\nGood audio sync.");

        let (_, loaded_notes) = request_json(service, Method::GET, &notes_path, None).await;
        assert_eq!(loaded_notes["notes"], "Winner: Leo\nGood audio sync.");
    }

    #[tokio::test]
    async fn session_notes_reject_unknown_sessions_and_invalid_payloads() {
        let service = app().await.unwrap();
        let (missing_status, missing) = request_json(
            service.clone(),
            Method::PUT,
            "/api/v1/sessions/missing/notes",
            Some(json!({ "notes": "no session" })),
        )
        .await;
        assert_eq!(missing_status, 404);
        assert_eq!(missing["code"], "session_not_found");

        register_host_and_catalog(&service).await;
        let (_, created) = request_json(
            service.clone(),
            Method::POST,
            "/api/v1/sessions",
            Some(session_request("seat-one")),
        )
        .await;
        let notes_path = format!("/api/v1/sessions/{}/notes", created["id"].as_str().unwrap());
        let (invalid_status, invalid) = request_json(
            service,
            Method::PUT,
            &notes_path,
            Some(json!({ "notes": 42 })),
        )
        .await;
        assert_eq!(invalid_status, 400);
        assert_eq!(invalid["code"], "invalid_session_notes");
    }

    #[tokio::test]
    async fn attract_settings_default_to_server_settings_and_survive_reopen() {
        let directory = tempfile::tempdir().unwrap();
        let database = directory.path().join("control-plane.sqlite3");
        let service = app_with_database(&database, Duration::from_secs(15))
            .await
            .unwrap();
        let (status, initial) =
            request_json(service.clone(), Method::GET, "/api/v1/attract", None).await;
        assert_eq!(status, 200);
        assert_eq!(
            initial,
            json!({
                "idle_seconds": null,
                "slide_seconds": null,
                "transition": null,
                "transition_ms": null,
                "easing": null,
                "order": null,
                "game_ids": null,
                "seat_priorities": null,
                "time_priorities": null,
                "updated_unix_ms": 0,
            })
        );

        register_host_and_catalog(&service).await;
        let chosen = json!({
            "idle_seconds": 0,
            "slide_seconds": 20,
            "transition": "fade",
            "transition_ms": 1200,
            "easing": "ease-in-out",
            "order": "shuffle",
            "game_ids": ["tmnt"],
            "seat_priorities": { "lobby": { "tmnt": 1 }, "bar-2": { "tmnt": 40 } },
            "time_priorities": [
                { "start": "17:00", "end": "23:30", "days": ["fri", "sat"], "priorities": { "tmnt": 1 } },
                { "start": "22:00", "end": "02:00", "from": "2026-12-20", "until": "2027-01-02", "priorities": { "tmnt": 7 } },
                { "start": "00:00", "end": "23:59", "from": "12-20", "until": "01-02", "yearly": true, "priorities": { "tmnt": 2 } },
            ],
        });
        let (status, saved) =
            request_json(service, Method::PUT, "/api/v1/attract", Some(chosen)).await;
        assert_eq!(status, 200);
        assert_eq!(saved["idle_seconds"], 0);
        assert_eq!(saved["slide_seconds"], 20);
        assert_eq!(saved["transition"], "fade");
        assert_eq!(saved["transition_ms"], 1200);
        assert_eq!(saved["easing"], "ease-in-out");
        assert_eq!(saved["order"], "shuffle");
        assert_eq!(
            saved["seat_priorities"],
            json!({ "bar-2": { "tmnt": 40 }, "lobby": { "tmnt": 1 } })
        );
        assert_eq!(saved["time_priorities"][0]["days"], json!(["fri", "sat"]));
        // A window saved without days lists none: every day.
        assert_eq!(saved["time_priorities"][1]["days"], json!([]));
        assert_eq!(saved["time_priorities"][1]["start"], "22:00");
        assert_eq!(saved["time_priorities"][1]["from"], "2026-12-20");
        assert_eq!(saved["time_priorities"][1]["until"], "2027-01-02");
        assert_eq!(saved["time_priorities"][1]["yearly"], false);
        assert_eq!(saved["time_priorities"][2]["yearly"], true);
        assert_eq!(saved["time_priorities"][2]["from"], "12-20");
        assert_eq!(saved["time_priorities"][2]["until"], "01-02");
        // A window saved without dates runs all year.
        assert_eq!(saved["time_priorities"][0]["from"], Value::Null);
        assert_eq!(saved["time_priorities"][0]["until"], Value::Null);
        assert_eq!(saved["game_ids"], json!(["tmnt"]));
        assert!(saved["updated_unix_ms"].as_u64().unwrap() > 0);

        let reopened = app_with_database(&database, Duration::from_secs(15))
            .await
            .unwrap();
        let (_, loaded) =
            request_json(reopened.clone(), Method::GET, "/api/v1/attract", None).await;
        assert_eq!(loaded, saved);

        // Clearing every field returns to the server settings.
        let (status, cleared) =
            request_json(reopened, Method::PUT, "/api/v1/attract", Some(json!({}))).await;
        assert_eq!(status, 200);
        assert_eq!(cleared["idle_seconds"], Value::Null);
        assert_eq!(cleared["slide_seconds"], Value::Null);
        assert_eq!(cleared["transition"], Value::Null);
        assert_eq!(cleared["transition_ms"], Value::Null);
        assert_eq!(cleared["easing"], Value::Null);
        assert_eq!(cleared["order"], Value::Null);
        assert_eq!(cleared["seat_priorities"], Value::Null);
        assert_eq!(cleared["time_priorities"], Value::Null);
        assert_eq!(cleared["game_ids"], Value::Null);
    }

    #[tokio::test]
    async fn attract_settings_reject_invalid_values_without_saving() {
        let window = |start: &str, end: &str, days: Value| json!({ "start": start, "end": end, "days": days, "priorities": { "tmnt": 1 } });
        let dated = |from: Value, until: Value| json!({ "start": "09:00", "end": "17:00", "from": from, "until": until, "priorities": { "tmnt": 1 } });
        let yearly = |from: Value, until: Value| json!({ "start": "09:00", "end": "17:00", "from": from, "until": until, "yearly": true, "priorities": { "tmnt": 1 } });
        let service = app().await.unwrap();
        register_host_and_catalog(&service).await;
        for (body, code) in [
            (json!({ "idle_seconds": 4 }), "invalid_attract_idle_seconds"),
            (
                json!({ "idle_seconds": 3601 }),
                "invalid_attract_idle_seconds",
            ),
            (
                json!({ "slide_seconds": 0 }),
                "invalid_attract_slide_seconds",
            ),
            (
                json!({ "slide_seconds": 301 }),
                "invalid_attract_slide_seconds",
            ),
            (json!({ "game_ids": [] }), "invalid_attract_games"),
            (
                json!({ "game_ids": ["tmnt", "tmnt"] }),
                "invalid_attract_games",
            ),
            (json!({ "game_ids": [""] }), "invalid_attract_games"),
            (
                json!({ "game_ids": ["tmnt", "missing"] }),
                "unknown_attract_game",
            ),
            (json!({ "idle_seconds": -1 }), "invalid_attract_settings"),
            (json!({ "slide_seconds": "10" }), "invalid_attract_settings"),
            (json!({ "game_ids": "tmnt" }), "invalid_attract_settings"),
            (json!({ "rotation": 10 }), "invalid_attract_settings"),
            (json!({ "transition": "wipe" }), "invalid_attract_settings"),
            (json!({ "transition": "Fade" }), "invalid_attract_settings"),
            (json!({ "transition": 1 }), "invalid_attract_settings"),
            (
                json!({ "transition_ms": 99 }),
                "invalid_attract_transition_ms",
            ),
            (
                json!({ "transition_ms": 3001 }),
                "invalid_attract_transition_ms",
            ),
            (json!({ "transition_ms": 1.5 }), "invalid_attract_settings"),
            (json!({ "easing": "bounce" }), "invalid_attract_settings"),
            (json!({ "easing": "ease_in" }), "invalid_attract_settings"),
            (json!({ "order": "random" }), "invalid_attract_settings"),
            (json!({ "order": "Shuffle" }), "invalid_attract_settings"),
            (
                json!({ "seat_priorities": {} }),
                "invalid_attract_seat_priorities",
            ),
            (
                json!({ "seat_priorities": { "lobby": {} } }),
                "invalid_attract_seat_priorities",
            ),
            (
                json!({ "seat_priorities": { "Lobby": { "tmnt": 1 } } }),
                "invalid_attract_seat_priorities",
            ),
            (
                json!({ "seat_priorities": { "-lobby": { "tmnt": 1 } } }),
                "invalid_attract_seat_priorities",
            ),
            (
                json!({ "seat_priorities": { "lobby-": { "tmnt": 1 } } }),
                "invalid_attract_seat_priorities",
            ),
            (
                json!({ "seat_priorities": { "the_lobby": { "tmnt": 1 } } }),
                "invalid_attract_seat_priorities",
            ),
            (
                json!({ "seat_priorities": { "a".repeat(33): { "tmnt": 1 } } }),
                "invalid_attract_seat_priorities",
            ),
            (
                json!({ "seat_priorities": { "lobby": { "tmnt": 0 } } }),
                "invalid_attract_seat_priorities",
            ),
            (
                json!({ "seat_priorities": { "lobby": { "tmnt": 1000 } } }),
                "invalid_attract_seat_priorities",
            ),
            (
                json!({ "seat_priorities": { "lobby": { "missing": 1 } } }),
                "unknown_attract_game",
            ),
            (
                json!({ "seat_priorities": { "lobby": { "tmnt": "1" } } }),
                "invalid_attract_settings",
            ),
            (
                json!({ "seat_priorities": { "lobby": ["tmnt"] } }),
                "invalid_attract_settings",
            ),
            (
                json!({ "time_priorities": [] }),
                "invalid_attract_time_priorities",
            ),
            (
                json!({ "time_priorities": [window("9:00", "17:00", json!([]))] }),
                "invalid_attract_time_priorities",
            ),
            (
                json!({ "time_priorities": [window("24:00", "02:00", json!([]))] }),
                "invalid_attract_time_priorities",
            ),
            (
                json!({ "time_priorities": [window("09:60", "17:00", json!([]))] }),
                "invalid_attract_time_priorities",
            ),
            (
                json!({ "time_priorities": [window("09:00", "09:00", json!([]))] }),
                "invalid_attract_time_priorities",
            ),
            (
                json!({ "time_priorities": [window("09:00", "17:00", json!(["mon", "mon"]))] }),
                "invalid_attract_time_priorities",
            ),
            (
                json!({ "time_priorities": [dated(json!("2026-12-20"), json!("2026-12-19"))] }),
                "invalid_attract_time_priorities",
            ),
            (
                json!({ "time_priorities": [dated(json!("2026-02-30"), Value::Null)] }),
                "invalid_attract_time_priorities",
            ),
            (
                json!({ "time_priorities": [dated(Value::Null, json!("2026-12-1"))] }),
                "invalid_attract_time_priorities",
            ),
            (
                json!({ "time_priorities": [yearly(json!("12-20"), Value::Null)] }),
                "invalid_attract_time_priorities",
            ),
            (
                json!({ "time_priorities": [yearly(Value::Null, json!("01-02"))] }),
                "invalid_attract_time_priorities",
            ),
            (
                json!({ "time_priorities": [yearly(json!("2026-12-20"), json!("01-02"))] }),
                "invalid_attract_time_priorities",
            ),
            (
                json!({ "time_priorities": [yearly(json!("12-20"), json!("02-30"))] }),
                "invalid_attract_time_priorities",
            ),
            (
                json!({ "time_priorities": [dated(json!("12-20"), json!("12-24"))] }),
                "invalid_attract_time_priorities",
            ),
            (
                json!({ "time_priorities": [dated(json!(20261220), Value::Null)] }),
                "invalid_attract_settings",
            ),
            (
                json!({ "time_priorities": [window("09:00", "17:00", json!(["monday"]))] }),
                "invalid_attract_settings",
            ),
            (
                json!({ "time_priorities": [{ "start": "09:00", "end": "17:00", "priorities": {} }] }),
                "invalid_attract_time_priorities",
            ),
            (
                json!({ "time_priorities": [{ "start": "09:00", "end": "17:00", "priorities": { "tmnt": 0 } }] }),
                "invalid_attract_time_priorities",
            ),
            (
                json!({ "time_priorities": [{ "start": "09:00", "end": "17:00", "priorities": { "missing": 1 } }] }),
                "unknown_attract_game",
            ),
            (
                json!({ "time_priorities": [{ "start": "09:00", "end": "17:00" }] }),
                "invalid_attract_settings",
            ),
            (
                json!({ "time_priorities": [{ "start": "09:00", "end": "17:00", "priorities": { "tmnt": 1 }, "seat": "lobby" }] }),
                "invalid_attract_settings",
            ),
            (
                json!({ "time_priorities": vec![window("09:00", "17:00", json!([])); 21] }),
                "invalid_attract_time_priorities",
            ),
            (
                json!({ "easing": "cubic-bezier(0, 0, 1, 1)" }),
                "invalid_attract_settings",
            ),
            (json!([]), "invalid_attract_settings"),
        ] {
            let (status, error) = request_json(
                service.clone(),
                Method::PUT,
                "/api/v1/attract",
                Some(body.clone()),
            )
            .await;
            assert_eq!(status, 400, "{body}");
            assert_eq!(error["code"], code, "{body}");
        }
        let (_, stored) = request_json(service, Method::GET, "/api/v1/attract", None).await;
        assert_eq!(stored["updated_unix_ms"], 0);
    }

    #[tokio::test]
    async fn admin_page_loads_the_attract_panel_script() {
        let service = app().await.unwrap();
        let (index_status, _, index_body) =
            request_bytes(service.clone(), Method::GET, "/admin").await;
        assert_eq!(index_status, 200);
        let index_body = String::from_utf8(index_body).unwrap();
        assert!(index_body.contains("id=\"attract-panel\""));
        let attract = index_body.find("/admin/attract.js").unwrap();
        assert!(attract < index_body.find("/admin/app.js").unwrap());

        let (status, content_type, body) =
            request_bytes(service, Method::GET, "/admin/attract.js").await;
        assert_eq!(status, 200);
        assert_eq!(
            content_type.as_deref(),
            Some("text/javascript; charset=utf-8")
        );
        assert!(String::from_utf8(body).unwrap().contains("FourPlayAttract"));
    }

    #[test]
    fn attract_clock_times_are_two_digit_24_hour() {
        assert_eq!(super::attract_clock_minutes("00:00"), Some(0));
        assert_eq!(super::attract_clock_minutes("09:05"), Some(545));
        assert_eq!(super::attract_clock_minutes("23:59"), Some(1439));
        for time in [
            "24:00", "9:00", "09:5", "+9:00", "09:+5", "09:60", "0900", "09:00:00", "", "ab:cd",
        ] {
            assert_eq!(super::attract_clock_minutes(time), None, "{time:?}");
        }
    }

    #[test]
    fn attract_dates_are_real_calendar_days() {
        for date in [
            "2026-12-24",
            "2028-02-29",
            "2000-02-29",
            "0001-01-01",
            "2026-12-31",
        ] {
            assert!(super::valid_attract_date(date), "{date:?}");
        }
        for date in [
            "2026-02-29",
            "1900-02-29",
            "2026-04-31",
            "2026-13-01",
            "2026-00-10",
            "2026-01-00",
            "0000-01-01",
            "2026-1-01",
            "2026/12/24",
            "+026-12-24",
            "2026-12-+4",
            "2026-12-24T00",
            "",
        ] {
            assert!(!super::valid_attract_date(date), "{date:?}");
        }
        for day in ["01-01", "02-29", "12-31", "04-30"] {
            assert!(super::valid_attract_month_day(day), "{day:?}");
        }
        for day in [
            "02-30",
            "04-31",
            "13-01",
            "00-10",
            "01-00",
            "1-01",
            "2026-12-20",
            "12/20",
            "",
            "-12-20",
        ] {
            assert!(!super::valid_attract_month_day(day), "{day:?}");
        }
    }

    #[tokio::test]
    async fn attract_settings_require_api_auth() {
        let service = app().await.unwrap();
        for method in [Method::GET, Method::PUT] {
            let response = service
                .clone()
                .oneshot(
                    Request::builder()
                        .method(method.clone())
                        .uri("/api/v1/attract")
                        .header("content-type", "application/json")
                        .body(Body::from("{}"))
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::UNAUTHORIZED, "{method}");
        }
    }

    #[tokio::test]
    async fn stale_session_cleanup_requests_stops_for_old_nonterminal_sessions() {
        let service = app().await.unwrap();
        register_host_and_catalog(&service).await;
        let (_, created) = request_json(
            service.clone(),
            Method::POST,
            "/api/v1/sessions",
            Some(session_request("seat-one")),
        )
        .await;
        let session_id = created["id"].as_str().unwrap();
        tokio::time::sleep(Duration::from_millis(1_050)).await;

        let (cleanup_status, cleanup) = request_json(
            service.clone(),
            Method::POST,
            "/api/v1/sessions/cleanup-stale",
            Some(json!({ "stale_after_ms": 1000 })),
        )
        .await;

        assert_eq!(cleanup_status, 200);
        assert_eq!(cleanup["requested_count"], 1);
        assert_eq!(cleanup["requested"][0]["session_id"], session_id);
        assert_eq!(cleanup["requested"][0]["state"], "stopping");

        let (session_status, session) = request_json(
            service,
            Method::GET,
            &format!("/api/v1/sessions/{session_id}"),
            None,
        )
        .await;
        assert_eq!(session_status, 200);
        assert_eq!(session["state"], "stopping");
    }

    #[tokio::test]
    async fn stale_session_cleanup_rejects_invalid_thresholds() {
        let service = app().await.unwrap();
        let (status, response) = request_json(
            service,
            Method::POST,
            "/api/v1/sessions/cleanup-stale",
            Some(json!({ "stale_after_ms": 999 })),
        )
        .await;
        assert_eq!(status, 400);
        assert_eq!(response["code"], "invalid_stale_after_ms");
    }

    #[tokio::test]
    async fn player_slot_reservation_is_atomic_and_lease_based() {
        let service = app().await.unwrap();
        register_host_and_catalog(&service).await;
        let (_, created) = request_json(
            service.clone(),
            Method::POST,
            "/api/v1/sessions",
            Some(session_request("seat-one")),
        )
        .await;
        let session_id = created["id"].as_str().unwrap();
        let state_path =
            format!("/api/v1/runtime-hosts/reference-linux/sessions/{session_id}/state");
        for state in ["starting", "ready", "active"] {
            request_json(
                service.clone(),
                Method::PUT,
                &state_path,
                Some(json!({ "state": state, "failure_reason": null })),
            )
            .await;
        }

        let reserve_p2 = format!("/api/v1/sessions/{session_id}/player-slots/2/reserve");
        let (reserve_status, reserved) = request_json(
            service.clone(),
            Method::POST,
            &reserve_p2,
            Some(json!({ "seat_id": "seat-two" })),
        )
        .await;
        assert_eq!(reserve_status, 200);
        assert_eq!(reserved["player_slots"][1]["player_number"], 2);
        assert_eq!(reserved["player_slots"][1]["state"], "reserved");
        assert_eq!(reserved["player_slots"][1]["seat_id"], "seat-two");
        assert!(reserved["player_slots"][1]["lease_expires_unix_ms"].is_number());
        assert!(
            reserved["connection_grant"]["expires_unix_ms"]
                .as_u64()
                .unwrap()
                >= reserved["player_slots"][1]["lease_expires_unix_ms"]
                    .as_u64()
                    .unwrap()
        );

        let (retry_status, retry) = request_json(
            service.clone(),
            Method::POST,
            &reserve_p2,
            Some(json!({ "seat_id": "seat-two" })),
        )
        .await;
        assert_eq!(retry_status, 200);
        assert_eq!(retry["player_slots"][1]["seat_id"], "seat-two");

        let connect_p2 = format!("/api/v1/sessions/{session_id}/player-slots/2/connect");
        let (wrong_connect_status, wrong_connect) = request_json(
            service.clone(),
            Method::POST,
            &connect_p2,
            Some(json!({ "seat_id": "seat-three" })),
        )
        .await;
        assert_eq!(wrong_connect_status, 409);
        assert_eq!(wrong_connect["code"], "player_slot_unavailable");

        let (connect_status, connected) = request_json(
            service.clone(),
            Method::POST,
            &connect_p2,
            Some(json!({ "seat_id": "seat-two" })),
        )
        .await;
        assert_eq!(connect_status, 200);
        assert_eq!(connected["player_slots"][1]["state"], "occupied");
        assert_eq!(connected["player_slots"][1]["seat_id"], "seat-two");
        assert!(connected["player_slots"][1]["lease_expires_unix_ms"].is_null());

        let (connect_retry_status, connect_retry) = request_json(
            service.clone(),
            Method::POST,
            &connect_p2,
            Some(json!({ "seat_id": "seat-two" })),
        )
        .await;
        assert_eq!(connect_retry_status, 200);
        assert_eq!(connect_retry["player_slots"][1]["state"], "occupied");

        let disconnect_p2 = format!("/api/v1/sessions/{session_id}/player-slots/2/disconnect");
        let (wrong_disconnect_status, wrong_disconnect) = request_json(
            service.clone(),
            Method::POST,
            &disconnect_p2,
            Some(json!({ "seat_id": "seat-three" })),
        )
        .await;
        assert_eq!(wrong_disconnect_status, 409);
        assert_eq!(wrong_disconnect["code"], "player_slot_unavailable");

        let (disconnect_status, disconnected) = request_json(
            service.clone(),
            Method::POST,
            &disconnect_p2,
            Some(json!({ "seat_id": "seat-two" })),
        )
        .await;
        assert_eq!(disconnect_status, 200);
        assert_eq!(disconnected["player_slots"][1]["state"], "disconnected");
        assert_eq!(disconnected["player_slots"][1]["seat_id"], "seat-two");
        assert!(disconnected["player_slots"][1]["lease_expires_unix_ms"].is_number());

        let (reconnect_status, reconnected) = request_json(
            service.clone(),
            Method::POST,
            &connect_p2,
            Some(json!({ "seat_id": "seat-two" })),
        )
        .await;
        assert_eq!(reconnect_status, 200);
        assert_eq!(reconnected["player_slots"][1]["state"], "occupied");
        assert!(reconnected["player_slots"][1]["lease_expires_unix_ms"].is_null());

        let release_p2 = format!("/api/v1/sessions/{session_id}/player-slots/2/release");
        let (wrong_release_status, wrong_release) = request_json(
            service.clone(),
            Method::POST,
            &release_p2,
            Some(json!({ "seat_id": "seat-three" })),
        )
        .await;
        assert_eq!(wrong_release_status, 409);
        assert_eq!(wrong_release["code"], "player_slot_unavailable");

        let (release_status, released) = request_json(
            service.clone(),
            Method::POST,
            &release_p2,
            Some(json!({ "seat_id": "seat-two" })),
        )
        .await;
        assert_eq!(release_status, 200);
        assert_eq!(released["player_slots"][1]["state"], "open");
        assert!(released["player_slots"][1]["seat_id"].is_null());

        let (release_retry_status, release_retry) = request_json(
            service.clone(),
            Method::POST,
            &release_p2,
            Some(json!({ "seat_id": "seat-two" })),
        )
        .await;
        assert_eq!(release_retry_status, 200);
        assert_eq!(release_retry["player_slots"][1]["state"], "open");

        let (reserve_again_status, reserved_again) = request_json(
            service.clone(),
            Method::POST,
            &reserve_p2,
            Some(json!({ "seat_id": "seat-two" })),
        )
        .await;
        assert_eq!(reserve_again_status, 200);
        assert_eq!(reserved_again["player_slots"][1]["seat_id"], "seat-two");

        let (conflict_status, conflict) = request_json(
            service.clone(),
            Method::POST,
            &reserve_p2,
            Some(json!({ "seat_id": "seat-three" })),
        )
        .await;
        assert_eq!(conflict_status, 409);
        assert_eq!(conflict["code"], "player_slot_unavailable");

        let reserve_p3 = format!("/api/v1/sessions/{session_id}/player-slots/3/reserve");
        let (busy_status, busy) = request_json(
            service,
            Method::POST,
            &reserve_p3,
            Some(json!({ "seat_id": "seat-two" })),
        )
        .await;
        assert_eq!(busy_status, 409);
        assert_eq!(busy["code"], "seat_session_conflict");
    }

    #[tokio::test]
    async fn player_slot_reservation_rejects_missing_unstarted_and_unknown_slots() {
        let service = app().await.unwrap();
        register_host_and_catalog(&service).await;
        let (_, created) = request_json(
            service.clone(),
            Method::POST,
            "/api/v1/sessions",
            Some(session_request("seat-one")),
        )
        .await;
        let session_id = created["id"].as_str().unwrap();

        let allocating_path = format!("/api/v1/sessions/{session_id}/player-slots/2/reserve");
        let (allocating_status, allocating) = request_json(
            service.clone(),
            Method::POST,
            &allocating_path,
            Some(json!({ "seat_id": "seat-two" })),
        )
        .await;
        assert_eq!(allocating_status, 409);
        assert_eq!(allocating["code"], "player_slot_unavailable");

        let state_path =
            format!("/api/v1/runtime-hosts/reference-linux/sessions/{session_id}/state");
        for state in ["starting", "ready"] {
            request_json(
                service.clone(),
                Method::PUT,
                &state_path,
                Some(json!({ "state": state, "failure_reason": null })),
            )
            .await;
        }
        let missing_slot_path = format!("/api/v1/sessions/{session_id}/player-slots/9/reserve");
        let (slot_status, slot_error) = request_json(
            service.clone(),
            Method::POST,
            &missing_slot_path,
            Some(json!({ "seat_id": "seat-two" })),
        )
        .await;
        assert_eq!(slot_status, 404);
        assert_eq!(slot_error["code"], "player_slot_not_found");

        let (session_status, session_error) = request_json(
            service,
            Method::POST,
            "/api/v1/sessions/missing/player-slots/1/reserve",
            Some(json!({ "seat_id": "seat-two" })),
        )
        .await;
        assert_eq!(session_status, 404);
        assert_eq!(session_error["code"], "session_not_found");
    }

    #[tokio::test]
    async fn host_expiry_marks_assigned_sessions_runtime_lost() {
        let directory = tempfile::tempdir().unwrap();
        let service = app_with_database(
            directory.path().join("control-plane.sqlite3"),
            Duration::from_millis(100),
        )
        .await
        .unwrap();
        register_host_and_catalog(&service).await;
        let (_, created) = request_json(
            service.clone(),
            Method::POST,
            "/api/v1/sessions",
            Some(session_request("seat-one")),
        )
        .await;
        let session_id = created["id"].as_str().unwrap();
        tokio::time::sleep(Duration::from_millis(150)).await;

        request_json(
            service.clone(),
            Method::GET,
            "/api/v1/runtime-hosts/reference-linux",
            None,
        )
        .await;
        let session_path = format!("/api/v1/sessions/{session_id}");
        let (_, lost) = request_json(service, Method::GET, &session_path, None).await;
        assert_eq!(lost["state"], "runtime_lost");
        assert_eq!(lost["failure_reason"], "runtime host heartbeat expired");
    }

    #[tokio::test]
    async fn unknown_routes_return_not_found() {
        let response = app()
            .await
            .unwrap()
            .oneshot(Request::get("/api/v2").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(response.status(), 404);
    }
}
