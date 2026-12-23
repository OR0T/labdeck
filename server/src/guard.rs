//! Rejects requests that did not come from this machine's own page.
//!
//! The server listens on loopback, so the remaining risks are a page on
//! another site making the browser call us (checked through Origin) and DNS
//! rebinding (checked through Host). With `public_host` set, a tunnel that ends on this machine
//! brings requests under that one name as well; they are held to it and to https.

use axum::extract::{Request, State};
use axum::http::header::{HOST, ORIGIN, UPGRADE};
use axum::http::{HeaderValue, Method, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

use crate::app::AppState;
use crate::error::ApiError;

// `blob:` in frame-src: a tool in a frame saves a file it made by opening a blob: address of its
// own, and Safari holds that download to this policy as a load of the frame.
const CSP: &str = "default-src 'self'; style-src 'self' 'unsafe-inline'; \
connect-src 'self' ws://localhost:* ws://127.0.0.1:* http://localhost:* http://127.0.0.1:* http://*.localhost:*; \
frame-src 'self' blob: http://localhost:* http://127.0.0.1:* http://*.localhost:*; img-src 'self' data: blob:; font-src 'self' data:; \
frame-ancestors 'none'";

/// Outside there is the page itself, and a tool in a frame at the port or under the tunnel it is given.
fn outside_csp(name: &str, tools: &[String]) -> String {
    let tools = if tools.is_empty() { "https://*.trycloudflare.com".to_string() } else { tools.join(" ") };
    format!(
        "default-src 'self'; style-src 'self' 'unsafe-inline'; connect-src 'self' wss://{name}; \
frame-src 'self' blob: {tools}; img-src 'self' data: blob:; font-src 'self' data:; frame-ancestors 'none'"
    )
}

/// Whether the request came in under the name the server has outside, through the tunnel.
pub fn outside(state: &AppState, headers: &axum::http::HeaderMap) -> bool {
    name(state, headers).is_some()
}

/// That name, if the request came under it: the one set for good, or the one a tunnel
/// started from the settings was given.
fn name(state: &AppState, headers: &axum::http::HeaderMap) -> Option<String> {
    let host = headers.get(HOST).and_then(|v| v.to_str().ok())?;
    let known = state.config.public_host.clone().or_else(|| state.outside.name())?;
    (known == host).then_some(known)
}

fn forbidden() -> Response {
    ApiError::new(StatusCode::FORBIDDEN, "forbidden", "이 주소로는 접속할 수 없습니다.").into_response()
}

pub async fn check(State(state): State<AppState>, request: Request, next: Next) -> Response {
    let port = state.config.port;
    // `labdeck.localhost` is this machine too; under it the tools the relay names
    // (`p<port>-<pass>.labdeck.localhost`) are the same site as the app, so they open in a frame.
    let hosts = [format!("localhost:{port}"), format!("127.0.0.1:{port}"), format!("labdeck.localhost:{port}")];
    let host = request.headers().get(HOST).and_then(|v| v.to_str().ok());
    // The tunnel hands on the name that was asked for, and outside it is always https.
    let public = name(&state, request.headers());
    let public = public.as_deref();
    if public.is_none() && !host.is_some_and(|h| hosts.iter().any(|allowed| allowed == h)) {
        return forbidden();
    }

    let changes_state = !matches!(*request.method(), Method::GET | Method::HEAD | Method::OPTIONS);
    let upgrade = request.headers().contains_key(UPGRADE);
    if changes_state || upgrade {
        // Browsers always send Origin on these; a missing one is a local tool such as curl.
        if let Some(origin) = request.headers().get(ORIGIN) {
            let origin = origin.to_str().ok();
            let ok = match public {
                Some(name) => origin.and_then(|o| o.strip_prefix("https://")) == Some(name),
                None => origin.and_then(|o| o.strip_prefix("http://")).is_some_and(|o| hosts.iter().any(|allowed| allowed == o)),
            };
            if !ok {
                return forbidden();
            }
        }
    }

    let public = public.map(str::to_string);
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    // File contents bring a stricter policy of their own.
    if !headers.contains_key("content-security-policy") {
        let policy = public.as_deref().and_then(|name| HeaderValue::from_str(&outside_csp(name, &crate::ports::origins(&state.config))).ok());
        headers.insert("content-security-policy", policy.unwrap_or(HeaderValue::from_static(CSP)));
    }
    if public.is_some() {
        headers.insert("strict-transport-security", HeaderValue::from_static("max-age=31536000"));
    }
    headers.insert("x-content-type-options", HeaderValue::from_static("nosniff"));
    headers.insert("referrer-policy", HeaderValue::from_static("no-referrer"));
    response
}
