//! The tools' own pages, reached through labdeck's port.
//!
//! A tool (a review server, Sunlight) answers only under its own port and uses absolute
//! addresses, so it cannot live under a path of labdeck. It is given a name of its own
//! instead: `p<port>.labdeck.localhost:<labdeck's port>`. Every `*.localhost` name is this
//! machine, so the device needs only labdeck's port forwarded, and each tool keeps an origin
//! apart from labdeck's and from the other tools'. The app is opened as `labdeck.localhost`
//! for this: a browser sends a frame its cookie only when frame and page are the same site,
//! and `labdeck.localhost` with its subdomains is one site while `localhost` and
//! `p<port>.localhost` are two.
//!
//! The relay has its own cookie, handed out for a one-time ticket that only a signed-in
//! device can ask for. The tools themselves have no sign-in.

use std::collections::HashMap;
use std::sync::Mutex;

use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::header::{CACHE_CONTROL, COOKIE, HOST, LOCATION, ORIGIN, REFERER, SET_COOKIE, UPGRADE};
use axum::http::{HeaderValue, StatusCode, Uri};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use hyper_util::client::legacy::connect::HttpConnector;
use hyper_util::client::legacy::Client;
use hyper_util::rt::{TokioExecutor, TokioIo};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::app::AppState;
use crate::auth::{self, Authed};
use crate::error::{ApiError, Body as JsonBody};
use crate::reviews;

const COOKIE_NAME: &str = "labdeck_relay";
/// How long a ticket may wait to be used, in seconds.
const TICKET_KEPT: i64 = 60;
/// How long the list of running tools is trusted, in seconds.
const PORTS_KEPT: i64 = 5;

struct Pass {
    port: u16,
    device: i64,
    /// For a ticket, when it stops being valid.
    until: i64,
}

pub struct Relay {
    tickets: Mutex<HashMap<String, Pass>>,
    sessions: Mutex<HashMap<String, Pass>>,
    /// When the running tools were last looked up, and their ports.
    ports: Mutex<Option<(i64, Vec<u16>)>>,
    client: Client<HttpConnector, Body>,
}

impl Default for Relay {
    fn default() -> Self {
        Relay {
            tickets: Mutex::default(),
            sessions: Mutex::default(),
            ports: Mutex::default(),
            client: Client::builder(TokioExecutor::new()).build_http(),
        }
    }
}

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/relay/ticket", post(ticket))
}

async fn running(state: &AppState) -> Vec<u16> {
    let (config, tools) = (state.config.clone(), state.tools.clone());
    let found = tokio::task::spawn_blocking(move || reviews::find(&config, &tools)).await.unwrap_or_default();
    found.into_iter().map(|(_, port)| port).collect()
}

/// Whether a tool of the user's listens on the port, asked at most every few seconds.
async fn is_tool(state: &AppState, port: u16) -> bool {
    let now = state.clock.now();
    {
        let kept = state.relay.ports.lock().unwrap();
        if let Some((_, ports)) = kept.as_ref().filter(|(at, _)| now - at < PORTS_KEPT) {
            return ports.contains(&port);
        }
    }
    let ports = running(state).await;
    let listed = ports.contains(&port);
    *state.relay.ports.lock().unwrap() = Some((now, ports));
    listed
}

#[derive(Deserialize)]
struct Wanted {
    port: u16,
}

/// A one-time pass that lets this device open one tool through the relay.
async fn ticket(State(state): State<AppState>, Authed(device): Authed, JsonBody(wanted): JsonBody<Wanted>) -> Result<Json<Value>, ApiError> {
    if !running(&state).await.contains(&wanted.port) {
        return Err(ApiError::not_found("이 포트에는 돌고 있는 도구가 없습니다."));
    }
    let now = state.clock.now();
    let ticket = auth::new_token();
    let mut tickets = state.relay.tickets.lock().unwrap();
    tickets.retain(|_, pass| pass.until > now);
    tickets.insert(ticket.clone(), Pass { port: wanted.port, device: device.id, until: now + TICKET_KEPT });
    Ok(Json(json!({"ticket": ticket})))
}

/// The tool's port, if the request came under a relay name of this server.
fn tool_port(host: Option<&str>, own: u16) -> Option<u16> {
    let digits = host?.strip_suffix(&format!(".labdeck.localhost:{own}"))?.strip_prefix('p')?;
    (!digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())).then(|| digits.parse().ok())?
}

fn refused(status: StatusCode, text: &'static str) -> Response {
    (status, [(CACHE_CONTROL, "no-store")], text).into_response()
}

fn query<'a>(uri: &'a Uri, name: &str) -> Option<std::borrow::Cow<'a, str>> {
    uri.query()?.split('&').find_map(|pair| {
        let (key, value) = pair.split_once('=')?;
        (key == name).then(|| percent(value))
    })
}

fn percent(text: &str) -> std::borrow::Cow<'_, str> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = (bytes[i] == b'%').then(|| text.get(i + 1..i + 3).and_then(|pair| u8::from_str_radix(pair, 16).ok())).flatten();
        match hex {
            Some(byte) => {
                out.push(byte);
                i += 3;
            }
            None => {
                out.push(if bytes[i] == b'+' { b' ' } else { bytes[i] });
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned().into()
}

fn relay_cookie(request: &Request) -> Option<&str> {
    request.headers().get_all(COOKIE).iter().filter_map(|v| v.to_str().ok()).flat_map(|v| v.split(';')).find_map(|pair| {
        let (name, value) = pair.trim().split_once('=')?;
        (name == COOKIE_NAME).then_some(value)
    })
}

/// Requests under a relay name are answered here; everything else goes on to the app.
pub async fn route(State(state): State<AppState>, request: Request, next: Next) -> Response {
    let host = request.headers().get(HOST).and_then(|v| v.to_str().ok()).map(str::to_string);
    match tool_port(host.as_deref(), state.config.port) {
        Some(port) => serve(state, port, host.unwrap_or_default(), request).await,
        None => next.run(request).await,
    }
}

async fn serve(state: AppState, port: u16, host: String, request: Request) -> Response {
    let path = request.uri().path();
    if path == "/__labdeck/ping" {
        return refused(StatusCode::NO_CONTENT, "");
    }
    if path == "/__labdeck/enter" {
        return enter(&state, port, request.uri());
    }
    // A page of another site must not act through the relay, cookie or not.
    let origin = request.headers().get(ORIGIN).and_then(|v| v.to_str().ok());
    if origin.is_some_and(|origin| origin != format!("http://{host}")) {
        return refused(StatusCode::FORBIDDEN, "forbidden");
    }
    let device = relay_cookie(&request).and_then(|token| {
        let sessions = state.relay.sessions.lock().unwrap();
        sessions.get(token).filter(|pass| pass.port == port).map(|pass| pass.device)
    });
    if !device.is_some_and(|device| auth::device_signed_in(&state, device)) {
        return refused(StatusCode::UNAUTHORIZED, "labdeck에서 다시 열어 주세요.");
    }
    if !is_tool(&state, port).await {
        return refused(StatusCode::NOT_FOUND, "이 포트에는 돌고 있는 도구가 없습니다.");
    }
    forward(&state, port, &host, request).await
}

/// Trades a ticket for the relay cookie and goes on to the tool's page.
fn enter(state: &AppState, port: u16, uri: &Uri) -> Response {
    let now = state.clock.now();
    let pass = query(uri, "ticket").and_then(|ticket| {
        let mut tickets = state.relay.tickets.lock().unwrap();
        // Looked at before it is taken, so trying it under another name does not use it up.
        tickets.get(ticket.as_ref()).is_some_and(|pass| pass.port == port && pass.until > now).then(|| tickets.remove(ticket.as_ref())).flatten()
    });
    let Some(pass) = pass else { return refused(StatusCode::UNAUTHORIZED, "labdeck에서 다시 열어 주세요.") };
    // Only an address on this tool: one slash, then anything but a second slash or backslash.
    let to = query(uri, "to").filter(|to| to.starts_with('/') && !to[1..].starts_with(['/', '\\']) && !to.contains(['\r', '\n'])).map_or("/".to_string(), |to| to.into_owned());
    let token = auth::new_token();
    let mut sessions = state.relay.sessions.lock().unwrap();
    sessions.retain(|_, known| auth::device_signed_in(state, known.device));
    sessions.insert(token.clone(), pass);
    drop(sessions);
    let cookie = format!("{COOKIE_NAME}={token}; Path=/; HttpOnly; SameSite=Lax");
    match (HeaderValue::from_str(&to), HeaderValue::from_str(&cookie)) {
        (Ok(to), Ok(cookie)) => (StatusCode::SEE_OTHER, [(LOCATION, to), (SET_COOKIE, cookie), (CACHE_CONTROL, HeaderValue::from_static("no-store"))]).into_response(),
        _ => refused(StatusCode::BAD_REQUEST, "bad request"),
    }
}

/// Passes the request to the tool as if it had come to the tool's own port from the
/// tool's own page, and passes the answer back as it is.
async fn forward(state: &AppState, port: u16, host: &str, mut request: Request) -> Response {
    let own = format!("http://{host}");
    let theirs = format!("http://localhost:{port}");
    let target = format!("http://127.0.0.1:{port}{}", request.uri().path_and_query().map_or("/", |path| path.as_str()));
    let Ok(uri) = target.parse::<Uri>() else { return refused(StatusCode::BAD_REQUEST, "bad request") };
    *request.uri_mut() = uri;

    let cookies: Vec<String> = request
        .headers()
        .get_all(COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .map(str::trim)
        .filter(|pair| !pair.is_empty() && !pair.starts_with("labdeck_"))
        .map(str::to_string)
        .collect();
    let referer = request.headers().get(REFERER).and_then(|v| v.to_str().ok()).map(|referer| referer.replacen(&own, &theirs, 1));
    let headers = request.headers_mut();
    headers.remove(COOKIE);
    if let Ok(cookies) = HeaderValue::from_str(&cookies.join("; ")) {
        if !cookies.is_empty() {
            headers.insert(COOKIE, cookies);
        }
    }
    if let Ok(host) = HeaderValue::from_str(&format!("localhost:{port}")) {
        headers.insert(HOST, host);
    }
    if headers.contains_key(ORIGIN) {
        if let Ok(origin) = HeaderValue::from_str(&theirs) {
            headers.insert(ORIGIN, origin);
        }
    }
    if let Some(Ok(referer)) = referer.map(|referer| HeaderValue::from_str(&referer)) {
        headers.insert(REFERER, referer);
    }

    // A WebSocket: once the tool agrees, the two connections are joined byte for byte.
    let ours = request.headers().contains_key(UPGRADE).then(|| hyper::upgrade::on(&mut request));
    let Ok(mut response) = state.relay.client.request(request).await else {
        return refused(StatusCode::BAD_GATEWAY, "도구가 답하지 않습니다.");
    };
    if let (Some(ours), StatusCode::SWITCHING_PROTOCOLS) = (ours, response.status()) {
        let theirs = hyper::upgrade::on(&mut response);
        tokio::spawn(async move {
            if let (Ok(ours), Ok(theirs)) = tokio::join!(ours, theirs) {
                let _ = tokio::io::copy_bidirectional(&mut TokioIo::new(ours), &mut TokioIo::new(theirs)).await;
            }
        });
    }
    response.map(Body::new)
}
