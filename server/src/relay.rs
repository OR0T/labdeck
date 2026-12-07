//! The tools' own pages, reached through labdeck's port.
//!
//! A tool (a review server, Sunlight) answers only under its own port and uses absolute
//! addresses, so it cannot live under a path of labdeck. It is given a name of its own
//! instead: `p<port>-<pass>.labdeck.localhost:<labdeck's port>`. Every `*.localhost` name is
//! this machine, so the device needs only labdeck's port forwarded, and each tool keeps an
//! origin apart from labdeck's and from the other tools'.
//!
//! The pass in the name is what lets a request through; there is no cookie. A browser does
//! not always send a frame its cookies (Safari did not), while the name is part of every
//! address the tool's page asks for. The pass is made from the device's sign-in and the port,
//! so it stays the same while the device is signed in (what the tool keeps in the browser
//! under that origin is kept) and ends with the sign-in. The tools themselves have no sign-in.

use std::collections::HashMap;
use std::sync::Mutex;

use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::header::{ACCEPT, ACCEPT_ENCODING, CACHE_CONTROL, CONTENT_ENCODING, CONTENT_LENGTH, CONTENT_TYPE, COOKIE, HOST, IF_MODIFIED_SINCE, IF_NONE_MATCH, ORIGIN, REFERER, REFERRER_POLICY, SET_COOKIE, TRANSFER_ENCODING, UPGRADE};
use axum::http::{HeaderValue, Method, StatusCode, Uri};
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
use crate::tools::{Ink, Tool};
use crate::{api, assets, papers, reviews};

/// Hex characters of a pass.
const PASS_LEN: usize = 32;
/// How long the list of running tools is trusted, in seconds.
const PORTS_KEPT: i64 = 5;
/// How long a tool may take to begin its answer.
const ANSWER_WAIT: std::time::Duration = std::time::Duration::from_secs(120);
/// How often a joined WebSocket asks whether its device is still signed in.
const SOCKET_CHECK: std::time::Duration = std::time::Duration::from_secs(60);
/// The largest page the ink script is added to, and the largest notes taken.
const PAGE_LIMIT: usize = 4 * 1024 * 1024;
const NOTES_LIMIT: usize = 16 * 1024 * 1024;
/// What is added to a page of a tool that takes handwriting.
const INK_SCRIPT: &[u8] = br#"<script type="module" src="/__labdeck/ink.js"></script>"#;

/// When the running tools were looked up, and which tool listens on which port.
type Ports = Option<(i64, Vec<(usize, u16)>)>;

pub struct Relay {
    /// Passes seen so far: pass and port to the device they were made for.
    names: Mutex<HashMap<(String, u16), i64>>,
    ports: Mutex<Ports>,
    /// For a tool with a sign-in: the host name its pages are served under, by port, and when
    /// it was asked. It changes whenever the tool starts again.
    sites: Mutex<HashMap<u16, (String, i64)>>,
    client: Client<HttpConnector, Body>,
}

impl Default for Relay {
    fn default() -> Self {
        Relay {
            names: Mutex::default(),
            ports: Mutex::default(),
            sites: Mutex::default(),
            client: Client::builder(TokioExecutor::new()).build_http(),
        }
    }
}

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/relay/open", post(open))
}

async fn running(state: &AppState) -> Vec<(usize, u16)> {
    let (config, tools) = (state.config.clone(), state.tools.clone());
    tokio::task::spawn_blocking(move || reviews::find(&config, &tools)).await.unwrap_or_default()
}

/// The tool of the user's that listens on the port, asked at most every few seconds.
async fn tool_at(state: &AppState, port: u16) -> Option<usize> {
    let now = state.clock.now();
    let at = |ports: &[(usize, u16)]| ports.iter().find(|(_, listening)| *listening == port).map(|(tool, _)| *tool);
    {
        let kept = state.relay.ports.lock().unwrap();
        if let Some((_, ports)) = kept.as_ref().filter(|(at, _)| now - at < PORTS_KEPT) {
            return at(ports);
        }
    }
    let ports = running(state).await;
    let found = at(&ports);
    *state.relay.ports.lock().unwrap() = Some((now, ports));
    found
}

#[derive(Deserialize)]
struct Wanted {
    port: u16,
}

/// The pass of a device for one tool.
fn pass(state: &AppState, device: i64, port: u16) -> Option<String> {
    let secret = state.store.device_secret(device).ok()??;
    let mut pass = auth::sha256_hex(&format!("labdeck relay {secret} {port}"));
    pass.truncate(PASS_LEN);
    Some(pass)
}

/// The name under which this device reaches one tool through the relay.
async fn open(State(state): State<AppState>, Authed(device): Authed, headers: axum::http::HeaderMap, JsonBody(wanted): JsonBody<Wanted>) -> Result<Json<Value>, ApiError> {
    if !running(&state).await.iter().any(|(_, port)| *port == wanted.port) {
        return Err(ApiError::not_found("이 포트에는 돌고 있는 도구가 없습니다."));
    }
    // A tool that accepts nothing would only show an error inside the frame.
    let answers = tokio::time::timeout(std::time::Duration::from_secs(1), tokio::net::TcpStream::connect(("127.0.0.1", wanted.port))).await;
    if !matches!(answers, Ok(Ok(_))) {
        return Err(ApiError::not_found("이 포트의 도구가 응답하지 않습니다."));
    }
    let pass = pass(&state, device.id, wanted.port).ok_or_else(ApiError::unauthorized)?;
    let name = format!("p{}-{pass}", wanted.port);
    if !crate::guard::outside(&state, &headers) {
        return Ok(Json(json!({"name": name})));
    }
    // Outside there is no such name: the tool gets a tunnel that ends at it.
    let Some(program) = &state.config.cloudflared else {
        return Err(ApiError::new(StatusCode::CONFLICT, "no_cloudflared", "서버에 cloudflared가 없어 밖에서는 이 도구를 열 수 없습니다."));
    };
    let host = format!("{name}.labdeck.localhost:{}", state.config.port);
    match crate::doors::Doors::open(&state, program, device.id, wanted.port, &host) {
        crate::doors::Opened::Starting => Ok(Json(json!({"state": "starting"}))),
        crate::doors::Opened::On(url) => Ok(Json(json!({"state": "on", "url": url}))),
        crate::doors::Opened::No => Err(ApiError::new(StatusCode::CONFLICT, "no_tunnel", "도구를 밖에서 여는 터널을 시작하지 못했습니다. 열어 둔 도구를 닫고 다시 해 보세요.")),
    }
}

/// The device a pass belongs to, if it is signed in. Asked without counting as use of any
/// other device, and worked out again after a restart, so an open tool keeps working.
fn holder(state: &AppState, pass: &str, port: u16) -> Option<i64> {
    let now = state.clock.now();
    let key = (pass.to_string(), port);
    let known = state.relay.names.lock().unwrap().get(&key).copied();
    let device = known.or_else(|| {
        let devices = state.store.devices(now).ok()?;
        let device = devices.iter().find(|device| self::pass(state, device.id, port).as_deref() == Some(pass))?.id;
        let mut names = state.relay.names.lock().unwrap();
        names.retain(|_, known| matches!(state.store.device_seen(*known, now), Ok(Some(_))));
        names.insert(key, device);
        Some(device)
    })?;
    auth::device_signed_in(state, device).then_some(device)
}

/// The tool's port and the pass, if the request came under a relay name of this server.
fn tool_name(host: Option<&str>, own: u16) -> Option<(u16, &str)> {
    let (digits, pass) = host?.strip_suffix(&format!(".labdeck.localhost:{own}"))?.strip_prefix('p')?.split_once('-')?;
    // No leading zero, so a tool has one name and with it one origin.
    let port = (!digits.starts_with('0') && digits.bytes().all(|b| b.is_ascii_digit())).then(|| digits.parse().ok())??;
    (pass.len() == PASS_LEN && pass.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))).then_some((port, pass))
}

fn refused(status: StatusCode, text: &'static str) -> Response {
    (status, [(CACHE_CONTROL, "no-store")], text).into_response()
}

/// Whether the browser says the request was made by a page of another origin. Browsers send
/// no Origin on a plain GET (an image, a script, a frame), and the other tools are the same
/// site: a page that has learned a tool's name must still not be able to use it.
fn from_elsewhere(request: &Request) -> bool {
    let header = |name: &str| request.headers().get(name).and_then(|v| v.to_str().ok());
    match header("sec-fetch-site") {
        None | Some("same-origin" | "none") => false,
        // Opening the tool as a page or a frame is how the app itself gets here.
        Some(_) => !(header("sec-fetch-mode") == Some("navigate") && request.method() == Method::GET),
    }
}

/// Requests under a relay name are answered here; everything else goes on to the app.
pub async fn route(State(state): State<AppState>, request: Request, next: Next) -> Response {
    let host = request.headers().get(HOST).and_then(|v| v.to_str().ok()).map(str::to_string);
    let named = tool_name(host.as_deref(), state.config.port).map(|(port, pass)| (port, pass.to_string()));
    match named {
        Some((port, pass)) => serve(state, port, &pass, host.unwrap_or_default(), request).await,
        None => next.run(request).await,
    }
}

async fn serve(state: AppState, port: u16, pass: &str, host: String, request: Request) -> Response {
    // A page of another site must not act through the relay.
    let Some(device) = holder(&state, pass, port) else {
        return refused(StatusCode::UNAUTHORIZED, "labdeck에서 다시 열어 주세요.");
    };
    // A page of another site must not act through the relay. Outside, the tool's pages have
    // the name of its tunnel.
    let outside = state.doors.origin(device, port);
    let origin = request.headers().get(ORIGIN).and_then(|v| v.to_str().ok());
    if origin.is_some_and(|origin| origin != format!("http://{host}") && Some(origin) != outside.as_deref()) || from_elsewhere(&request) {
        return refused(StatusCode::FORBIDDEN, "forbidden");
    }
    let Some(tool) = tool_at(&state, port).await.map(|tool| &state.tools[tool]) else {
        return refused(StatusCode::NOT_FOUND, "이 포트에는 돌고 있는 도구가 없습니다.");
    };
    // labdeck's own part of the tool's page: the handwriting.
    if let Some(rest) = request.uri().path().strip_prefix("/__labdeck/") {
        let rest = rest.to_string();
        return match &tool.ink {
            Some(ink) => own(&state, tool, ink, &rest, request).await,
            None => refused(StatusCode::NOT_FOUND, "not found"),
        };
    }
    let signed = signed_in(&state, tool, port).await;
    forward(&state, port, device, &host, outside.as_deref(), request, tool.ink.is_some(), signed).await
}

/// How long a tool's own host name is trusted, in seconds.
const SITE_KEPT: i64 = 30;

/// For a tool with a sign-in (Sunlight's Linux release): its secret header, and the host name
/// it serves its pages under. The relay goes in as the user, who may hold the secret: the tool
/// sees a request of its own user's, as from its own command.
async fn signed_in(state: &AppState, tool: &Tool, port: u16) -> Option<(String, String)> {
    let secret = tool.secret(&state.config.account);
    let home = tool.launch.as_ref()?.home.as_ref()?;
    if secret.is_empty() {
        return None;
    }
    let now = state.clock.now();
    let kept = state.relay.sites.lock().unwrap().get(&port).filter(|(_, at)| now - at < SITE_KEPT).map(|(site, _)| site.clone());
    let site = match kept {
        Some(site) => site,
        None => {
            let answer = reviews::post_empty(port, &tool.launch.as_ref()?.path, &secret).await?;
            let site = crate::tools::at(&answer, home).as_str()?.strip_prefix("http://")?.trim_end_matches('/').to_string();
            if !site.bytes().all(|b| b.is_ascii_alphanumeric() || b"-.:".contains(&b)) {
                return None;
            }
            state.relay.sites.lock().unwrap().insert(port, (site.clone(), now));
            site
        }
    };
    Some((secret, site))
}

/// A plain word: letters, digits, `-` and `_`.
fn word(text: &str) -> bool {
    !text.is_empty() && text.len() <= 64 && text.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Where the notes of the tool's item are kept: beside the PDF it was sent from, or, for
/// an item put into the tool directly, in labdeck's own folder. `None` when the PDF it was
/// sent from is no longer there: its notes are not started anew somewhere else.
fn notes_of(state: &AppState, tool: &Tool, id: &str) -> Option<std::path::PathBuf> {
    match state.store.linked_path(&tool.name, id).ok().flatten() {
        Some(path) => papers::resolve(&state.config.papers_dir, std::path::Path::new(&path)).map(|pdf| papers::notes_file(&pdf)),
        None => {
            let name: String = tool.name.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').collect();
            Some(state.config.state_dir.join("notes").join(format!("{name}-{id}.notes.json")))
        }
    }
}

async fn own(state: &AppState, tool: &Tool, ink: &Ink, rest: &str, request: Request) -> Response {
    let get = request.method() == Method::GET;
    match rest {
        "ink.json" if get => ([(CACHE_CONTROL, "no-cache")], Json(ink)).into_response(),
        "notes" => {
            let paper = request.uri().query().and_then(|query| query.split('&').find_map(|pair| pair.strip_prefix("paper=")));
            let Some(paper) = paper.filter(|paper| word(paper)) else {
                return ApiError::bad_request("bad_paper", "paper가 올바르지 않습니다.").into_response();
            };
            let Some(file) = notes_of(state, tool, paper) else {
                return ApiError::new(StatusCode::GONE, "moved", "이 논문의 PDF가 옮겨졌거나 지워져 필기를 열 수 없습니다. 논문 화면에서 다시 여세요.").into_response();
            };
            if get {
                return api::papers::read_notes(file).await.map(|notes| ([(CACHE_CONTROL, "no-store")], notes)).into_response();
            }
            if request.method() != Method::PUT {
                return refused(StatusCode::METHOD_NOT_ALLOWED, "method not allowed");
            }
            let Ok(body) = axum::body::to_bytes(request.into_body(), NOTES_LIMIT).await else {
                return refused(StatusCode::PAYLOAD_TOO_LARGE, "too large");
            };
            match serde_json::from_slice(&body) {
                Ok(sent) => api::papers::save_notes(file, sent).await.into_response(),
                Err(_) => ApiError::bad_request("bad_request", "요청 형식이 올바르지 않습니다.").into_response(),
            }
        }
        // The script and the pieces it loads are files of the web app.
        _ if get && (rest == "ink.js" || rest.starts_with("assets/")) => assets::file(rest).unwrap_or_else(|| refused(StatusCode::NOT_FOUND, "not found")),
        _ => refused(StatusCode::NOT_FOUND, "not found"),
    }
}

/// The page with the ink script put before the end of its head, or at its end.
fn with_ink(page: &[u8]) -> Vec<u8> {
    let at = page.windows(7).position(|window| window.eq_ignore_ascii_case(b"</head>")).unwrap_or(page.len());
    [&page[..at], INK_SCRIPT, &page[at..]].concat()
}

/// Passes the request to the tool as if it had come to the tool's own port from the
/// tool's own page, and passes the answer back as it is.
#[allow(clippy::too_many_arguments)]
async fn forward(state: &AppState, port: u16, device: i64, host: &str, outside: Option<&str>, mut request: Request, ink: bool, signed: Option<(String, String)>) -> Response {
    let own = format!("http://{host}");
    // A tool with a sign-in serves its pages only under its own host name.
    let their_host = signed.as_ref().map_or(format!("localhost:{port}"), |(_, site)| site.clone());
    let theirs = format!("http://{their_host}");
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
    // A page that gets the ink script has to come whole and readable, not from the browser's
    // own copy and not compressed.
    let page = ink && request.method() == Method::GET && request.headers().get(ACCEPT).and_then(|v| v.to_str().ok()).is_some_and(|accept| accept.contains("text/html"));
    let referer = request.headers().get(REFERER).and_then(|v| v.to_str().ok()).map(|referer| referer.replacen(outside.filter(|outside| referer.starts_with(outside)).unwrap_or(&own), &theirs, 1));
    let headers = request.headers_mut();
    if page {
        for name in [ACCEPT_ENCODING, IF_NONE_MATCH, IF_MODIFIED_SINCE] {
            headers.remove(name);
        }
    }
    headers.remove(COOKIE);
    if let Ok(cookies) = HeaderValue::from_str(&cookies.join("; ")) {
        if !cookies.is_empty() {
            headers.insert(COOKIE, cookies);
        }
    }
    if let Ok(host) = HeaderValue::from_str(&their_host) {
        headers.insert(HOST, host);
    }
    if let Some((secret, _)) = &signed {
        if let Some((name, value)) = secret.trim_end().split_once(": ") {
            if let (Ok(name), Ok(value)) = (axum::http::HeaderName::from_bytes(name.as_bytes()), HeaderValue::from_str(value)) {
                headers.insert(name, value);
            }
        }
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
    let Ok(Ok(mut response)) = tokio::time::timeout(ANSWER_WAIT, state.relay.client.request(request)).await else {
        return refused(StatusCode::BAD_GATEWAY, "도구가 답하지 않습니다.");
    };
    if let (Some(ours), StatusCode::SWITCHING_PROTOCOLS) = (ours, response.status()) {
        let theirs = hyper::upgrade::on(&mut response);
        let state = state.clone();
        tokio::spawn(async move {
            let (Ok(ours), Ok(theirs)) = tokio::join!(ours, theirs) else { return };
            let (mut ours, mut theirs) = (TokioIo::new(ours), TokioIo::new(theirs));
            let joined = tokio::io::copy_bidirectional(&mut ours, &mut theirs);
            tokio::pin!(joined);
            let mut sign_outs = state.sign_outs.subscribe();
            let mut check = tokio::time::interval(SOCKET_CHECK);
            // Ends with the device's sign-in, like the app's own sockets.
            loop {
                tokio::select! {
                    _ = &mut joined => break,
                    _ = sign_outs.changed() => {}
                    _ = check.tick() => {}
                }
                if !auth::device_signed_in(&state, device) {
                    break;
                }
            }
        });
    }
    // What the tool sets stays on its own name and cannot take labdeck's cookie names.
    let kept: Vec<HeaderValue> = response.headers().get_all(SET_COOKIE).iter().filter(|cookie| cookie.to_str().is_ok_and(own_cookie)).cloned().collect();
    response.headers_mut().remove(SET_COOKIE);
    for cookie in kept {
        response.headers_mut().append(SET_COOKIE, cookie);
    }
    // The name is the pass: it must not go out as the Referer of a link to another site.
    // A tool may ask for less to be told, never for more.
    let quiet = response.headers().get(REFERRER_POLICY).and_then(|v| v.to_str().ok()).is_some_and(|policy| matches!(policy.trim(), "no-referrer" | "same-origin"));
    if !quiet {
        response.headers_mut().insert(REFERRER_POLICY, HeaderValue::from_static("same-origin"));
    }
    let html = response.headers().get(CONTENT_TYPE).and_then(|v| v.to_str().ok()).is_some_and(|kind| kind.starts_with("text/html"));
    let length = response.headers().get(CONTENT_LENGTH).and_then(|v| v.to_str().ok()).and_then(|length| length.parse::<usize>().ok());
    if !(page && html && response.status() == StatusCode::OK) || response.headers().contains_key(CONTENT_ENCODING) || length.is_some_and(|length| length > PAGE_LIMIT) {
        return response.map(Body::new);
    }
    let (mut head, body) = response.into_parts();
    let Ok(body) = axum::body::to_bytes(Body::new(body), PAGE_LIMIT).await else {
        return refused(StatusCode::BAD_GATEWAY, "도구가 답하지 않습니다.");
    };
    let body = with_ink(&body);
    // The page is whole now, whatever way it came.
    head.headers.remove(TRANSFER_ENCODING);
    head.headers.insert(CONTENT_LENGTH, HeaderValue::from(body.len()));
    head.headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    Response::from_parts(head, Body::from(body))
}

fn own_cookie(cookie: &str) -> bool {
    let mut parts = cookie.split(';');
    let name = parts.next().and_then(|pair| pair.split_once('=')).map_or("", |(name, _)| name.trim());
    !name.to_ascii_lowercase().starts_with("labdeck_") && !parts.any(|part| part.split('=').next().is_some_and(|key| key.trim().eq_ignore_ascii_case("domain")))
}
