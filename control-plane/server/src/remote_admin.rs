//! Remote administration through the protected WAN edge.
//!
//! The TLS edge marks every request it forwards to the raw `/api/v1` surface
//! with its edge headers. Such a request must present the dedicated Admin API
//! token (`FOURPLAY_ADMIN_API_TOKEN`): the seat and runtime-host tokens are
//! refused there, so a leaked seat credential or a compromised runtime host
//! cannot administer the arcade from the internet. Without an Admin token,
//! remote administration is disabled.
//!
//! A validated request continues with the server's own seat token, because the
//! inner handlers authorize that token, and with the edge markers removed.
//! Requests without an edge marker (LAN Admin, seats, runtime hosts) are
//! unchanged. A marker can only make authorization stricter, so a LAN client
//! gains nothing by forging one.

use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{Request, State},
    http::{HeaderValue, StatusCode, header::AUTHORIZATION},
    middleware::{self, Next},
    response::{IntoResponse, Response},
};
use serde_json::json;

/// Headers the protected edge always sets on its proxied API requests.
const EDGE_MARKERS: [&str; 2] = ["x-4play-edge-key", "x-4play-client-ip"];
const MIN_ADMIN_TOKEN_LEN: usize = 16;

#[derive(Clone)]
struct RemoteAdmin {
    admin_token: Option<Arc<str>>,
    seat_authorization: HeaderValue,
}

/// Wraps the complete application. Call it last, after every other router
/// layer, so the gate sees every merged `/api/v1` route.
pub fn with_remote_admin(
    app: Router,
    seat_api_token: &str,
    admin_api_token: Option<String>,
) -> Result<Router, String> {
    if let Some(token) = admin_api_token.as_deref() {
        if token.len() < MIN_ADMIN_TOKEN_LEN {
            return Err(format!(
                "FOURPLAY_ADMIN_API_TOKEN must contain at least {MIN_ADMIN_TOKEN_LEN} characters"
            ));
        }
        if token == seat_api_token {
            return Err("FOURPLAY_ADMIN_API_TOKEN must differ from the seat API token".into());
        }
    }
    let mut seat_authorization = HeaderValue::from_str(&format!("Bearer {seat_api_token}"))
        .map_err(|_| "seat API token is not a valid header value".to_owned())?;
    seat_authorization.set_sensitive(true);
    let state = RemoteAdmin {
        admin_token: admin_api_token.map(Arc::from),
        seat_authorization,
    };
    Ok(app.layer(middleware::from_fn_with_state(state, gate)))
}

async fn gate(State(state): State<RemoteAdmin>, mut request: Request, next: Next) -> Response {
    let path = request.uri().path();
    let api = path == "/api/v1" || path.starts_with("/api/v1/");
    let remote = EDGE_MARKERS
        .iter()
        .any(|name| request.headers().contains_key(*name));
    if !api || !remote {
        return next.run(request).await;
    }
    let presented = request
        .headers()
        .get(AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "));
    let authorized = match (state.admin_token.as_deref(), presented) {
        (Some(expected), Some(candidate)) => crate::constant_time_equal(candidate, expected),
        _ => false,
    };
    if !authorized {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({
                "code": "authentication_required",
                "message": "remote administration requires the Admin API token",
            })),
        )
            .into_response();
    }
    let headers = request.headers_mut();
    for name in EDGE_MARKERS {
        headers.remove(name);
    }
    headers.insert(AUTHORIZATION, state.seat_authorization.clone());
    next.run(request).await
}

#[cfg(test)]
mod tests {
    use super::with_remote_admin;
    use axum::{
        Router,
        body::{Body, to_bytes},
        http::{HeaderMap, Request, StatusCode},
        routing::get,
    };
    use serde_json::{Value, json};
    use tower::ServiceExt;

    const SEAT: &str = "test-seat-token";
    const HOST: &str = "test-runtime-host-token";
    const ADMIN: &str = "test-admin-token-0123456789";

    async fn send(app: &Router, path: &str, headers: &[(&str, &str)]) -> (StatusCode, Value) {
        let mut request = Request::builder().uri(path);
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let response = app
            .clone()
            .oneshot(request.body(Body::empty()).unwrap())
            .await
            .unwrap();
        let status = response.status();
        let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    async fn gated(admin: Option<&str>) -> Router {
        with_remote_admin(crate::app().await.unwrap(), SEAT, admin.map(str::to_owned)).unwrap()
    }

    fn bearer(token: &str) -> String {
        format!("Bearer {token}")
    }

    #[tokio::test]
    async fn lan_requests_keep_existing_seat_and_host_authorization() {
        let app = gated(Some(ADMIN)).await;
        for token in [SEAT, HOST] {
            let (status, _) =
                send(&app, "/api/v1/games", &[("authorization", &bearer(token))]).await;
            assert_eq!(status, StatusCode::OK);
        }
        // The Admin token is a remote credential only.
        let (status, _) = send(&app, "/api/v1/games", &[("authorization", &bearer(ADMIN))]).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn edge_requests_require_the_admin_token_on_every_marker() {
        let app = gated(Some(ADMIN)).await;
        for marker in [
            ("x-4play-edge-key", "edge"),
            ("x-4play-client-ip", "198.51.100.7"),
        ] {
            for token in [None, Some(SEAT), Some(HOST), Some("not-the-admin-token")] {
                let auth = token.map(bearer);
                let mut headers = vec![marker];
                if let Some(auth) = auth.as_deref() {
                    headers.push(("authorization", auth));
                }
                let (status, body) = send(&app, "/api/v1/games", &headers).await;
                assert_eq!(status, StatusCode::UNAUTHORIZED, "{marker:?} {token:?}");
                assert_eq!(body["code"], "authentication_required");
            }
            let (status, _) = send(
                &app,
                "/api/v1/games",
                &[marker, ("authorization", &bearer(ADMIN))],
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{marker:?}");
        }
    }

    #[tokio::test]
    async fn remote_administration_is_disabled_without_an_admin_token() {
        let app = gated(None).await;
        for token in [SEAT, HOST, ADMIN] {
            let (status, _) = send(
                &app,
                "/api/v1/games",
                &[
                    ("x-4play-edge-key", "edge"),
                    ("authorization", &bearer(token)),
                ],
            )
            .await;
            assert_eq!(status, StatusCode::UNAUTHORIZED);
        }
    }

    #[tokio::test]
    async fn edge_requests_outside_the_raw_api_are_untouched() {
        let app = gated(None).await;
        let (status, _) = send(&app, "/health", &[("x-4play-edge-key", "edge")]).await;
        assert_eq!(status, StatusCode::OK);
        let (status, _) = send(&app, "/admin", &[("x-4play-edge-key", "edge")]).await;
        assert_eq!(status, StatusCode::OK);
    }

    #[tokio::test]
    async fn validated_requests_continue_with_the_seat_token_and_no_edge_markers() {
        let probe = Router::new().route(
            "/api/v1/probe",
            get(|headers: HeaderMap| async move {
                let header = |name: &str| headers.get(name).map(|v| v.to_str().unwrap().to_owned());
                axum::Json(json!({
                    "authorization": header("authorization"),
                    "edge_key": header("x-4play-edge-key"),
                    "client_ip": header("x-4play-client-ip"),
                }))
            }),
        );
        let app = with_remote_admin(probe, SEAT, Some(ADMIN.to_owned())).unwrap();
        let (status, seen) = send(
            &app,
            "/api/v1/probe",
            &[
                ("x-4play-edge-key", "edge"),
                ("x-4play-client-ip", "198.51.100.7"),
                ("authorization", &bearer(ADMIN)),
            ],
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(seen["authorization"], bearer(SEAT));
        assert!(seen["edge_key"].is_null());
        assert!(seen["client_ip"].is_null());
    }

    #[tokio::test]
    async fn rejects_weak_or_reused_admin_tokens() {
        let app = || async { crate::app().await.unwrap() };
        assert!(with_remote_admin(app().await, SEAT, Some("short".into())).is_err());
        assert!(with_remote_admin(app().await, SEAT, Some(SEAT.into())).is_err());
    }
}
