//! Opt-in, direct-LAN browser seats. The shared bearer never leaves the server.
use crate::tester_access::{AccessError, TesterAccess};
use crate::wan_testers::{GateError, WanGate, WanTesterConfig};
use axum::{
    Json, Router,
    body::{Body, to_bytes},
    extract::{ConnectInfo, State},
    http::{HeaderMap, Method, Request, StatusCode},
    response::{IntoResponse, Response},
    routing::{delete, get, post},
};
use hmac::{Hmac, Mac};
use ipnet::IpNet;
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::Sha256;
use std::{
    net::{IpAddr, SocketAddr},
    sync::Arc,
};
use tower::ServiceExt;
use uuid::Uuid;

const COOKIE: &str = "fourplay_browser_seat";
const TTL_MS: u64 = 7 * 24 * 60 * 60 * 1000;
const MAX_BODY: usize = 300 * 1024;
type Signature = Hmac<Sha256>;

#[derive(Clone)]
struct Seats {
    app: Router,
    secret: Arc<String>,
    networks: Vec<IpNet>,
    origins: Vec<String>,
    wan: Option<WanGate>,
    attract: AttractConfig,
}

/// Environment variable for Client V5's attract-mode idle period, in seconds.
pub const ATTRACT_IDLE_ENVIRONMENT_VARIABLE: &str = "FOURPLAY_ATTRACT_IDLE_SECONDS";
/// Idle seconds before Client V5 enters attract mode when unset.
pub const DEFAULT_ATTRACT_IDLE_SECONDS: u32 = 45;
pub(crate) const MIN_ATTRACT_IDLE_SECONDS: u32 = 5;
pub(crate) const MAX_ATTRACT_IDLE_SECONDS: u32 = 60 * 60;

/// `0` (attract mode off) or 5..=3600 seconds; shared by the env var and Admin.
pub(crate) fn valid_attract_idle_seconds(seconds: u32) -> bool {
    seconds == 0 || (MIN_ATTRACT_IDLE_SECONDS..=MAX_ATTRACT_IDLE_SECONDS).contains(&seconds)
}

/// Parses the attract idle period: unset keeps the default, `0` disables attract
/// mode, and otherwise whole seconds from 5 to 3600 are accepted.
fn attract_idle_seconds(value: Option<&str>) -> Result<u32, String> {
    let Some(value) = value else {
        return Ok(DEFAULT_ATTRACT_IDLE_SECONDS);
    };
    let invalid = || {
        format!(
            "{ATTRACT_IDLE_ENVIRONMENT_VARIABLE} must be 0 (disabled) or whole seconds from \
             {MIN_ATTRACT_IDLE_SECONDS} to {MAX_ATTRACT_IDLE_SECONDS}"
        )
    };
    let seconds = value.trim().parse::<u32>().map_err(|_| invalid())?;
    if !valid_attract_idle_seconds(seconds) {
        return Err(invalid());
    }
    Ok(seconds)
}

/// Environment variable for how long each Client V5 attract slide shows, in seconds.
pub const ATTRACT_SLIDE_ENVIRONMENT_VARIABLE: &str = "FOURPLAY_ATTRACT_SLIDE_SECONDS";
/// Seconds each attract slide shows when unset.
pub const DEFAULT_ATTRACT_SLIDE_SECONDS: u32 = 10;
pub(crate) const MIN_ATTRACT_SLIDE_SECONDS: u32 = 3;
pub(crate) const MAX_ATTRACT_SLIDE_SECONDS: u32 = 5 * 60;

/// 3..=300 seconds; shared by the env var and Admin.
pub(crate) fn valid_attract_slide_seconds(seconds: u32) -> bool {
    (MIN_ATTRACT_SLIDE_SECONDS..=MAX_ATTRACT_SLIDE_SECONDS).contains(&seconds)
}

/// Parses the slide rotation interval: unset keeps the default, otherwise whole
/// seconds from 3 to 300 are accepted.
fn attract_slide_seconds(value: Option<&str>) -> Result<u32, String> {
    let Some(value) = value else {
        return Ok(DEFAULT_ATTRACT_SLIDE_SECONDS);
    };
    value
        .trim()
        .parse::<u32>()
        .ok()
        .filter(|seconds| valid_attract_slide_seconds(*seconds))
        .ok_or_else(|| {
            format!(
                "{ATTRACT_SLIDE_ENVIRONMENT_VARIABLE} must be whole seconds from \
                 {MIN_ATTRACT_SLIDE_SECONDS} to {MAX_ATTRACT_SLIDE_SECONDS}"
            )
        })
}

/// Environment variable for how Client V5 changes from one attract slide to the next.
pub const ATTRACT_TRANSITION_ENVIRONMENT_VARIABLE: &str = "FOURPLAY_ATTRACT_TRANSITION";

/// How one attract slide gives way to the next. Reduced-motion seats always cut.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum AttractTransition {
    /// The artwork changes at once and the title and description rise in.
    #[default]
    Rise,
    /// The artwork, title and description fade in together.
    Fade,
    /// Everything changes at once, with no animation.
    Cut,
}

impl AttractTransition {
    pub(crate) const NAMES: &str = "rise, fade or cut";

    fn as_str(self) -> &'static str {
        match self {
            Self::Rise => "rise",
            Self::Fade => "fade",
            Self::Cut => "cut",
        }
    }
}

/// Parses the transition: unset keeps `rise`; names are case-insensitive.
fn attract_transition(value: Option<&str>) -> Result<AttractTransition, String> {
    let Some(value) = value else {
        return Ok(AttractTransition::default());
    };
    match value.trim().to_ascii_lowercase().as_str() {
        "rise" => Ok(AttractTransition::Rise),
        "fade" => Ok(AttractTransition::Fade),
        "cut" => Ok(AttractTransition::Cut),
        _ => Err(format!(
            "{ATTRACT_TRANSITION_ENVIRONMENT_VARIABLE} must be {}",
            AttractTransition::NAMES
        )),
    }
}

/// Environment variable for the slide transition's easing curve.
pub const ATTRACT_EASING_ENVIRONMENT_VARIABLE: &str = "FOURPLAY_ATTRACT_EASING";

/// The CSS easing a rise or fade transition uses. A fixed set of standard
/// keywords, so nothing free-form reaches the stylesheet.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum AttractEasing {
    Ease,
    EaseIn,
    /// Fast start, gentle finish: what both transitions used before this setting.
    #[default]
    EaseOut,
    EaseInOut,
    Linear,
}

impl AttractEasing {
    pub(crate) const NAMES: &str = "ease, ease-in, ease-out, ease-in-out or linear";

    fn as_str(self) -> &'static str {
        match self {
            Self::Ease => "ease",
            Self::EaseIn => "ease-in",
            Self::EaseOut => "ease-out",
            Self::EaseInOut => "ease-in-out",
            Self::Linear => "linear",
        }
    }
}

/// Parses the easing: unset keeps `ease-out`; names are case-insensitive.
fn attract_easing(value: Option<&str>) -> Result<AttractEasing, String> {
    let Some(value) = value else {
        return Ok(AttractEasing::default());
    };
    match value.trim().to_ascii_lowercase().as_str() {
        "ease" => Ok(AttractEasing::Ease),
        "ease-in" => Ok(AttractEasing::EaseIn),
        "ease-out" => Ok(AttractEasing::EaseOut),
        "ease-in-out" => Ok(AttractEasing::EaseInOut),
        "linear" => Ok(AttractEasing::Linear),
        _ => Err(format!(
            "{ATTRACT_EASING_ENVIRONMENT_VARIABLE} must be {}",
            AttractEasing::NAMES
        )),
    }
}

/// Environment variable for the order attract slides show in.
pub const ATTRACT_ORDER_ENVIRONMENT_VARIABLE: &str = "FOURPLAY_ATTRACT_ORDER";

/// The order attract slides show in. Games with a live session always come first.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum AttractOrder {
    /// Library order, or the order Admin chose the games in.
    #[default]
    Library,
    /// By sort title, or by name when a game has none.
    Alphabetical,
    /// A new random order each time attract mode starts and each cycle.
    Shuffle,
}

impl AttractOrder {
    pub(crate) const NAMES: &str = "library, alphabetical or shuffle";

    fn as_str(self) -> &'static str {
        match self {
            Self::Library => "library",
            Self::Alphabetical => "alphabetical",
            Self::Shuffle => "shuffle",
        }
    }
}

/// Parses the slide order: unset keeps `library`; names are case-insensitive.
fn attract_order(value: Option<&str>) -> Result<AttractOrder, String> {
    let Some(value) = value else {
        return Ok(AttractOrder::default());
    };
    match value.trim().to_ascii_lowercase().as_str() {
        "library" => Ok(AttractOrder::Library),
        "alphabetical" => Ok(AttractOrder::Alphabetical),
        "shuffle" => Ok(AttractOrder::Shuffle),
        _ => Err(format!(
            "{ATTRACT_ORDER_ENVIRONMENT_VARIABLE} must be {}",
            AttractOrder::NAMES
        )),
    }
}

/// Environment variable for how long a slide transition animates, in milliseconds.
pub const ATTRACT_TRANSITION_MS_ENVIRONMENT_VARIABLE: &str = "FOURPLAY_ATTRACT_TRANSITION_MS";
pub(crate) const MIN_ATTRACT_TRANSITION_MS: u32 = 100;
/// The shortest slide is 3 seconds, so a transition never outlasts its slide.
pub(crate) const MAX_ATTRACT_TRANSITION_MS: u32 = 3_000;

/// 100..=3000 milliseconds; shared by the env var and Admin.
pub(crate) fn valid_attract_transition_ms(milliseconds: u32) -> bool {
    (MIN_ATTRACT_TRANSITION_MS..=MAX_ATTRACT_TRANSITION_MS).contains(&milliseconds)
}

/// Parses the transition length. Unset keeps each style's own length
/// (420 ms for rise, 700 ms for fade); cut has no animation to time.
fn attract_transition_ms(value: Option<&str>) -> Result<Option<u32>, String> {
    let Some(value) = value else {
        return Ok(None);
    };
    value
        .trim()
        .parse::<u32>()
        .ok()
        .filter(|milliseconds| valid_attract_transition_ms(*milliseconds))
        .map(Some)
        .ok_or_else(|| {
            format!(
                "{ATTRACT_TRANSITION_MS_ENVIRONMENT_VARIABLE} must be whole milliseconds from \
                 {MIN_ATTRACT_TRANSITION_MS} to {MAX_ATTRACT_TRANSITION_MS}"
            )
        })
}

/// Client V5 attract-mode server settings, validated once at startup.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct AttractConfig {
    idle_seconds: u32,
    slide_seconds: u32,
    transition: AttractTransition,
    /// `None` keeps the transition style's own length.
    transition_ms: Option<u32>,
    easing: AttractEasing,
    order: AttractOrder,
}

impl Default for AttractConfig {
    fn default() -> Self {
        Self {
            idle_seconds: DEFAULT_ATTRACT_IDLE_SECONDS,
            slide_seconds: DEFAULT_ATTRACT_SLIDE_SECONDS,
            transition: AttractTransition::default(),
            transition_ms: None,
            easing: AttractEasing::default(),
            order: AttractOrder::default(),
        }
    }
}

impl AttractConfig {
    /// Reads each setting by its environment variable name through `lookup`.
    fn from_lookup(lookup: impl Fn(&str) -> Option<String>) -> Result<Self, String> {
        Ok(Self {
            idle_seconds: attract_idle_seconds(
                lookup(ATTRACT_IDLE_ENVIRONMENT_VARIABLE).as_deref(),
            )?,
            slide_seconds: attract_slide_seconds(
                lookup(ATTRACT_SLIDE_ENVIRONMENT_VARIABLE).as_deref(),
            )?,
            transition: attract_transition(
                lookup(ATTRACT_TRANSITION_ENVIRONMENT_VARIABLE).as_deref(),
            )?,
            transition_ms: attract_transition_ms(
                lookup(ATTRACT_TRANSITION_MS_ENVIRONMENT_VARIABLE).as_deref(),
            )?,
            easing: attract_easing(lookup(ATTRACT_EASING_ENVIRONMENT_VARIABLE).as_deref())?,
            order: attract_order(lookup(ATTRACT_ORDER_ENVIRONMENT_VARIABLE).as_deref())?,
        })
    }

    fn from_environment() -> Result<Self, String> {
        Self::from_lookup(|name| std::env::var(name).ok())
    }
}

/// Empty settings disable automatic enrollment. No forwarded headers are trusted.
/// Uses the default attract timings.
pub fn with_browser_seats(
    app: Router,
    secret: String,
    networks: &str,
    origins: &str,
) -> Result<Router, String> {
    browser_router(
        app,
        secret,
        networks,
        origins,
        None,
        AttractConfig::default(),
    )
}

pub async fn with_wan_browser_seats(
    app: Router,
    secret: String,
    networks: &str,
    origins: &str,
    config: Option<WanTesterConfig>,
) -> Result<Router, String> {
    // Read here, beside the other browser-seat settings, so a bad value fails
    // startup with the same error path.
    let attract = AttractConfig::from_environment()?;
    let wan = match config {
        Some(config) => Some(WanGate::open(config).await?),
        None => None,
    };
    browser_router(app, secret, networks, origins, wan, attract)
}

fn browser_router(
    app: Router,
    secret: String,
    networks: &str,
    origins: &str,
    wan: Option<WanGate>,
    attract: AttractConfig,
) -> Result<Router, String> {
    let networks = networks
        .split(',')
        .filter(|s| !s.trim().is_empty())
        .map(|s| {
            s.trim()
                .parse::<IpNet>()
                .map_err(|_| "invalid FOURPLAY_BROWSER_SEAT_NETWORKS CIDR".to_owned())
        })
        .collect::<Result<Vec<_>, _>>()?;
    let origins = origins
        .split(',')
        .filter(|s| !s.trim().is_empty())
        .map(|s| {
            let url = reqwest::Url::parse(s.trim()).map_err(|_| "invalid browser seat origin")?;
            if !["http", "https"].contains(&url.scheme())
                || url.host_str().is_none()
                || !url.username().is_empty()
                || url.password().is_some()
                || url.path() != "/"
                || url.query().is_some()
                || url.fragment().is_some()
            {
                return Err(
                    "browser seat origins must be exact http(s) origins without paths".to_owned(),
                );
            }
            Ok(url.origin().ascii_serialization())
        })
        .collect::<Result<Vec<_>, String>>()?;
    let state = Seats {
        app: app.clone(),
        secret: Arc::new(secret),
        networks,
        origins,
        wan,
        attract,
    };
    Ok(app.merge(
        Router::new()
            .route("/client-v2", get(index))
            .route("/client-v2/", get(index))
            .route("/client-v2/experience.js", get(script))
            .route("/client-v2/styles.css", get(styles))
            .route("/client-v3", get(grid_index))
            .route("/client-v3/", get(grid_index))
            .route("/client-v3/experience.js", get(grid_script))
            .route("/client-v3/styles.css", get(grid_styles))
            .route("/client-v4", get(minimal_index))
            .route("/client-v4/", get(minimal_index))
            .route("/client-v4/experience.js", get(minimal_script))
            .route("/client-v4/styles.css", get(minimal_styles))
            .route("/client-v5", get(floating_index))
            .route("/client-v5/", get(floating_index))
            .route("/client-v5/experience.js", get(floating_script))
            .route("/client-v5/styles.css", get(floating_styles))
            .route("/client-v5/app-logo.png", get(floating_logo))
            .route("/play", get(play_index))
            .route("/play/", get(play_index))
            .route("/play/app.js", get(play_script))
            .route("/play/styles.css", get(play_styles))
            // Client V6 home mockups for the owner to compare. The public edge
            // proxies only exact paths and does not list these, so they are LAN-only.
            .route("/play/lab/floor", get(lab_floor))
            .route("/play/lab/spotlight", get(lab_spotlight))
            .route("/play/lab/arcade", get(lab_arcade))
            .route("/play/lab/lab.js", get(lab_script))
            .route("/play/lab/lab.css", get(lab_styles))
            .route("/client-v2/bootstrap", post(bootstrap))
            .route("/client-v2/webrtc-config", get(media_config))
            .route(
                "/client-v2/tester-access",
                get(tester_page).post(tester_enroll),
            )
            .route("/client-v2/tester-access.js", get(tester_script))
            .route(
                "/api/v1/admin/tester-invitations",
                get(admin_list_invitations).post(admin_issue_invitation),
            )
            .route(
                "/api/v1/admin/tester-invitations/{id}",
                delete(admin_revoke_invitation),
            )
            .route(
                "/client-v2/api/{*path}",
                get(proxy).post(proxy).delete(proxy),
            )
            .with_state(state),
    ))
}

fn admin_authorized(state: &Seats, headers: &HeaderMap) -> bool {
    headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .is_some_and(|candidate| {
            candidate.len() == state.secret.len()
                && candidate
                    .bytes()
                    .zip(state.secret.bytes())
                    .fold(0_u8, |difference, (a, b)| difference | (a ^ b))
                    == 0
        })
}

fn admin_access<'a>(state: &'a Seats, headers: &HeaderMap) -> Result<&'a TesterAccess, Response> {
    if !admin_authorized(state, headers) {
        return Err((StatusCode::UNAUTHORIZED, Json(json!({"code":"authentication_required","message":"a valid admin bearer token is required"}))).into_response());
    }
    state.wan.as_ref().map(|wan| &wan.access).ok_or_else(|| {
        (StatusCode::SERVICE_UNAVAILABLE, Json(json!({"code":"tester_access_disabled","message":"WAN tester access is not configured"}))).into_response()
    })
}

#[derive(Deserialize)]
struct IssueInvitationRequest {
    #[serde(default)]
    label: String,
    lifetime_hours: Option<u64>,
    max_seats: u32,
}

async fn admin_list_invitations(State(state): State<Seats>, headers: HeaderMap) -> Response {
    let access = match admin_access(&state, &headers) {
        Ok(value) => value,
        Err(response) => return response,
    };
    match access.list().await {
        Ok(invitations) => Json(json!({"invitations": invitations})).into_response(),
        Err(_) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"code":"tester_storage_unavailable","message":"Tester access storage is unavailable"}))).into_response(),
    }
}

async fn admin_issue_invitation(
    State(state): State<Seats>,
    headers: HeaderMap,
    Json(request): Json<IssueInvitationRequest>,
) -> Response {
    let access = match admin_access(&state, &headers) {
        Ok(value) => value,
        Err(response) => return response,
    };
    let now = crate::unix_time_ms();
    let expires = match request.lifetime_hours {
        None => crate::tester_access::NEVER_EXPIRES_MS,
        Some(hours) => match hours
            .checked_mul(3_600_000)
            .and_then(|duration| now.checked_add(duration))
        {
            Some(value) => value,
            None => return (
                StatusCode::BAD_REQUEST,
                Json(
                    json!({"code":"invalid_token_lifetime","message":"Token lifetime is invalid"}),
                ),
            )
                .into_response(),
        },
    };
    match access.issue_labeled(now, expires, request.max_seats, &request.label).await {
        Ok(invitation) => (StatusCode::CREATED, Json(json!({
            "id": invitation.id.to_string(),
            "token": invitation.code,
            "expires_ms": (expires != crate::tester_access::NEVER_EXPIRES_MS).then_some(expires),
            "max_seats": request.max_seats,
        }))).into_response(),
        Err(AccessError::InvalidSettings) => (StatusCode::BAD_REQUEST, Json(json!({"code":"invalid_token_settings","message":"Choose 1-8 users and a lifetime up to 365 days"}))).into_response(),
        Err(AccessError::Capacity) => (StatusCode::CONFLICT, Json(json!({"code":"tester_capacity","message":"The invitation limit has been reached"}))).into_response(),
        Err(_) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"code":"tester_storage_unavailable","message":"Tester access storage is unavailable"}))).into_response(),
    }
}

async fn admin_revoke_invitation(
    State(state): State<Seats>,
    headers: HeaderMap,
    axum::extract::Path(id): axum::extract::Path<String>,
) -> Response {
    let access = match admin_access(&state, &headers) {
        Ok(value) => value,
        Err(response) => return response,
    };
    let id = match Uuid::parse_str(&id) {
        Ok(value) => value,
        Err(_) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({"code":"invalid_invitation","message":"Invalid invitation ID"})),
            )
                .into_response();
        }
    };
    match access.revoke(id).await {
        Ok(true) => StatusCode::NO_CONTENT.into_response(),
        Ok(false) => (StatusCode::NOT_FOUND, Json(json!({"code":"invitation_not_found","message":"Invitation was not found or is already revoked"}))).into_response(),
        Err(_) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"code":"tester_storage_unavailable","message":"Tester access storage is unavailable"}))).into_response(),
    }
}

async fn index() -> Response {
    protected_response(
        (
            [("content-type", "text/html; charset=utf-8")],
            browser_html(),
        )
            .into_response(),
    )
}
fn browser_html() -> String {
    include_str!("../static/client/index.html")
        .replace("<body>", "<body data-client-version=\"2\">")
        .replace("</head>", "<link rel=\"stylesheet\" href=\"/client-v2/styles.css\" /></head>")
        .replace("<script src=\"/client/app.js\"", "<script src=\"/client-v2/experience.js\" defer></script>\n<script src=\"/client/app.js\"")
}
async fn grid_index() -> Response {
    protected_response(
        ([("content-type", "text/html; charset=utf-8")], grid_html()).into_response(),
    )
}
fn grid_html() -> String {
    browser_html()
        .replace("data-client-version=\"2\"", "data-client-version=\"2\" data-client-layout=\"grid\"")
        .replace("<title>4-Play Seat Client</title>", "<title>4-Play Arcade | V3</title>")
        .replace("</head>", "<link rel=\"stylesheet\" href=\"/client-v3/styles.css\" /></head>")
        .replace("<script src=\"/client/app.js\"", "<script src=\"/client-v3/experience.js\" defer></script>\n<script src=\"/client/app.js\"")
}
fn minimal_html() -> String {
    grid_html()
        .replace("data-client-layout=\"grid\"", "data-client-layout=\"grid\" data-client-skin=\"minimal\"")
        .replace("4-Play Arcade | V3", "4-Play Arcade | V4")
        .replace("</head>", "<link rel=\"stylesheet\" href=\"/client-v4/styles.css\" /></head>")
        .replace("<script src=\"/client/app.js\"", "<script src=\"/client-v4/experience.js\" defer></script>\n<script src=\"/client/app.js\"")
}
async fn minimal_index() -> Response {
    let html = minimal_html();
    protected_response(([("content-type", "text/html; charset=utf-8")], html).into_response())
}
async fn minimal_script() -> Response {
    super::static_response(
        "text/javascript; charset=utf-8",
        include_str!("../static/client-v4/experience.js"),
    )
}
async fn minimal_styles() -> Response {
    super::static_response(
        "text/css; charset=utf-8",
        include_str!("../static/client-v4/styles.css"),
    )
}

async fn floating_index(State(state): State<Seats>) -> Response {
    let generation = format!(
        "data-client-skin=\"minimal\" data-client-generation=\"5\" \
         data-attract-idle-seconds=\"{}\" data-attract-slide-seconds=\"{}\" \
         data-attract-transition=\"{}\" data-attract-transition-ms=\"{}\" \
         data-attract-easing=\"{}\" data-attract-order=\"{}\"",
        state.attract.idle_seconds,
        state.attract.slide_seconds,
        state.attract.transition.as_str(),
        // Empty keeps the transition style's own length.
        state
            .attract
            .transition_ms
            .map_or_else(String::new, |milliseconds| milliseconds.to_string()),
        state.attract.easing.as_str(),
        state.attract.order.as_str()
    );
    let html = minimal_html()
        .replace("data-client-skin=\"minimal\"", &generation)
        .replace("4-Play Arcade | V4", "4-Play Arcade | V5")
        .replace("</head>", "<link rel=\"stylesheet\" href=\"/client-v5/styles.css\" /></head>")
        .replace("<script src=\"/client/app.js\"", "<script src=\"/client-v5/experience.js\" defer></script>\n<script src=\"/client/app.js\"");
    protected_response(([("content-type", "text/html; charset=utf-8")], html).into_response())
}
async fn floating_script() -> Response {
    super::static_response(
        "text/javascript; charset=utf-8",
        include_str!("../static/client-v5/experience.js"),
    )
}
async fn floating_styles() -> Response {
    super::static_response(
        "text/css; charset=utf-8",
        include_str!("../static/client-v5/styles.css"),
    )
}
async fn floating_logo() -> Response {
    (
        [("content-type", "image/png")],
        Body::from(include_bytes!("../static/client-v5/app-logo.png").as_slice()),
    )
        .into_response()
}
// Client V6, a standalone page (no layering over the V1 markup). It reuses the
// V2 adapter and /client/carousel.js, and reads only the existing proxy routes.
async fn play_index() -> Response {
    protected_response(
        (
            [("content-type", "text/html; charset=utf-8")],
            include_str!("../static/play/index.html"),
        )
            .into_response(),
    )
}
async fn play_script() -> Response {
    super::static_response(
        "text/javascript; charset=utf-8",
        include_str!("../static/play/app.js"),
    )
}
async fn play_styles() -> Response {
    super::static_response(
        "text/css; charset=utf-8",
        include_str!("../static/play/styles.css"),
    )
}
async fn lab_floor() -> Response {
    protected_response(
        (
            [("content-type", "text/html; charset=utf-8")],
            include_str!("../static/play/lab/floor.html"),
        )
            .into_response(),
    )
}
async fn lab_spotlight() -> Response {
    protected_response(
        (
            [("content-type", "text/html; charset=utf-8")],
            include_str!("../static/play/lab/spotlight.html"),
        )
            .into_response(),
    )
}
async fn lab_arcade() -> Response {
    protected_response(
        (
            [("content-type", "text/html; charset=utf-8")],
            include_str!("../static/play/lab/arcade.html"),
        )
            .into_response(),
    )
}
async fn lab_script() -> Response {
    super::static_response(
        "text/javascript; charset=utf-8",
        include_str!("../static/play/lab/lab.js"),
    )
}
async fn lab_styles() -> Response {
    super::static_response(
        "text/css; charset=utf-8",
        include_str!("../static/play/lab/lab.css"),
    )
}
async fn grid_script() -> Response {
    super::static_response(
        "text/javascript; charset=utf-8",
        include_str!("../static/client-v3/experience.js"),
    )
}
async fn grid_styles() -> Response {
    super::static_response(
        "text/css; charset=utf-8",
        include_str!("../static/client-v3/styles.css"),
    )
}
async fn script() -> Response {
    super::static_response(
        "text/javascript; charset=utf-8",
        include_str!("../static/client-v2/experience.js"),
    )
}
async fn styles() -> Response {
    super::static_response(
        "text/css; charset=utf-8",
        include_str!("../static/client-v2/styles.css"),
    )
}

fn fail(status: StatusCode, message: &str) -> Response {
    protected_response(
        (
            status,
            Json(json!({"code":"browser_seat_access", "message":message})),
        )
            .into_response(),
    )
}
fn protected_response(mut response: Response) -> Response {
    let headers = response.headers_mut();
    headers.insert("cache-control", "no-store".parse().unwrap());
    headers.insert("x-frame-options", "DENY".parse().unwrap());
    headers.insert("referrer-policy", "same-origin".parse().unwrap());
    response
}

struct AccessDenied(StatusCode, &'static str);
fn gate_response(error: GateError) -> Response {
    let mut response = protected_response(
        (error.0, Json(json!({"code":error.1,"message":error.2}))).into_response(),
    );
    if error.0 == StatusCode::TOO_MANY_REQUESTS {
        response
            .headers_mut()
            .insert("retry-after", "60".parse().unwrap());
    }
    response
}

async fn media_config(
    State(state): State<Seats>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
) -> Response {
    let (_, _, wan_id) = match state.authorize(&headers, peer, false).await {
        Ok(v) => v,
        Err(r) => return r,
    };
    if let Some(id) = wan_id {
        let Some(media) = state.wan.as_ref().and_then(|w| w.media.as_ref()) else {
            return gate_response(GateError(
                StatusCode::SERVICE_UNAVAILABLE,
                "wan_media_unavailable",
                "Internet media is not configured yet.",
            ));
        };
        return protected_response(
            Json(media.browser_config(id, super::unix_time_ms())).into_response(),
        );
    }
    if state.identity(&headers, super::unix_time_ms()).is_none() {
        return fail(
            StatusCode::UNAUTHORIZED,
            "Browser seat expired. Reload the client.",
        );
    }
    protected_response(Json(json!({"iceServers":[]})).into_response())
}

async fn tester_page(
    State(state): State<Seats>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    request: Request<Body>,
) -> Response {
    let Some(wan) = state.wan.as_ref() else {
        return fail(StatusCode::NOT_FOUND, "Not found.");
    };
    if request.uri().query().is_some() {
        return fail(
            StatusCode::BAD_REQUEST,
            "Invitation codes must not be placed in URLs.",
        );
    }
    if let Err(error) = wan.transport(request.headers(), peer) {
        return gate_response(error);
    }
    let mut response = protected_response(
        (
            [("content-type", "text/html; charset=utf-8")],
            include_str!("../static/client-v2/tester-access.html"),
        )
            .into_response(),
    );
    response.headers_mut().insert("content-security-policy", "default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'".parse().unwrap());
    response
        .headers_mut()
        .insert("referrer-policy", "no-referrer".parse().unwrap());
    response
}

async fn tester_script() -> Response {
    super::static_response(
        "text/javascript; charset=utf-8",
        include_str!("../static/client-v2/tester-access.js"),
    )
}

async fn tester_enroll(
    State(state): State<Seats>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    request: Request<Body>,
) -> Response {
    let Some(wan) = state.wan.as_ref() else {
        return fail(StatusCode::NOT_FOUND, "Not found.");
    };
    if request.uri().query().is_some() {
        return fail(
            StatusCode::BAD_REQUEST,
            "Invitation codes must not be placed in URLs.",
        );
    }
    let ip = match wan.request(request.headers(), peer, true) {
        Ok(ip) => ip,
        Err(error) => return gate_response(error),
    };
    if let Err(error) = wan.take_attempt(ip) {
        return gate_response(error);
    }
    if request
        .headers()
        .get("content-type")
        .and_then(|s| s.to_str().ok())
        .map(|s| s.split(';').next().unwrap_or("").trim())
        != Some("application/json")
    {
        return fail(StatusCode::UNSUPPORTED_MEDIA_TYPE, "Expected JSON.");
    }
    let now = super::unix_time_ms();
    // Retrying a form submission with an already valid cookie must not consume a
    // second browser enrollment. It does not refresh/extend that cookie.
    if wan.identity(request.headers(), now).await.is_ok() {
        return protected_response(Json(json!({"ok":true})).into_response());
    }
    let bytes = match to_bytes(request.into_body(), 1024).await {
        Ok(b) => b,
        Err(_) => return fail(StatusCode::PAYLOAD_TOO_LARGE, "Request too large."),
    };
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Enrollment {
        invitation: String,
    }
    let body: Enrollment = match serde_json::from_slice(&bytes) {
        Ok(v) => v,
        Err(_) => return fail(StatusCode::BAD_REQUEST, "Expected an invitation code."),
    };
    let admission = match wan.access.redeem(&body.invitation, now).await {
        Ok(v) => v,
        Err(crate::tester_access::AccessError::Capacity) => {
            return gate_response(GateError(
                StatusCode::SERVICE_UNAVAILABLE,
                "tester_capacity",
                "All tester seats are currently in use.",
            ));
        }
        Err(crate::tester_access::AccessError::Storage) => {
            return gate_response(GateError(
                StatusCode::SERVICE_UNAVAILABLE,
                "tester_storage_unavailable",
                "Tester access is temporarily unavailable.",
            ));
        }
        Err(_) => {
            return gate_response(GateError(
                StatusCode::UNAUTHORIZED,
                "tester_invitation_denied",
                "Invitation is invalid, expired, revoked, or already used.",
            ));
        }
    };
    let mut response = protected_response(Json(json!({"ok":true})).into_response());
    response.headers_mut().insert(
        "set-cookie",
        format!(
            "{}={}; Path=/client-v2; HttpOnly; Secure; SameSite=Strict; Max-Age={}",
            crate::wan_testers::COOKIE,
            admission.credential,
            ((admission.expires_ms - now) / 1000).max(1)
        )
        .parse()
        .unwrap(),
    );
    response
}

impl IntoResponse for AccessDenied {
    fn into_response(self) -> Response {
        fail(self.0, self.1)
    }
}

impl Seats {
    async fn authorize(
        &self,
        headers: &HeaderMap,
        peer: SocketAddr,
        write: bool,
    ) -> Result<(IpAddr, String, Option<Uuid>), Response> {
        if let Some(wan) = self.wan.as_ref().filter(|wan| wan.matches_host(headers)) {
            let ip = wan.request(headers, peer, write).map_err(gate_response)?;
            let id = wan
                .identity(headers, super::unix_time_ms())
                .await
                .map_err(gate_response)?;
            return Ok((ip, wan.origin.clone(), Some(id)));
        }
        self.check(headers, peer, write)
            .map(|(ip, origin)| (ip, origin, None))
            .map_err(IntoResponse::into_response)
    }
    fn check(
        &self,
        headers: &HeaderMap,
        peer: SocketAddr,
        write: bool,
    ) -> Result<(IpAddr, String), AccessDenied> {
        if self.networks.is_empty() || self.origins.is_empty() {
            return Err(AccessDenied(
                StatusCode::SERVICE_UNAVAILABLE,
                "Automatic browser seats are not enabled by this site's operator.",
            ));
        }
        let ip = match peer.ip() {
            IpAddr::V6(ip) => ip
                .to_ipv4_mapped()
                .map(IpAddr::V4)
                .unwrap_or(IpAddr::V6(ip)),
            ip => ip,
        };
        if !self.networks.iter().any(|network| network.contains(&ip)) {
            return Err(AccessDenied(
                StatusCode::FORBIDDEN,
                "This network is not approved for browser seats.",
            ));
        }
        let host = headers
            .get("host")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        let origin = self.origins.iter().find(|origin| {
            origin
                .split_once("://")
                .is_some_and(|(_, authority)| authority == host)
        });
        let Some(origin) = origin else {
            return Err(AccessDenied(
                StatusCode::FORBIDDEN,
                "Unapproved browser seat host.",
            ));
        };
        let supplied = headers.get("origin").and_then(|v| v.to_str().ok());
        if headers.get("x-4play-client").and_then(|v| v.to_str().ok()) != Some("v2")
            || supplied.is_some_and(|value| value != origin)
            || (write && supplied != Some(origin))
            || headers
                .get("sec-fetch-site")
                .is_some_and(|value| value != "same-origin" && value != "none")
        {
            return Err(AccessDenied(
                StatusCode::FORBIDDEN,
                "Browser requests must come from this site's own client.",
            ));
        }
        Ok((ip, origin.clone()))
    }

    fn mac(&self, value: &str) -> Signature {
        let mut mac =
            Signature::new_from_slice(self.secret.as_bytes()).expect("HMAC accepts any key size");
        mac.update(b"4play-browser-seat-v2\0");
        mac.update(value.as_bytes());
        mac
    }
    fn issue(&self, id: Uuid, now: u64, secure: bool) -> String {
        let value = format!("{id}.{}", now.saturating_add(TTL_MS));
        let signature: String = self
            .mac(&value)
            .finalize()
            .into_bytes()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        format!(
            "{COOKIE}={value}.{signature}; Path=/client-v2; HttpOnly; SameSite=Strict; Max-Age={}{}",
            TTL_MS / 1000,
            if secure { "; Secure" } else { "" }
        )
    }
    fn identity(&self, headers: &HeaderMap, now: u64) -> Option<Uuid> {
        let cookies = headers.get("cookie")?.to_str().ok()?;
        let value = cookies
            .split(';')
            .map(str::trim)
            .find_map(|s| s.strip_prefix(&format!("{COOKIE}=")))?;
        let (payload, signature) = value.rsplit_once('.')?;
        let (id, expires) = payload.split_once('.')?;
        let expires = expires.parse::<u64>().ok()?;
        if expires <= now || expires > now.saturating_add(TTL_MS) || signature.len() != 64 {
            return None;
        }
        let bytes = (0..64)
            .step_by(2)
            .map(|index| u8::from_str_radix(signature.get(index..index + 2)?, 16).ok())
            .collect::<Option<Vec<_>>>()?;
        self.mac(payload).verify_slice(&bytes).ok()?;
        Uuid::parse_str(id).ok()
    }
}

async fn bootstrap(
    State(state): State<Seats>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
) -> Response {
    let (ip, origin, wan_id) = match state.authorize(&headers, peer, true).await {
        Ok(value) => value,
        Err(response) => return response,
    };
    let now = super::unix_time_ms();
    let id = wan_id
        .or_else(|| state.identity(&headers, now))
        .unwrap_or_else(Uuid::new_v4);
    let mut response =
        Json(json!({ "seat_id":format!("browser-{id}"), "destination_address":ip.to_string() }))
            .into_response();
    if wan_id.is_none() {
        response.headers_mut().insert(
            "set-cookie",
            state
                .issue(id, now, origin.starts_with("https:"))
                .parse()
                .unwrap(),
        );
    }
    protected_response(response)
}

fn allowed(method: &Method, path: &str) -> bool {
    let parts: Vec<_> = path.split('/').collect();
    if method == Method::GET
        && (matches!(
            path,
            "games" | "active-sessions" | "attract" | "experimental/webrtc/status"
        ) || path.starts_with("assets/"))
    {
        return true;
    }
    if method == Method::POST && path == "sessions" {
        return true;
    }
    if parts.len() < 2 || parts[0] != "sessions" || Uuid::parse_str(parts[1]).is_err() {
        return false;
    }
    match (method.as_str(), &parts[2..]) {
        ("GET", [])
        | ("POST", ["stop"])
        | ("POST", ["spectators"])
        | ("POST", ["webrtc", "offer"]) => true,
        ("DELETE", ["spectators", grant]) => Uuid::parse_str(grant).is_ok(),
        ("POST", ["player-slots", player, action]) => {
            player.parse::<u32>().is_ok_and(|n| (1..=4).contains(&n))
                && ["reserve", "connect", "disconnect", "release"].contains(action)
        }
        ("POST", ["player-slots", player, "webrtc-input", "lease"]) => {
            player.parse::<u32>().is_ok_and(|n| (1..=4).contains(&n))
        }
        _ => false,
    }
}

fn scrub(value: &mut Value) {
    match value {
        Value::Object(map) => {
            map.remove("token");
            for value in map.values_mut() {
                scrub(value);
            }
        }
        Value::Array(values) => {
            for value in values {
                scrub(value);
            }
        }
        _ => (),
    }
}

async fn proxy(
    State(state): State<Seats>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    request: Request<Body>,
) -> Response {
    let (ip, _, wan_id) = match state
        .authorize(request.headers(), peer, request.method() != Method::GET)
        .await
    {
        Ok(value) => value,
        Err(response) => return response,
    };
    let Some(id) = wan_id.or_else(|| state.identity(request.headers(), super::unix_time_ms()))
    else {
        return fail(
            StatusCode::UNAUTHORIZED,
            "Browser seat expired. Reload the client to reconnect.",
        );
    };
    let seat = format!("browser-{id}");
    let wan_admission = if wan_id.is_some() {
        crate::wan_testers::admission_fingerprint(request.headers())
    } else {
        None
    };
    let path = request
        .uri()
        .path()
        .strip_prefix("/client-v2/api/")
        .unwrap_or("");
    if !allowed(request.method(), path) || request.uri().query().is_some() {
        return fail(
            StatusCode::FORBIDDEN,
            "This operation is not available to browser seats.",
        );
    }
    // Read/stop only your own session. Join/spectate use existing slot/grant ownership checks.
    let parts: Vec<_> = path.split('/').collect();
    if parts.first() == Some(&"sessions")
        && (request.method() == Method::GET || parts.last() == Some(&"stop"))
    {
        let lookup = Request::builder()
            .uri(format!("/api/v1/sessions/{}", parts[1]))
            .header("authorization", format!("Bearer {}", state.secret))
            .body(Body::empty())
            .unwrap();
        let response = state.app.clone().oneshot(lookup).await.unwrap();
        if !response.status().is_success() {
            return protected_response(response);
        }
        let bytes = match to_bytes(response.into_body(), MAX_BODY).await {
            Ok(bytes) => bytes,
            Err(_) => return fail(StatusCode::BAD_GATEWAY, "Session lookup failed."),
        };
        let session: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        let owns = session["seat_id"] == seat;
        let plays = session["player_slots"]
            .as_array()
            .is_some_and(|slots| slots.iter().any(|slot| slot["seat_id"] == seat));
        if !owns && (parts.last() == Some(&"stop") || !plays) {
            return fail(
                StatusCode::FORBIDDEN,
                "This browser does not own that session.",
            );
        }
    }
    let target = format!("/api/v1/{path}");
    let (mut parts, body) = request.into_parts();
    let body = if parts.method == Method::GET {
        Body::empty()
    } else {
        let bytes = match to_bytes(body, MAX_BODY).await {
            Ok(bytes) => bytes,
            Err(_) => return fail(StatusCode::PAYLOAD_TOO_LARGE, "Browser request too large."),
        };
        let mut value: Value = match serde_json::from_slice(&bytes) {
            Ok(Value::Object(map)) => Value::Object(map),
            _ => return fail(StatusCode::BAD_REQUEST, "Expected a JSON object."),
        };
        value["seat_id"] = json!(seat);
        if target == "/api/v1/sessions" || target.ends_with("/spectators") {
            value["destination_address"] = json!(ip.to_string());
        }
        Body::from(serde_json::to_vec(&value).unwrap())
    };
    parts.uri = target.parse().unwrap();
    // Do not carry the outer wildcard's routing parameters into the inner API.
    // Preserve only the real socket peer, used for WebRTC ICE address handling.
    parts.extensions.clear();
    parts
        .extensions
        .insert(ConnectInfo(SocketAddr::new(ip, peer.port())));
    if let Some(admission_hash) = wan_admission {
        parts
            .extensions
            .insert(super::WanMediaRequest { admission_hash });
    }
    // Forward only server-built headers, never the edge key, cookie, or a
    // browser-supplied private publisher/input/forwarding header.
    parts.headers = HeaderMap::new();
    parts.headers.insert(
        "authorization",
        format!("Bearer {}", state.secret).parse().unwrap(),
    );
    parts
        .headers
        .insert("content-type", "application/json".parse().unwrap());
    let response = state
        .app
        .clone()
        .oneshot(Request::from_parts(parts, body))
        .await
        .unwrap();
    if !response
        .headers()
        .get("content-type")
        .is_some_and(|value| value.to_str().unwrap_or("").starts_with("application/json"))
    {
        return protected_response(response);
    }
    let (parts, body) = response.into_parts();
    let bytes = match to_bytes(body, 8 * 1024 * 1024).await {
        Ok(bytes) => bytes,
        Err(_) => return fail(StatusCode::BAD_GATEWAY, "Browser response too large."),
    };
    let mut value: Value = match serde_json::from_slice(&bytes) {
        Ok(value) => value,
        Err(_) => return fail(StatusCode::BAD_GATEWAY, "Invalid browser response."),
    };
    scrub(&mut value);
    let mut response = Response::from_parts(parts, Body::from(serde_json::to_vec(&value).unwrap()));
    response.headers_mut().remove("content-length");
    protected_response(response)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::extract::Request as ExtractRequest;

    const SECRET: &str = "server-only-test-seat-secret";
    const ORIGIN: &str = "http://192.168.20.68:8080";
    const WAN_ORIGIN: &str = "https://arcade.example.test";
    const EDGE_KEY: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

    async fn wan_fixture() -> (
        tempfile::TempDir,
        crate::tester_access::TesterAccess,
        Router,
    ) {
        let dir = tempfile::tempdir().unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
        }
        let database = dir.path().join("testers.db");
        let access = crate::tester_access::TesterAccess::open(&database)
            .await
            .unwrap();
        let app = with_wan_browser_seats(
            Router::new().route("/api/v1/{*path}", get(echo).post(echo).delete(echo)),
            SECRET.into(),
            "192.168.20.0/24",
            ORIGIN,
            Some(WanTesterConfig {
                origin: WAN_ORIGIN.into(),
                edge_key: EDGE_KEY.into(),
                database,
            }),
        )
        .await
        .unwrap();
        (dir, access, app)
    }
    fn wan_request(method: Method, path: &str, cookie: Option<&str>) -> Request<Body> {
        let mut r = request(method, path, cookie, "127.0.0.1", WAN_ORIGIN);
        r.headers_mut()
            .insert("host", "arcade.example.test".parse().unwrap());
        r.headers_mut()
            .insert("x-4play-edge-key", EDGE_KEY.parse().unwrap());
        r.headers_mut()
            .insert("x-4play-client-ip", "192.0.2.123".parse().unwrap());
        r
    }
    async fn wan_enroll(app: Router, code: &str) -> Response {
        let r = wan_request(Method::POST, "/client-v2/tester-access", None);
        let (parts, _) = r.into_parts();
        app.oneshot(Request::from_parts(
            parts,
            Body::from(json!({"invitation":code}).to_string()),
        ))
        .await
        .unwrap()
    }

    #[tokio::test]
    async fn wan_enrollment_cookie_scope_revocation_and_scoped_proxy() {
        let (_dir, access, app) = wan_fixture().await;
        let now = super::super::unix_time_ms();
        let invite = access.issue(now, now + 3_600_000, 1).await.unwrap();
        let unauth = app
            .clone()
            .oneshot(wan_request(Method::POST, "/client-v2/bootstrap", None))
            .await
            .unwrap();
        assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(body(unauth).await["code"], "tester_access_required");
        let response = wan_enroll(app.clone(), &invite.code).await;
        assert_eq!(response.status(), StatusCode::OK);
        let full_cookie = response.headers()["set-cookie"]
            .to_str()
            .unwrap()
            .to_owned();
        assert!(full_cookie.contains("Path=/client-v2; HttpOnly; Secure; SameSite=Strict"));
        let cookie = full_cookie.split(';').next().unwrap();
        let response_body = body(response).await;
        assert_eq!(response_body, json!({"ok":true}));
        let bootstrap = app
            .clone()
            .oneshot(wan_request(
                Method::POST,
                "/client-v2/bootstrap",
                Some(cookie),
            ))
            .await
            .unwrap();
        assert_eq!(bootstrap.status(), StatusCode::OK);
        assert!(bootstrap.headers().get("set-cookie").is_none());
        let identity = body(bootstrap).await;
        assert_eq!(identity["destination_address"], "192.0.2.123");
        let response = app
            .clone()
            .oneshot(wan_request(
                Method::POST,
                "/client-v2/api/sessions",
                Some(cookie),
            ))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let value = body(response).await;
        assert_eq!(value["peer"], "192.0.2.123");
        assert_eq!(value["echo"]["seat_id"], identity["seat_id"]);
        assert!(value["connection_grant"].get("token").is_none());
        for path in [
            "/client-v2/api/runtime-hosts",
            "/client-v2/api/games/tmnt/metadata",
            "/client-v2/api/sessions/cleanup",
        ] {
            let r = app
                .clone()
                .oneshot(wan_request(Method::POST, path, Some(cookie)))
                .await
                .unwrap();
            assert_eq!(r.status(), StatusCode::FORBIDDEN);
        }
        // Existing cookie cannot consume a new enrollment by retrying the form.
        let r = app
            .clone()
            .oneshot(wan_request(
                Method::POST,
                "/client-v2/tester-access",
                Some(cookie),
            ))
            .await
            .unwrap();
        assert_eq!(r.status(), StatusCode::OK);
        assert_eq!(access.list().await.unwrap()[0].used_seats, 1);
        access.revoke(invite.id).await.unwrap();
        let r = app
            .oneshot(wan_request(
                Method::GET,
                "/client-v2/api/games",
                Some(cookie),
            ))
            .await
            .unwrap();
        assert_eq!(r.status(), StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn wan_forged_edges_origins_and_lan_cookie_cannot_enroll() {
        let (_dir, access, app) = wan_fixture().await;
        for variant in 0..8 {
            let mut r = wan_request(Method::POST, "/client-v2/tester-access", None);
            match variant {
                0 => {
                    r.headers_mut().remove("x-4play-edge-key");
                }
                1 => {
                    r.headers_mut()
                        .insert("x-4play-edge-key", "b".repeat(64).parse().unwrap());
                }
                2 => {
                    r.extensions_mut().insert(ConnectInfo(
                        "192.168.20.10:1234".parse::<SocketAddr>().unwrap(),
                    ));
                }
                3 => {
                    r.headers_mut()
                        .insert("origin", "https://evil.example".parse().unwrap());
                }
                4 => {
                    r.headers_mut().remove("origin");
                }
                5 => {
                    r.headers_mut()
                        .insert("x-4play-client-ip", "127.0.0.1".parse().unwrap());
                }
                6 => {
                    r.headers_mut()
                        .append("x-4play-client-ip", "192.0.2.5".parse().unwrap());
                }
                _ => {
                    r.headers_mut()
                        .insert("sec-fetch-site", "cross-site".parse().unwrap());
                }
            }
            let response = app.clone().oneshot(r).await.unwrap();
            assert_eq!(
                response.status(),
                StatusCode::FORBIDDEN,
                "variant {variant}"
            );
        }
        assert!(access.list().await.unwrap().is_empty());
        // A valid LAN cookie is not a public admission cookie, and real LAN
        // enrollment remains independent of this new opt-in policy.
        let (cookie, _) = enroll(app.clone()).await;
        let r = app
            .oneshot(wan_request(
                Method::POST,
                "/client-v2/bootstrap",
                Some(&cookie),
            ))
            .await
            .unwrap();
        assert_eq!(r.status(), StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn wan_login_limits_and_secrets_in_urls_are_rejected() {
        let (_dir, _access, app) = wan_fixture().await;
        for _ in 0..5 {
            let r = wan_enroll(app.clone(), &"f".repeat(64)).await;
            assert_eq!(r.status(), StatusCode::UNAUTHORIZED);
        }
        let r = wan_enroll(app.clone(), &"f".repeat(64)).await;
        assert_eq!(r.status(), StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(r.headers()["retry-after"], "60");
        for method in [Method::GET, Method::POST] {
            let r = app
                .clone()
                .oneshot(wan_request(
                    method,
                    "/client-v2/tester-access?invitation=secret",
                    None,
                ))
                .await
                .unwrap();
            assert_eq!(r.status(), StatusCode::BAD_REQUEST);
        }
        let r = app
            .clone()
            .oneshot(wan_request(Method::GET, "/client-v2/tester-access", None))
            .await
            .unwrap();
        assert_eq!(r.status(), StatusCode::OK);
        assert!(r.headers().get("content-security-policy").is_some());
        let r = fixture()
            .oneshot(wan_request(Method::GET, "/client-v2/tester-access", None))
            .await
            .unwrap();
        assert_eq!(r.status(), StatusCode::NOT_FOUND);
    }
    async fn echo(request: ExtractRequest) -> Json<Value> {
        assert!(!request.headers().contains_key("x-4play-edge-key"));
        assert!(!request.headers().contains_key("cookie"));
        assert_eq!(
            request.headers()["authorization"],
            format!("Bearer {SECRET}")
        );
        let peer = request
            .extensions()
            .get::<ConnectInfo<SocketAddr>>()
            .map(|p| p.0.ip().to_string());
        let bytes = to_bytes(request.into_body(), MAX_BODY).await.unwrap();
        let body: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        Json(
            json!({"echo":body,"peer":peer,"connection_grant":{"token":"private-runtime-token", "webrtc_signaling":{"offer_path":"/api/v1/sessions/test/webrtc/offer"}}}),
        )
    }
    fn fixture() -> Router {
        with_browser_seats(
            Router::new().route("/api/v1/{*path}", get(echo).post(echo).delete(echo)),
            SECRET.into(),
            "192.168.20.0/24,192.168.0.0/24",
            ORIGIN,
        )
        .unwrap()
    }
    fn request(
        method: Method,
        path: &str,
        cookie: Option<&str>,
        ip: &str,
        origin: &str,
    ) -> Request<Body> {
        let mut request = Request::builder()
            .method(method)
            .uri(path)
            .header("host", "192.168.20.68:8080")
            .header("origin", origin)
            .header("x-4play-client", "v2")
            .header("content-type", "application/json");
        if let Some(cookie) = cookie {
            request = request.header("cookie", cookie);
        }
        let mut request = request
            .body(Body::from(
                r#"{"game_id":"tmnt","seat_id":"someone-else","destination_address":"8.8.8.8"}"#,
            ))
            .unwrap();
        request.extensions_mut().insert(ConnectInfo(
            format!("{ip}:12345").parse::<SocketAddr>().unwrap(),
        ));
        request
    }
    async fn body(response: Response) -> Value {
        let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
        serde_json::from_slice(&bytes)
            .unwrap_or_else(|_| json!({"text":String::from_utf8_lossy(&bytes)}))
    }
    async fn enroll(app: Router) -> (String, String) {
        let response = app
            .oneshot(request(
                Method::POST,
                "/client-v2/bootstrap",
                None,
                "192.168.20.10",
                ORIGIN,
            ))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let cookie = response.headers()["set-cookie"]
            .to_str()
            .unwrap()
            .to_owned();
        assert!(cookie.contains("HttpOnly; SameSite=Strict"));
        assert!(cookie.contains("Path=/client-v2"));
        let value = body(response).await;
        assert!(!value.to_string().contains(SECRET));
        (
            cookie.split(';').next().unwrap().to_owned(),
            value["seat_id"].as_str().unwrap().into(),
        )
    }

    #[tokio::test]
    async fn cookie_identity_is_automatic_stable_and_server_scoped() {
        let app = fixture();
        let (cookie, seat) = enroll(app.clone()).await;
        let renewed = app
            .clone()
            .oneshot(request(
                Method::POST,
                "/client-v2/bootstrap",
                Some(&cookie),
                "192.168.0.186",
                ORIGIN,
            ))
            .await
            .unwrap();
        assert_eq!(body(renewed).await["seat_id"], seat);
        // A fresh app process with the same server secret recognizes the cookie.
        let response = fixture()
            .oneshot(request(
                Method::POST,
                "/client-v2/api/sessions",
                Some(&cookie),
                "192.168.0.186",
                ORIGIN,
            ))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()["cache-control"], "no-store");
        let value = body(response).await;
        assert_eq!(value["echo"]["seat_id"], seat);
        assert_eq!(value["echo"]["destination_address"], "192.168.0.186");
        assert_eq!(value["peer"], "192.168.0.186");
        assert!(value["connection_grant"]["token"].is_null());
        assert!(!value.to_string().contains("private-runtime-token"));
        let (other, other_seat) = enroll(app).await;
        assert_ne!(cookie, other);
        assert_ne!(seat, other_seat);
    }

    #[test]
    fn attract_idle_accepts_default_disabled_and_bounded_seconds() {
        assert_eq!(attract_idle_seconds(None), Ok(DEFAULT_ATTRACT_IDLE_SECONDS));
        assert_eq!(attract_idle_seconds(Some("0")), Ok(0));
        assert_eq!(attract_idle_seconds(Some("5")), Ok(5));
        assert_eq!(attract_idle_seconds(Some(" 120 ")), Ok(120));
        assert_eq!(attract_idle_seconds(Some("3600")), Ok(3600));
        for value in ["4", "3601", "-1", "1.5", "", "soon"] {
            assert!(attract_idle_seconds(Some(value)).is_err(), "{value:?}");
        }
    }

    #[test]
    fn attract_slides_accept_default_and_bounded_seconds() {
        assert_eq!(
            attract_slide_seconds(None),
            Ok(DEFAULT_ATTRACT_SLIDE_SECONDS)
        );
        assert_eq!(attract_slide_seconds(Some("3")), Ok(3));
        assert_eq!(attract_slide_seconds(Some(" 25 ")), Ok(25));
        assert_eq!(attract_slide_seconds(Some("300")), Ok(300));
        for value in ["0", "2", "301", "-5", "7.5", "", "slow"] {
            let error = attract_slide_seconds(Some(value)).unwrap_err();
            assert!(
                error.contains(ATTRACT_SLIDE_ENVIRONMENT_VARIABLE),
                "{value:?}"
            );
        }
    }

    fn attract_config(settings: &[(&str, &str)]) -> Result<AttractConfig, String> {
        AttractConfig::from_lookup(|name| {
            settings
                .iter()
                .find(|(variable, _)| *variable == name)
                .map(|(_, value)| (*value).to_owned())
        })
    }

    #[test]
    fn attract_timings_report_whichever_setting_is_bad() {
        assert_eq!(attract_config(&[]), Ok(AttractConfig::default()));
        assert_eq!(
            attract_config(&[
                (ATTRACT_IDLE_ENVIRONMENT_VARIABLE, "0"),
                (ATTRACT_SLIDE_ENVIRONMENT_VARIABLE, "20"),
                (ATTRACT_TRANSITION_ENVIRONMENT_VARIABLE, "fade"),
                (ATTRACT_TRANSITION_MS_ENVIRONMENT_VARIABLE, "1500"),
                (ATTRACT_EASING_ENVIRONMENT_VARIABLE, "linear"),
                (ATTRACT_ORDER_ENVIRONMENT_VARIABLE, "shuffle"),
            ]),
            Ok(AttractConfig {
                idle_seconds: 0,
                slide_seconds: 20,
                transition: AttractTransition::Fade,
                transition_ms: Some(1500),
                easing: AttractEasing::Linear,
                order: AttractOrder::Shuffle,
            })
        );
        for (variable, bad) in [
            (ATTRACT_IDLE_ENVIRONMENT_VARIABLE, "2"),
            (ATTRACT_SLIDE_ENVIRONMENT_VARIABLE, "1"),
            (ATTRACT_TRANSITION_ENVIRONMENT_VARIABLE, "wipe"),
            (ATTRACT_TRANSITION_MS_ENVIRONMENT_VARIABLE, "50"),
            (ATTRACT_EASING_ENVIRONMENT_VARIABLE, "bounce"),
            (ATTRACT_ORDER_ENVIRONMENT_VARIABLE, "random"),
        ] {
            let error = attract_config(&[(variable, bad)]).unwrap_err();
            assert!(error.contains(variable), "{variable}");
        }
    }

    #[test]
    fn attract_order_accepts_known_names_in_any_case() {
        assert_eq!(attract_order(None), Ok(AttractOrder::Library));
        for (value, order) in [
            ("library", AttractOrder::Library),
            (" Alphabetical ", AttractOrder::Alphabetical),
            ("SHUFFLE", AttractOrder::Shuffle),
        ] {
            assert_eq!(attract_order(Some(value)), Ok(order), "{value:?}");
            assert_eq!(attract_order(Some(order.as_str())), Ok(order));
        }
        for value in ["", "random", "alpha", "chosen"] {
            let error = attract_order(Some(value)).unwrap_err();
            assert!(
                error.contains("library, alphabetical or shuffle"),
                "{value:?}"
            );
        }
    }

    #[test]
    fn attract_easing_accepts_css_keywords_in_any_case() {
        assert_eq!(attract_easing(None), Ok(AttractEasing::EaseOut));
        for (value, easing) in [
            ("ease", AttractEasing::Ease),
            ("ease-in", AttractEasing::EaseIn),
            ("ease-out", AttractEasing::EaseOut),
            (" Ease-In-Out ", AttractEasing::EaseInOut),
            ("LINEAR", AttractEasing::Linear),
        ] {
            assert_eq!(attract_easing(Some(value)), Ok(easing), "{value:?}");
            assert_eq!(attract_easing(Some(easing.as_str())), Ok(easing));
        }
        for value in [
            "",
            "ease_out",
            "cubic-bezier(0, 0, 1, 1)",
            "steps(4)",
            "bounce",
        ] {
            let error = attract_easing(Some(value)).unwrap_err();
            assert!(error.contains("ease-in-out or linear"), "{value:?}");
        }
    }

    #[test]
    fn attract_transition_length_accepts_bounded_milliseconds() {
        assert_eq!(attract_transition_ms(None), Ok(None));
        assert_eq!(attract_transition_ms(Some("100")), Ok(Some(100)));
        assert_eq!(attract_transition_ms(Some(" 900 ")), Ok(Some(900)));
        assert_eq!(attract_transition_ms(Some("3000")), Ok(Some(3000)));
        for value in ["0", "99", "3001", "-200", "0.5", "", "slow"] {
            let error = attract_transition_ms(Some(value)).unwrap_err();
            assert!(error.contains("100 to 3000"), "{value:?}");
        }
    }

    #[test]
    fn attract_transition_accepts_known_names_in_any_case() {
        assert_eq!(attract_transition(None), Ok(AttractTransition::Rise));
        assert_eq!(
            attract_transition(Some("rise")),
            Ok(AttractTransition::Rise)
        );
        assert_eq!(
            attract_transition(Some(" FADE ")),
            Ok(AttractTransition::Fade)
        );
        assert_eq!(attract_transition(Some("Cut")), Ok(AttractTransition::Cut));
        for value in ["", "none", "wipe", "fade-in"] {
            let error = attract_transition(Some(value)).unwrap_err();
            assert!(error.contains("rise, fade or cut"), "{value:?}");
        }
    }

    async fn v5_page(app: Router) -> String {
        let response = app
            .oneshot(
                Request::builder()
                    .uri("/client-v5")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        String::from_utf8(
            to_bytes(response.into_body(), 1024 * 1024)
                .await
                .unwrap()
                .to_vec(),
        )
        .unwrap()
    }

    #[tokio::test]
    async fn v5_page_carries_configured_attract_timings() {
        let inner = Router::new().route("/api/v1/{*path}", get(echo));
        let timings = AttractConfig {
            idle_seconds: 120,
            slide_seconds: 25,
            transition: AttractTransition::Fade,
            transition_ms: Some(1200),
            easing: AttractEasing::EaseInOut,
            order: AttractOrder::Alphabetical,
        };
        let configured = browser_router(
            inner.clone(),
            SECRET.into(),
            "192.168.20.0/24",
            ORIGIN,
            None,
            timings,
        )
        .unwrap();
        let text = v5_page(configured).await;
        assert!(text.contains(
            "data-client-generation=\"5\" data-attract-idle-seconds=\"120\" \
             data-attract-slide-seconds=\"25\" data-attract-transition=\"fade\" \
             data-attract-transition-ms=\"1200\" data-attract-easing=\"ease-in-out\" \
             data-attract-order=\"alphabetical\""
        ));

        let disabled = AttractConfig {
            idle_seconds: 0,
            ..AttractConfig::default()
        };
        let disabled = browser_router(
            inner,
            SECRET.into(),
            "192.168.20.0/24",
            ORIGIN,
            None,
            disabled,
        )
        .unwrap();
        assert!(
            v5_page(disabled)
                .await
                .contains("data-attract-idle-seconds=\"0\" data-attract-slide-seconds=\"10\"")
        );

        // V4 shares the page template but has no attract mode.
        let v4 = fixture()
            .oneshot(
                Request::builder()
                    .uri("/client-v4")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let v4 = to_bytes(v4.into_body(), 1024 * 1024).await.unwrap();
        let v4 = String::from_utf8_lossy(&v4);
        assert!(!v4.contains("data-attract-idle-seconds"));
        assert!(!v4.contains("data-attract-slide-seconds"));
        assert!(!v4.contains("data-attract-transition"));
        assert!(!v4.contains("data-attract-easing"));
        assert!(!v4.contains("data-attract-order"));
    }

    #[tokio::test]
    async fn default_browser_seats_use_default_attract_timings() {
        let text = v5_page(fixture()).await;
        assert!(text.contains(&format!(
            "data-attract-idle-seconds=\"{DEFAULT_ATTRACT_IDLE_SECONDS}\" \
             data-attract-slide-seconds=\"{DEFAULT_ATTRACT_SLIDE_SECONDS}\" \
             data-attract-transition=\"rise\" data-attract-transition-ms=\"\" \
             data-attract-easing=\"ease-out\" data-attract-order=\"library\""
        )));
    }

    #[tokio::test]
    async fn v2_assets_are_separate_and_never_embed_server_credentials() {
        let app = fixture();
        for path in [
            "/client-v2",
            "/client-v2/",
            "/client-v2/experience.js",
            "/client-v2/styles.css",
            "/client-v3",
            "/client-v3/",
            "/client-v3/experience.js",
            "/client-v3/styles.css",
            "/client-v4",
            "/client-v4/",
            "/client-v4/experience.js",
            "/client-v4/styles.css",
            "/client-v5",
            "/client-v5/",
            "/client-v5/experience.js",
            "/client-v5/styles.css",
            "/client-v5/app-logo.png",
        ] {
            let response = app
                .clone()
                .oneshot(Request::builder().uri(path).body(Body::empty()).unwrap())
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::OK);
            let limit = if path.ends_with(".png") { 10 * 1024 * 1024 } else { 1024 * 1024 };
            let bytes = to_bytes(response.into_body(), limit).await.unwrap();
            if path.ends_with(".png") {
                assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
                continue;
            }
            let text = String::from_utf8(bytes.to_vec()).unwrap();
            assert!(!text.contains(SECRET));
            if path == "/client-v5/styles.css" {
                assert!(text.matches("grid-template-columns: auto 1fr").count() >= 2);
                assert!(text.matches("grid-column: 1").count() >= 2);
                assert!(text.matches("width: 8.5rem").count() >= 2);
                assert!(text.matches("grid-template-columns: repeat(3").count() >= 3);
                assert!(text.matches(".touch-system button").count() >= 2);
                assert!(!text.contains("minmax(45%,1fr)"));
                assert!(text.contains("grid-template-rows: auto minmax(0,1fr) auto"));
            }
            if path.ends_with("v2") || path.ends_with("v2/") {
                assert!(text.contains("data-client-version=\"2\""));
                assert!(
                    text.find("/client-v2/experience.js").unwrap()
                        < text.find("/client/app.js").unwrap()
                );
            }
            if path.ends_with("v3") || path.ends_with("v3/") {
                assert!(text.contains("data-client-layout=\"grid\""));
                assert!(
                    text.find("/client-v2/experience.js").unwrap()
                        < text.find("/client-v3/experience.js").unwrap()
                );
                assert!(
                    text.find("/client-v3/experience.js").unwrap()
                        < text.find("/client/app.js").unwrap()
                );
            }
            if path.ends_with("v4") || path.ends_with("v4/") {
                assert!(text.contains("data-client-skin=\"minimal\""));
                assert!(
                    text.find("/client-v3/experience.js").unwrap()
                        < text.find("/client-v4/experience.js").unwrap()
                );
                assert!(
                    text.find("/client-v4/experience.js").unwrap()
                        < text.find("/client/app.js").unwrap()
                );
            }
            if path.ends_with("v5") || path.ends_with("v5/") {
                assert!(text.contains("data-client-version=\"2\""));
                assert!(text.contains("data-client-generation=\"5\""));
                assert!(
                    text.find("/client-v4/experience.js").unwrap()
                        < text.find("/client-v5/experience.js").unwrap()
                );
                assert!(
                    text.find("/client-v5/experience.js").unwrap()
                        < text.find("/client/app.js").unwrap()
                );
            }
        }
    }

    #[tokio::test]
    async fn play_page_is_standalone_and_loads_only_reviewed_scripts() {
        let app = fixture();
        for path in ["/play", "/play/"] {
            let response = app
                .clone()
                .oneshot(Request::builder().uri(path).body(Body::empty()).unwrap())
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::OK);
            assert_eq!(response.headers()["cache-control"], "no-store");
            assert_eq!(response.headers()["x-frame-options"], "DENY");
            let text = String::from_utf8(
                to_bytes(response.into_body(), 1024 * 1024)
                    .await
                    .unwrap()
                    .to_vec(),
            )
            .unwrap();
            assert!(!text.contains(SECRET));
            assert!(text.contains("data-client-version=\"2\""));
            assert!(text.contains("data-client-generation=\"6\""));
            let scripts: Vec<_> = text
                .match_indices("<script src=\"")
                .map(|(at, _)| text[at + 13..].split('"').next().unwrap())
                .collect();
            assert_eq!(
                scripts,
                [
                    "/client/carousel.js",
                    "/client-v2/experience.js",
                    "/play/app.js"
                ]
            );
            // No layering over the earlier clients' markup or scripts.
            assert!(!text.contains("/client/app.js"));
            assert!(!text.contains("client-v5/experience.js"));
        }
        for (path, kind, marker) in [
            (
                "/play/app.js",
                "text/javascript",
                "clientGeneration !== \"6\"",
            ),
            ("/play/styles.css", "text/css", ".chip.live"),
        ] {
            let response = app
                .clone()
                .oneshot(Request::builder().uri(path).body(Body::empty()).unwrap())
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::OK);
            assert!(
                response.headers()["content-type"]
                    .to_str()
                    .unwrap()
                    .starts_with(kind)
            );
            let text = String::from_utf8(
                to_bytes(response.into_body(), 1024 * 1024)
                    .await
                    .unwrap()
                    .to_vec(),
            )
            .unwrap();
            assert!(text.contains(marker), "{path}");
        }
        let response = app
            .oneshot(
                Request::builder()
                    .uri("/play/unknown")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn play_lab_mockups_load_only_reviewed_scripts() {
        let app = fixture();
        for (path, lab) in [
            ("/play/lab/floor", "floor"),
            ("/play/lab/spotlight", "spotlight"),
            ("/play/lab/arcade", "arcade"),
        ] {
            let response = app
                .clone()
                .oneshot(Request::builder().uri(path).body(Body::empty()).unwrap())
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::OK);
            assert_eq!(response.headers()["cache-control"], "no-store");
            assert_eq!(response.headers()["x-frame-options"], "DENY");
            let text = String::from_utf8(
                to_bytes(response.into_body(), 1024 * 1024)
                    .await
                    .unwrap()
                    .to_vec(),
            )
            .unwrap();
            assert!(!text.contains(SECRET));
            assert!(text.contains("data-client-version=\"2\""));
            assert!(text.contains(&format!("data-lab=\"{lab}\"")));
            let scripts: Vec<_> = text
                .match_indices("<script src=\"")
                .map(|(at, _)| text[at + 13..].split('"').next().unwrap())
                .collect();
            assert_eq!(
                scripts,
                [
                    "/client/carousel.js",
                    "/client-v2/experience.js",
                    "/play/lab/lab.js"
                ]
            );
        }
        for (path, kind, marker) in [
            ("/play/lab/lab.js", "text/javascript", "dataset.lab"),
            ("/play/lab/lab.css", "text/css", ".cabinet"),
        ] {
            let response = app
                .clone()
                .oneshot(Request::builder().uri(path).body(Body::empty()).unwrap())
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::OK);
            assert!(
                response.headers()["content-type"]
                    .to_str()
                    .unwrap()
                    .starts_with(kind)
            );
            let text = String::from_utf8(
                to_bytes(response.into_body(), 1024 * 1024)
                    .await
                    .unwrap()
                    .to_vec(),
            )
            .unwrap();
            assert!(text.contains(marker), "{path}");
        }
        for path in ["/play/lab", "/play/lab/", "/play/lab/unknown"] {
            let response = app
                .clone()
                .oneshot(Request::builder().uri(path).body(Body::empty()).unwrap())
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::NOT_FOUND, "{path}");
        }
    }

    #[tokio::test]
    async fn enrollment_fails_closed_for_network_host_origin_and_missing_opt_in() {
        for (ip, origin) in [
            ("192.168.10.9", ORIGIN),
            ("192.168.20.10", "http://evil.test"),
            ("192.168.20.10", "null"),
        ] {
            let mut req = request(Method::POST, "/client-v2/bootstrap", None, ip, origin);
            req.headers_mut()
                .insert("x-forwarded-for", "192.168.20.10".parse().unwrap());
            assert_eq!(
                fixture().oneshot(req).await.unwrap().status(),
                StatusCode::FORBIDDEN
            );
        }
        for header in ["host", "origin", "x-4play-client"] {
            let mut req = request(
                Method::POST,
                "/client-v2/bootstrap",
                None,
                "192.168.20.10",
                ORIGIN,
            );
            req.headers_mut().remove(header);
            assert_eq!(
                fixture().oneshot(req).await.unwrap().status(),
                StatusCode::FORBIDDEN
            );
        }
        let disabled = with_browser_seats(Router::new(), SECRET.into(), "", "").unwrap();
        assert_eq!(
            disabled
                .oneshot(request(
                    Method::POST,
                    "/client-v2/bootstrap",
                    None,
                    "192.168.20.10",
                    ORIGIN
                ))
                .await
                .unwrap()
                .status(),
            StatusCode::SERVICE_UNAVAILABLE
        );
    }

    #[tokio::test]
    async fn browser_cookies_can_read_but_not_change_attract_settings() {
        let app = fixture();
        let (cookie, _) = enroll(app.clone()).await;
        let read = app
            .clone()
            .oneshot(request(
                Method::GET,
                "/client-v2/api/attract",
                Some(&cookie),
                "192.168.20.10",
                ORIGIN,
            ))
            .await
            .unwrap();
        assert_eq!(read.status(), StatusCode::OK);
        for method in [Method::PUT, Method::POST, Method::DELETE] {
            let response = app
                .clone()
                .oneshot(request(
                    method.clone(),
                    "/client-v2/api/attract",
                    Some(&cookie),
                    "192.168.20.10",
                    ORIGIN,
                ))
                .await
                .unwrap();
            assert!(!response.status().is_success(), "{method}");
        }
    }

    #[tokio::test]
    async fn browser_cookies_cannot_mutate_admin_metadata_or_read_global_grants() {
        let app = fixture();
        let (cookie, _) = enroll(app.clone()).await;
        for (method, path) in [
            (Method::POST, "games/tmnt/metadata"),
            (Method::POST, "runtime-hosts/reference-linux/heartbeat"),
            (Method::GET, "sessions"),
            (Method::GET, "admin/game-imports"),
            (Method::POST, "sessions/cleanup-stale"),
            (Method::GET, "admin/metadata-providers/thegamesdb/search"),
            (Method::GET, "games?token=x"),
            (Method::POST, "experimental/webrtc/test-pattern/offer"),
        ] {
            let response = app
                .clone()
                .oneshot(request(
                    method,
                    &format!("/client-v2/api/{path}"),
                    Some(&cookie),
                    "192.168.20.10",
                    ORIGIN,
                ))
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::FORBIDDEN, "{path}");
        }
        let mut tampered = cookie.clone();
        tampered.push('a');
        let response = app
            .oneshot(request(
                Method::GET,
                "/client-v2/api/games",
                Some(&tampered),
                "192.168.20.10",
                ORIGIN,
            ))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        // Original APIs still require bearer authentication, not a V2 cookie.
        let original = crate::app().await.unwrap();
        assert_eq!(
            original
                .oneshot(request(
                    Method::GET,
                    "/api/v1/games",
                    Some(&cookie),
                    "192.168.20.10",
                    ORIGIN
                ))
                .await
                .unwrap()
                .status(),
            StatusCode::UNAUTHORIZED
        );
    }

    #[tokio::test]
    async fn real_session_ownership_is_isolated_between_automatic_seats() {
        let mut state = crate::AppState::in_memory(crate::DEFAULT_OFFLINE_AFTER)
            .await
            .unwrap();
        state.seat_api_token = SECRET.into();
        let inner = crate::app_with_state(state);
        for (path, value) in [
            (
                "/api/v1/runtime-hosts/linux",
                json!({"display_name":"Linux", "agent_version":"test", "capabilities":{
                "data_plane_address":"192.168.20.68", "operating_system":"linux", "architecture":"x86_64",
                "logical_cpu_count":4, "memory_bytes":1000000, "encoder_names":["libx264"], "emulator_adapters":["mame"]}}),
            ),
            (
                "/api/v1/runtime-hosts/linux/catalog",
                json!({"games":[{"id":"tmnt", "display_name":"TMNT", "rom_name":"tmnt", "profile":{
                "width":320,"height":224,"refresh_hz":60.0,"rotation_degrees":0,"max_players":4,"buttons_per_player":2,"supports_save_state":true}}]}),
            ),
        ] {
            let response = inner
                .clone()
                .oneshot(
                    Request::builder()
                        .method(Method::PUT)
                        .uri(path)
                        .header("authorization", format!("Bearer {SECRET}"))
                        .header("content-type", "application/json")
                        .body(Body::from(value.to_string()))
                        .unwrap(),
                )
                .await
                .unwrap();
            assert!(
                response.status().is_success(),
                "{path}: {}",
                body(response).await
            );
        }
        let app =
            with_browser_seats(inner.clone(), SECRET.into(), "192.168.20.0/24", ORIGIN).unwrap();
        let (cookie1, seat1) = enroll(app.clone()).await;
        let (cookie2, seat2) = enroll(app.clone()).await;
        let response = app
            .clone()
            .oneshot(request(
                Method::POST,
                "/client-v2/api/sessions",
                Some(&cookie1),
                "192.168.20.10",
                ORIGIN,
            ))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::CREATED);
        let session = body(response).await;
        assert_eq!(session["seat_id"], seat1);
        assert_eq!(session["destination_address"], "192.168.20.10");
        assert!(session["connection_grant"]["token"].is_null());
        let id = session["id"].as_str().unwrap();
        for state in ["starting", "ready", "active"] {
            let response = inner
                .clone()
                .oneshot(
                    Request::builder()
                        .method(Method::PUT)
                        .uri(format!("/api/v1/runtime-hosts/linux/sessions/{id}/state"))
                        .header("authorization", format!("Bearer {SECRET}"))
                        .header("content-type", "application/json")
                        .body(Body::from(json!({"state":state}).to_string()))
                        .unwrap(),
                )
                .await
                .unwrap();
            assert!(
                response.status().is_success(),
                "state transition: {}",
                body(response).await
            );
        }
        let path = format!("/client-v2/api/sessions/{id}");
        for (cookie, expected) in [
            (&cookie1, StatusCode::OK),
            (&cookie2, StatusCode::FORBIDDEN),
        ] {
            assert_eq!(
                app.clone()
                    .oneshot(request(
                        Method::GET,
                        &path,
                        Some(cookie),
                        "192.168.20.10",
                        ORIGIN
                    ))
                    .await
                    .unwrap()
                    .status(),
                expected
            );
        }
        assert_eq!(
            app.clone()
                .oneshot(request(
                    Method::POST,
                    &format!("{path}/stop"),
                    Some(&cookie2),
                    "192.168.20.10",
                    ORIGIN
                ))
                .await
                .unwrap()
                .status(),
            StatusCode::FORBIDDEN
        );
        let response = app
            .clone()
            .oneshot(request(
                Method::POST,
                &format!("{path}/player-slots/2/reserve"),
                Some(&cookie2),
                "192.168.20.10",
                ORIGIN,
            ))
            .await
            .unwrap();
        assert!(response.status().is_success());
        let joined = body(response).await;
        assert_eq!(joined["player_slots"][1]["seat_id"], seat2);
        assert!(joined["connection_grant"]["token"].is_null());
        // Seat 1 cannot use body seat_id spoofing to release seat 2's reservation.
        let response = app
            .clone()
            .oneshot(request(
                Method::POST,
                &format!("{path}/player-slots/2/release"),
                Some(&cookie1),
                "192.168.20.10",
                ORIGIN,
            ))
            .await
            .unwrap();
        assert!(!response.status().is_success());
    }

    #[test]
    fn cookies_expire_reject_forgery_and_keys_rotate() {
        let state = Seats {
            app: Router::new(),
            secret: Arc::new(SECRET.into()),
            networks: vec![],
            origins: vec![],
            wan: None,
            attract: AttractConfig::default(),
        };
        let id = Uuid::new_v4();
        let issued = state.issue(id, 100, true);
        assert!(issued.ends_with("; Secure"));
        let mut headers = HeaderMap::new();
        headers.insert("cookie", issued.parse().unwrap());
        assert_eq!(state.identity(&headers, 101), Some(id));
        assert_eq!(state.identity(&headers, 100 + TTL_MS), None);
        let changed = Seats {
            secret: Arc::new("different-key".into()),
            ..state.clone()
        };
        assert_eq!(changed.identity(&headers, 101), None);
        assert!(with_browser_seats(Router::new(), SECRET.into(), "bad-cidr", ORIGIN).is_err());
        assert!(
            with_browser_seats(
                Router::new(),
                SECRET.into(),
                "192.168.0.0/16",
                "http://server/path"
            )
            .is_err()
        );
    }
}
