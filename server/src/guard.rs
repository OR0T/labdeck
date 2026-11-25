//! Rejects requests that did not come from this machine's own page.
//!
//! The server listens on loopback, so the remaining risks are a page on
//! another site making the browser call us (checked through Origin) and DNS
//! rebinding (checked through Host).

use axum::extract::{Request, State};
use axum::http::header::{HOST, ORIGIN, UPGRADE};
use axum::http::{HeaderValue, Method, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

use crate::app::AppState;
use crate::error::ApiError;

const CSP: &str = "default-src 'self'; style-src 'self' 'unsafe-inline'; \
connect-src 'self' ws://localhost:* ws://127.0.0.1:* http://localhost:* http://127.0.0.1:* http://*.localhost:*; \
frame-src 'self' http://localhost:* http://127.0.0.1:* http://*.localhost:*; img-src 'self' data: blob:; font-src 'self' data:; \
frame-ancestors 'none'";

fn forbidden() -> Response {
    ApiError::new(StatusCode::FORBIDDEN, "forbidden", "이 주소로는 접속할 수 없습니다.").into_response()
}

pub async fn check(State(state): State<AppState>, request: Request, next: Next) -> Response {
    let port = state.config.port;
    // `labdeck.localhost` is this machine too; under it the tools the relay names
    // (`p<port>-<pass>.labdeck.localhost`) are the same site as the app, so they open in a frame.
    let hosts = [format!("localhost:{port}"), format!("127.0.0.1:{port}"), format!("labdeck.localhost:{port}")];
    let host = request.headers().get(HOST).and_then(|v| v.to_str().ok());
    if !host.is_some_and(|h| hosts.iter().any(|allowed| allowed == h)) {
        return forbidden();
    }

    let changes_state = !matches!(*request.method(), Method::GET | Method::HEAD | Method::OPTIONS);
    let upgrade = request.headers().contains_key(UPGRADE);
    if changes_state || upgrade {
        // Browsers always send Origin on these; a missing one is a local tool such as curl.
        if let Some(origin) = request.headers().get(ORIGIN) {
            let ok = origin
                .to_str()
                .ok()
                .and_then(|o| o.strip_prefix("http://"))
                .is_some_and(|o| hosts.iter().any(|allowed| allowed == o));
            if !ok {
                return forbidden();
            }
        }
    }

    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    // File contents bring a stricter policy of their own.
    if !headers.contains_key("content-security-policy") {
        headers.insert("content-security-policy", HeaderValue::from_static(CSP));
    }
    headers.insert("x-content-type-options", HeaderValue::from_static("nosniff"));
    headers.insert("referrer-policy", HeaderValue::from_static("no-referrer"));
    response
}
