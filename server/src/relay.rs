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
//! under that origin is kept) and ends with the sign-in. It is made from the cookie and the
//! page's key together, so a program on another port that is sent the cookie cannot work it
//! out. The tools themselves have no sign-in.

use std::collections::HashMap;
use std::sync::Mutex;

use axum::body::{Body, HttpBody};
use axum::extract::{Request, State};
use axum::http::header::{ACCEPT, ACCEPT_ENCODING, CACHE_CONTROL, CONTENT_ENCODING, CONTENT_LENGTH, CONTENT_SECURITY_POLICY, CONTENT_TYPE, COOKIE, HOST, IF_MODIFIED_SINCE, IF_NONE_MATCH, ORIGIN, REFERER, REFERRER_POLICY, SET_COOKIE, TRANSFER_ENCODING, UPGRADE, X_FRAME_OPTIONS};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, Uri};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use futures_util::StreamExt;
use hyper_util::client::legacy::connect::HttpConnector;
use hyper_util::client::legacy::Client;
use hyper_util::rt::{TokioExecutor, TokioIo};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::app::AppState;
use crate::assets;
use crate::auth::{self, Authed};
use crate::doors::Behind;
use crate::error::{ApiError, Body as JsonBody};
use crate::sockets::Held;
use crate::tools::Tool;
use crate::workspaces::page::Heard;
use crate::{ports, reviews, workspaces};

/// Hex characters of a pass.
const PASS_LEN: usize = 32;
/// How long the list of running tools is trusted, in seconds.
const PORTS_KEPT: i64 = 5;
/// How long a tool may take to begin its answer.
const ANSWER_WAIT: std::time::Duration = std::time::Duration::from_secs(120);
/// How often a joined WebSocket asks whether its device is still signed in.
const SOCKET_CHECK: std::time::Duration = std::time::Duration::from_secs(60);
/// The largest page the scheme script is added to.
const PAGE_LIMIT: usize = 4 * 1024 * 1024;
/// What is put first in the head of every page of a tool, before its own scripts: it answers the
/// page's question for the colour scheme with labdeck's, which Safari does not tell a frame.
const SCHEME_SCRIPT: &[u8] = br#"<script src="/__labdeck/scheme.js"></script>"#;
/// Put after it: the script that keeps the tool's localStorage in labdeck (see storage.js).
const STORAGE_SCRIPT: &[u8] = br#"<script src="/__labdeck/storage.js"></script>"#;
/// Put in xpra's HTML5 client head: Retina scaling, labdeck theme, keyboard/IME, iPad touch, and
/// parent window bridge.
const XPRA_BRIDGE_SCRIPT: &[u8] = br#"<script src="/__labdeck/xpra-bridge.js"></script>"#;
/// The most labdeck keeps of one tool's localStorage, written out as JSON.
const STORAGE_LIMIT: usize = 512 * 1024;

/// When the running tools were looked up, and which tool listens on which port.
type Ports = Option<(i64, Vec<(usize, u16)>)>;

/// The device each pass, port and port's owner was made for.
type Names = HashMap<(String, u16, Option<u32>), i64>;

pub struct Relay {
    /// Passes seen so far: pass, port and whose the port was to the device they were made for.
    names: Mutex<Names>,
    /// The device and the workspace each pass for a display was made for.
    screens: Mutex<HashMap<String, (i64, String)>>,
    ports: Mutex<Ports>,
    /// For a tool with a sign-in: the host name its pages are served under, by port, and when
    /// it was asked. It changes whenever the tool starts again.
    sites: Mutex<HashMap<u16, (String, i64)>>,
    /// Taken while a tool's localStorage is changed, so that two pages' changes do not undo each other's.
    storage: tokio::sync::Mutex<()>,
    client: Client<HttpConnector, Body>,
}

impl Default for Relay {
    fn default() -> Self {
        Relay {
            names: Mutex::default(),
            screens: Mutex::default(),
            ports: Mutex::default(),
            sites: Mutex::default(),
            storage: tokio::sync::Mutex::default(),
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

/// The tool that listens on the port, asked at most every few seconds, and whose the port is:
/// the user's own (None), or the account (uid) of a page of another account's that the Reviews
/// screen listed as shared with the user, which is sent none of the user's secrets.
async fn tool_at(state: &AppState, port: u16) -> Option<(usize, Option<u32>)> {
    let now = state.clock.now();
    let at = |ports: &[(usize, u16)]| ports.iter().find(|(_, listening)| *listening == port).map(|(tool, _)| (*tool, None));
    let shared = || state.reviews.shared_at(port, now).map(|(tool, owner)| (tool, Some(owner)));
    {
        let kept = state.relay.ports.lock().unwrap();
        if let Some((_, ports)) = kept.as_ref().filter(|(at, _)| now - at < PORTS_KEPT) {
            return at(ports).or_else(shared);
        }
    }
    let ports = running(state).await;
    let found = at(&ports);
    *state.relay.ports.lock().unwrap() = Some((now, ports));
    found.or_else(shared)
}

#[derive(Deserialize)]
struct Wanted {
    port: u16,
    /// The tool is only listed, and asked for ahead so that its tunnel is up when it is opened.
    #[serde(default)]
    ahead: bool,
}

/// The pass of a device for one tool, on a port of the user's own (`owner` None) or of another
/// account's page. A port of the user's own keeps the pass it always had, so the names kept in
/// frames and windows go on working. A page of another account's has that account in its pass
/// too: once the port is someone else's, the user's included, its name no longer lets anything through.
fn pass(state: &AppState, device: i64, port: u16, owner: Option<u32>) -> Option<String> {
    let secret = state.store.device_secret(device).ok()??;
    let made = match owner {
        None => format!("labdeck relay {secret} {port}"),
        Some(owner) => format!("labdeck relay {secret} {port} shared {owner}"),
    };
    let mut pass = auth::sha256_hex(&made);
    pass.truncate(PASS_LEN);
    Some(pass)
}

/// The name under which this device reaches one tool through the relay.
async fn open(State(state): State<AppState>, Authed(device): Authed, headers: axum::http::HeaderMap, JsonBody(wanted): JsonBody<Wanted>) -> Result<Response, ApiError> {
    let ports = running(&state).await;
    let mine = ports.iter().any(|(_, port)| *port == wanted.port);
    // The page is asked for next: a list kept from before the tool started does not know it.
    *state.relay.ports.lock().unwrap() = Some((state.clock.now(), ports));
    let owner = match state.reviews.shared_at(wanted.port, state.clock.now()) {
        _ if mine => None,
        Some((_, owner)) => Some(owner),
        None => return Err(ApiError::not_found("이 포트에는 돌고 있는 도구가 없습니다.")),
    };
    // A tool that accepts nothing would only show an error inside the frame.
    let answers = tokio::time::timeout(std::time::Duration::from_secs(1), tokio::net::TcpStream::connect(("127.0.0.1", wanted.port))).await;
    if !matches!(answers, Ok(Ok(_))) {
        return Err(ApiError::not_found("이 포트의 도구가 응답하지 않습니다."));
    }
    let pass = pass(&state, device.id, wanted.port, owner).ok_or_else(ApiError::unauthorized)?;
    let name = format!("p{}-{pass}", wanted.port);
    if !crate::guard::outside(&state, &headers) {
        return Ok(Json(json!({"name": name})).into_response());
    }
    // Outside there is no such name: the tool gets a port of the public name, which needs no
    // time to come up, or else a tunnel that ends at it.
    if wanted.ahead && !state.config.tool_ports.is_empty() {
        return Ok(Json(json!({"state": "starting"})).into_response());
    }
    if let Some(opened) = at_port(&state, device.id, &headers, &name) {
        return Ok(opened);
    }
    let Some(program) = &state.config.cloudflared else {
        return Err(ApiError::new(StatusCode::CONFLICT, "no_cloudflared", "서버에 cloudflared가 없어 밖에서는 이 도구를 열 수 없습니다."));
    };
    let host = format!("{name}.labdeck.localhost:{}", state.config.port);
    match crate::doors::Doors::open(&state, program, device.id, Behind::Port(wanted.port), &host, wanted.ahead) {
        crate::doors::Opened::Starting => Ok(Json(json!({"state": "starting"})).into_response()),
        crate::doors::Opened::On(url) => Ok(Json(json!({"state": "on", "url": url})).into_response()),
        crate::doors::Opened::No => Err(ApiError::new(StatusCode::CONFLICT, "no_tunnel", "도구를 밖에서 여는 터널을 시작하지 못했습니다. 열어 둔 도구를 닫고 다시 해 보세요.")),
    }
}

/// The port of the public name at which the device finds the tool of this relay name, with the
/// cookie that lets it in there; None where no ports are set aside.
fn at_port(state: &AppState, device: i64, headers: &axum::http::HeaderMap, name: &str) -> Option<Response> {
    let public = state.config.public_host.as_deref()?;
    let ports = &state.config.tool_ports;
    let carried: Vec<(u16, String)> = ports.iter().flat_map(|port| ports::names(headers, *port).into_iter().map(|name| (*port, name))).collect();
    let port = state.ports.give(device, ports, &carried, name)?;
    Some(([(SET_COOKIE, ports::cookie(port, name))], Json(json!({"state": "on", "url": format!("https://{public}:{port}")}))).into_response())
}

/// The device a pass belongs to, if it is signed in, for the port as it is held now (see
/// `pass`). Asked without counting as use of any other device, and worked out again after a
/// restart, so an open tool keeps working.
fn holder(state: &AppState, pass: &str, port: u16, owner: Option<u32>) -> Option<i64> {
    let now = state.clock.now();
    let key = (pass.to_string(), port, owner);
    let known = state.relay.names.lock().unwrap().get(&key).copied();
    let device = known.or_else(|| {
        let devices = state.store.devices(now).ok()?;
        let device = devices.iter().find(|device| self::pass(state, device.id, port, owner).as_deref() == Some(pass))?.id;
        let mut names = state.relay.names.lock().unwrap();
        names.retain(|_, known| matches!(state.store.device_seen(*known, now), Ok(Some(_))));
        names.insert(key, device);
        Some(device)
    })?;
    auth::device_signed_in(state, device).then_some(device)
}

/// The pass of a device for the display of one workspace. The old shared session keeps the pass it
/// always had, so a page that has it open goes on working.
fn screen_pass(state: &AppState, device: i64, workspace: &str) -> Option<String> {
    let secret = state.store.device_secret(device).ok()??;
    let made = match workspace {
        workspaces::OLD => format!("labdeck relay {secret} xpra"),
        _ => format!("labdeck relay {secret} xpra {workspace}"),
    };
    let mut pass = auth::sha256_hex(&made);
    pass.truncate(PASS_LEN);
    Some(pass)
}

/// The relay name (or outside address) under which this signed-in device reaches the
/// HTML5 client of a workspace's display.
pub fn open_screen(state: &AppState, device: i64, workspace: &str, headers: &axum::http::HeaderMap) -> Result<Response, ApiError> {
    let pass = screen_pass(state, device, workspace).ok_or_else(ApiError::unauthorized)?;
    let name = format!("xpra-{pass}");
    if !crate::guard::outside(state, headers) {
        return Ok(Json(json!({"name": name})).into_response());
    }
    if let Some(opened) = at_port(state, device, headers, &name) {
        return Ok(opened);
    }
    let Some(program) = &state.config.cloudflared else {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "no_cloudflared",
            "서버에 cloudflared가 없어 밖에서는 프로그램 화면을 열 수 없습니다.",
        ));
    };
    let host = format!("{name}.labdeck.localhost:{}", state.config.port);
    match crate::doors::Doors::open(state, program, device, Behind::Screen(workspace.to_string()), &host, false) {
        crate::doors::Opened::Starting => Ok(Json(json!({"state": "starting"})).into_response()),
        crate::doors::Opened::On(url) => Ok(Json(json!({"state": "on", "url": url})).into_response()),
        crate::doors::Opened::No => Err(ApiError::new(
            StatusCode::CONFLICT,
            "no_tunnel",
            "프로그램 화면을 밖에서 여는 터널을 시작하지 못했습니다. 열어 둔 도구를 닫고 다시 해 보세요.",
        )),
    }
}

/// The device and the workspace a display's pass belongs to, if the one is still signed in and the
/// other not closed.
fn screen_holder(state: &AppState, pass: &str) -> Option<(i64, String)> {
    let now = state.clock.now();
    let ids = state.workspaces.ids();
    let known = state.relay.screens.lock().unwrap().get(pass).cloned();
    let (device, id) = known.or_else(|| {
        let devices = state.store.devices(now).ok()?;
        let made_for = |device: i64| ids.iter().find(|id| screen_pass(state, device, id).as_deref() == Some(pass)).cloned();
        let found = devices.iter().find_map(|device| Some((device.id, made_for(device.id)?)))?;
        let mut screens = state.relay.screens.lock().unwrap();
        screens.retain(|_, (device, id)| ids.contains(id) && matches!(state.store.device_seen(*device, now), Ok(Some(_))));
        screens.insert(pass.to_string(), found.clone());
        Some(found)
    })?;
    (ids.contains(&id) && auth::device_signed_in(state, device)).then_some((device, id))
}

/// The xpra pass, if the request came under `xpra-<pass>.labdeck.localhost:<own>`.
fn xpra_name(host: Option<&str>, own: u16) -> Option<&str> {
    let pass = host?.strip_suffix(&format!(".labdeck.localhost:{own}"))?.strip_prefix("xpra-")?;
    (pass.len() == PASS_LEN && pass.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))).then_some(pass)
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

/// Whether the request opens the tool in a frame of labdeck's own app. Opened as `localhost`,
/// the app is another site than `*.labdeck.localhost` to the browser, which says so, and a tool
/// with a sign-in (Sunlight) lets no page of another site hold it in a frame. The app is one of
/// its pages for the relay, which goes in as the user: it is told the frame is of its own site.
fn framed_by_app(request: &Request, port: u16) -> bool {
    let header = |name: &str| request.headers().get(name).and_then(|v| v.to_str().ok());
    let app = header("referer").is_some_and(|referer| ["localhost", "127.0.0.1", "labdeck.localhost"].iter().any(|name| referer.starts_with(&format!("http://{name}:{port}/"))));
    app && request.method() == Method::GET && header("sec-fetch-site") == Some("cross-site") && header("sec-fetch-mode") == Some("navigate") && header("sec-fetch-dest") == Some("iframe")
}

/// Requests under a relay name are answered here; everything else goes on to the app.
pub async fn route(State(state): State<AppState>, request: Request, next: Next) -> Response {
    let host = request.headers().get(HOST).and_then(|v| v.to_str().ok()).map(str::to_string);
    if let Some(port) = ports::asked(&state.config, host.as_deref()) {
        return serve_at_port(state, port, request).await;
    }
    if let Some(pass) = xpra_name(host.as_deref(), state.config.port).map(str::to_string) {
        return serve_xpra(state, &pass, host.unwrap_or_default(), None, request).await;
    }
    let named = tool_name(host.as_deref(), state.config.port).map(|(port, pass)| (port, pass.to_string()));
    match named {
        Some((port, pass)) => serve(state, port, &pass, host.unwrap_or_default(), None, request).await,
        None => next.run(request).await,
    }
}

/// A request to a port set aside for tools: for the tool whose relay name its cookie holds.
async fn serve_at_port(state: AppState, at: u16, request: Request) -> Response {
    let origin = format!("https://{}:{at}", state.config.public_host.as_deref().unwrap_or_default());
    for name in ports::names(request.headers(), at) {
        let host = format!("{name}.labdeck.localhost:{}", state.config.port);
        if let Some(pass) = xpra_name(Some(&host), state.config.port).map(str::to_string) {
            if let Some((device, _)) = screen_holder(&state, &pass) {
                state.ports.used(device, at, &name);
                return serve_xpra(state, &pass, host, Some(origin), request).await;
            }
        } else if let Some((port, pass)) = tool_name(Some(&host), state.config.port).map(|(port, pass)| (port, pass.to_string())) {
            let owner = tool_at(&state, port).await.and_then(|(_, owner)| owner);
            if let Some(device) = holder(&state, &pass, port, owner) {
                state.ports.used(device, at, &name);
                return serve(state, port, &pass, host, Some(origin), request).await;
            }
        }
    }
    refused(StatusCode::UNAUTHORIZED, "labdeck에서 다시 열어 주세요.")
}

/// Relay HTTP and WebSocket traffic for the display of a workspace over its xpra's Unix socket.
async fn serve_xpra(state: AppState, pass: &str, host: String, public: Option<String>, request: Request) -> Response {
    let Some((device, workspace)) = screen_holder(&state, pass) else {
        return refused(StatusCode::UNAUTHORIZED, "labdeck에서 다시 열어 주세요.");
    };
    let outside = public.or_else(|| state.doors.origin(device, &Behind::Screen(workspace.clone())));
    let origin = request.headers().get(ORIGIN).and_then(|v| v.to_str().ok());
    if origin.is_some_and(|origin| origin != format!("http://{host}") && Some(origin) != outside.as_deref()) || from_elsewhere(&request) {
        return refused(StatusCode::FORBIDDEN, "forbidden");
    }
    if let Some(rest) = request.uri().path().strip_prefix("/__labdeck/") {
        return match rest {
            "scheme.js" if request.method() == Method::GET => assets::file("scheme.js").unwrap_or_else(|| refused(StatusCode::NOT_FOUND, "not found")),
            // The bridge tells that the owner uses the mouse or the keyboard in the page.
            "hands" if request.method() == Method::POST => {
                state.workspaces.used(&workspace);
                StatusCode::NO_CONTENT.into_response()
            }
            "xpra-bridge.js" if request.method() == Method::GET => assets::file("xpra-bridge.js").unwrap_or_else(|| refused(StatusCode::NOT_FOUND, "not found")),
            _ => refused(StatusCode::NOT_FOUND, "not found"),
        };
    }
    let display = state.workspaces.display(&workspace);
    let Some((display, session)) = display.and_then(|display| Some((display.clone(), display.session()?))) else {
        return refused(StatusCode::NOT_FOUND, "이 작업 공간의 화면이 꺼져 있습니다.");
    };
    forward_xpra_unix(&state, &display, &workspace, &session.socket, device, &host, outside.as_deref(), request).await
}

fn added_xpra(page: &[u8]) -> Vec<u8> {
    let mut page = page.to_vec();
    if let Some(at) = head_opened(&page) {
        page.splice(at..at, SCHEME_SCRIPT.iter().chain(XPRA_BRIDGE_SCRIPT).copied());
    }
    page
}

/// The app may frame the viewer from any port of the device itself: where 8770 is taken, the Mac
/// app has labdeck on another port of the Mac, which the server is not told. A page of another
/// port there does not know the pass in the viewer's name.
fn xpra_csp(state: &AppState) -> String {
    let mut ancestors = String::from("'self' http://localhost:* http://127.0.0.1:* http://labdeck.localhost:*");
    if let Some(public) = state.config.public_host.as_deref() {
        ancestors.push_str(&format!(" https://{public}"));
    }
    if let Some(outside) = state.outside.name() {
        ancestors.push_str(&format!(" https://{outside}"));
    }
    format!(
        "default-src 'self'; script-src 'self' 'unsafe-inline' blob:; style-src 'self' 'unsafe-inline'; \
img-src 'self' data: blob:; font-src 'self' data:; connect-src 'self' ws: wss:; worker-src 'self' blob:; \
object-src 'none'; frame-ancestors {ancestors}"
    )
}

async fn connect_xpra_unix(sock: &std::path::Path) -> std::io::Result<tokio::net::UnixStream> {
    let mut last_err = None;
    for attempt in 0..15 {
        match tokio::net::UnixStream::connect(sock).await {
            Ok(stream) => return Ok(stream),
            Err(err)
                if matches!(
                    err.kind(),
                    std::io::ErrorKind::WouldBlock
                        | std::io::ErrorKind::ConnectionRefused
                        | std::io::ErrorKind::Interrupted
                ) =>
            {
                last_err = Some(err);
                tokio::time::sleep(std::time::Duration::from_millis(15 + attempt * 5)).await;
            }
            Err(err) => return Err(err),
        }
    }
    Err(last_err.unwrap_or_else(|| std::io::Error::new(std::io::ErrorKind::TimedOut, "unix socket busy")))
}

#[allow(clippy::too_many_arguments)]
async fn forward_xpra_unix(
    state: &AppState,
    display: &workspaces::display::Display,
    workspace: &str,
    sock: &std::path::Path,
    device: i64,
    host: &str,
    outside: Option<&str>,
    mut request: Request,
) -> Response {
    let is_upgrade = request.headers().contains_key(UPGRADE);
    // Serialize bursts of static asset fetches against xpra's small Unix socket listen backlog,
    // while letting upgraded WebSockets run freely without holding a permit.
    let _permit = if is_upgrade {
        None
    } else {
        display.requests.acquire().await.ok()
    };
    let Ok(stream) = connect_xpra_unix(sock).await else {
        return refused(StatusCode::BAD_GATEWAY, "xpra 세션에 연결하지 못했습니다.");
    };
    let Ok((mut sender, conn)) = hyper::client::conn::http1::handshake(TokioIo::new(stream)).await else {
        return refused(StatusCode::BAD_GATEWAY, "xpra 세션과 통신하지 못했습니다.");
    };
    tokio::spawn(async move {
        let _ = conn.with_upgrades().await;
    });

    let own = format!("http://{host}");
    let theirs = "http://localhost";
    let path_and_query = request.uri().path_and_query().map_or("/", |p| p.as_str());
    let Ok(uri) = path_and_query.parse::<Uri>() else {
        return refused(StatusCode::BAD_REQUEST, "bad request");
    };
    *request.uri_mut() = uri;

    let page = request.method() == Method::GET
        && request
            .headers()
            .get(ACCEPT)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|accept| accept.contains("text/html"));
    let referer = request
        .headers()
        .get(REFERER)
        .and_then(|v| v.to_str().ok())
        .map(|referer| referer.replacen(outside.filter(|outside| referer.starts_with(outside)).unwrap_or(&own), theirs, 1));
    let headers = request.headers_mut();
    if page {
        for name in [ACCEPT_ENCODING, IF_NONE_MATCH, IF_MODIFIED_SINCE] {
            headers.remove(name);
        }
    }
    headers.remove(COOKIE);
    headers.insert(HOST, HeaderValue::from_static("localhost"));
    if headers.contains_key(ORIGIN) {
        headers.insert(ORIGIN, HeaderValue::from_static(theirs));
    }
    if let Some(Ok(referer)) = referer.map(|referer| HeaderValue::from_str(&referer)) {
        headers.insert(REFERER, referer);
    }

    let ours = request.headers().contains_key(UPGRADE).then(|| hyper::upgrade::on(&mut request));
    let Ok(Ok(mut response)) = tokio::time::timeout(ANSWER_WAIT, sender.send_request(request)).await else {
        return refused(StatusCode::BAD_GATEWAY, "xpra가 답하지 않습니다.");
    };
    if let (Some(ours), StatusCode::SWITCHING_PROTOCOLS) = (ours, response.status()) {
        let theirs_up = hyper::upgrade::on(&mut response);
        let page = state.workspaces.page(workspace);
        let behind = Behind::Screen(workspace.to_string());
        let state = state.clone();
        tokio::spawn(async move {
            let (Ok(ours), Ok(theirs_up)) = tokio::join!(ours, theirs_up) else { return };
            let (mut ours, mut theirs_up) = (Heard::new(TokioIo::new(ours), page.as_ref()), TokioIo::new(theirs_up));
            let joined = tokio::io::copy_bidirectional(&mut ours, &mut theirs_up);
            tokio::pin!(joined);
            let mut sign_outs = state.sign_outs.subscribe();
            let mut check = tokio::time::interval(SOCKET_CHECK);
            loop {
                tokio::select! {
                    _ = &mut joined => break,
                    _ = sign_outs.changed() => {}
                    _ = check.tick() => {}
                }
                if !auth::device_signed_in(&state, device) {
                    break;
                }
                // What is open is in use, though no request comes while it is.
                state.doors.origin(device, &behind);
            }
        });
    }

    // Harden xpra's response headers: remove wildcard CORS and apply labdeck's frame-ancestors CSP.
    response.headers_mut().remove("access-control-allow-origin");
    response.headers_mut().remove("cross-origin-resource-policy");
    response.headers_mut().remove(SET_COOKIE);
    if let Ok(csp) = HeaderValue::from_str(&xpra_csp(state)) {
        response.headers_mut().insert("content-security-policy", csp);
    }
    response.headers_mut().insert("x-content-type-options", HeaderValue::from_static("nosniff"));
    response.headers_mut().insert(REFERRER_POLICY, HeaderValue::from_static("no-referrer"));

    let html = response
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|kind| kind.starts_with("text/html"));
    let length = response
        .headers()
        .get(CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|length| length.parse::<usize>().ok());
    if !(page && html && response.status() == StatusCode::OK)
        || response.headers().contains_key(CONTENT_ENCODING)
        || length.is_some_and(|length| length > PAGE_LIMIT)
    {
        return response.map(Body::new);
    }
    let (mut head, body) = response.into_parts();
    let Ok(body) = axum::body::to_bytes(Body::new(body), PAGE_LIMIT).await else {
        return refused(StatusCode::BAD_GATEWAY, "xpra가 답하지 않습니다.");
    };
    let body = added_xpra(&body);
    head.headers.remove(TRANSFER_ENCODING);
    head.headers.insert(CONTENT_LENGTH, HeaderValue::from(body.len()));
    head.headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    Response::from_parts(head, Body::from(body))
}

async fn serve(state: AppState, port: u16, pass: &str, host: String, public: Option<String>, request: Request) -> Response {
    // The pass must be the one made for the port as it is held now: a name made while it was
    // another account's page does not reach the user's own tool that took the port since.
    let at = tool_at(&state, port).await;
    let Some(device) = holder(&state, pass, port, at.and_then(|(_, owner)| owner)) else {
        return refused(StatusCode::UNAUTHORIZED, "labdeck에서 다시 열어 주세요.");
    };
    // A page of another site must not act through the relay. Outside, the tool's pages have
    // the address of its port or its tunnel.
    let outside = public.or_else(|| state.doors.origin(device, &Behind::Port(port)));
    let origin = request.headers().get(ORIGIN).and_then(|v| v.to_str().ok());
    if origin.is_some_and(|origin| origin != format!("http://{host}") && Some(origin) != outside.as_deref()) || from_elsewhere(&request) {
        return refused(StatusCode::FORBIDDEN, "forbidden");
    }
    let Some((tool, own)) = at.map(|(tool, owner)| (&state.tools[tool], owner.is_none())) else {
        return refused(StatusCode::NOT_FOUND, "이 포트에는 돌고 있는 도구가 없습니다.");
    };
    // labdeck's own part of the tool's page: the script that tells it the colour scheme, and
    // the one that keeps its localStorage, with what is kept of it.
    if let Some(rest) = request.uri().path().strip_prefix("/__labdeck/") {
        return match rest {
            "scheme.js" if request.method() == Method::GET => assets::file("scheme.js").unwrap_or_else(|| refused(StatusCode::NOT_FOUND, "not found")),
            "storage.js" if request.method() == Method::GET => storage_script(&state, &tool.name),
            "storage" if request.method() == Method::POST => keep_storage(&state, &tool.name, request).await,
            _ => refused(StatusCode::NOT_FOUND, "not found"),
        };
    }
    // The address that makes a sign-in holds the tool's secret: only labdeck asks it, straight.
    // Asked as it is or with another case or a trailing slash, which some servers take as the same.
    let same = |a: &str, b: &str| a.trim_end_matches('/').eq_ignore_ascii_case(b.trim_end_matches('/'));
    if tool.launch.as_ref().is_some_and(|launch| same(request.uri().path(), &launch.path)) {
        return refused(StatusCode::FORBIDDEN, "forbidden");
    }
    let signed = if own {
        // The list of running tools is kept a few seconds: a tool with a secret could have ended
        // and another account's program taken its port since. Asked again now, before any secret
        // goes, and nothing at all is sent to a port that is no longer the user's.
        if tool.session.is_some() {
            match held(&state, port).await {
                Held::Mine => {}
                // The tool is starting again: the list kept of running tools is out of date too.
                Held::Nobody => {
                    *state.relay.ports.lock().unwrap() = None;
                    return refused(StatusCode::NOT_FOUND, "이 포트에는 돌고 있는 도구가 없습니다.");
                }
                Held::Other => return refused(StatusCode::FORBIDDEN, "이 포트에서 듣는 프로그램이 내 것이 아닙니다."),
            }
        }
        signed_in(&state, tool, port).await
    } else {
        None
    };
    forward(&state, port, device, &host, outside.as_deref(), request, signed).await
}

/// Who holds the port where loopback connections land, for the user, asked now. A question
/// that could not be asked counts as another account's.
async fn held(state: &AppState, port: u16) -> Held {
    let proc_dir = state.config.proc_dir.clone();
    // SAFETY: getuid has no preconditions.
    let me = unsafe { libc::getuid() };
    tokio::task::spawn_blocking(move || crate::sockets::held(&proc_dir, port, me)).await.unwrap_or(Held::Other)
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
            let answer = reviews::post_empty(&state.config.proc_dir, port, &tool.launch.as_ref()?.path, &secret).await?;
            let site = crate::tools::at(&answer, home).as_str()?.strip_prefix("http://")?.trim_end_matches('/').to_string();
            if !site.bytes().all(|b| b.is_ascii_alphanumeric() || b"-.:".contains(&b)) {
                return None;
            }
            let mut sites = state.relay.sites.lock().unwrap();
            if sites.len() >= 32 {
                sites.retain(|_, (_, at)| now - *at < SITE_KEPT);
            }
            sites.insert(port, (site.clone(), now));
            site
        }
    };
    Some((secret, site))
}

/// Where what is kept of a tool's localStorage is. One for each tool, whatever its port and
/// whichever document it has open: a choice made in one is there in the next.
fn storage_key(tool: &str) -> String {
    format!("tool-storage.{tool}")
}

fn kept_storage(state: &AppState, tool: &str) -> serde_json::Map<String, Value> {
    let text = state.store.meta(&storage_key(tool)).ok().flatten();
    text.and_then(|text| serde_json::from_str::<Value>(&text).ok()).and_then(|kept| kept.as_object().cloned()).unwrap_or_default()
}

/// storage.js with what is kept of the tool's localStorage written in front of it. Never from
/// the browser's own copy: it is what was kept last.
fn storage_script(state: &AppState, tool: &str) -> Response {
    let Some(script) = assets::data("storage.js") else { return refused(StatusCode::NOT_FOUND, "not found") };
    let mut body = format!("self.__labdeckKept = {};\n", Value::Object(kept_storage(state, tool))).into_bytes();
    body.extend_from_slice(&script);
    ([(CONTENT_TYPE, "text/javascript; charset=utf-8"), (CACHE_CONTROL, "no-store")], body).into_response()
}

/// Changes the tool's page made to its localStorage: a name with its value, or with null when
/// it was taken away.
async fn keep_storage(state: &AppState, tool: &str, request: Request) -> Response {
    let Ok(body) = axum::body::to_bytes(request.into_body(), STORAGE_LIMIT).await else {
        return refused(StatusCode::PAYLOAD_TOO_LARGE, "too large");
    };
    let Ok(Value::Object(changed)) = serde_json::from_slice::<Value>(&body) else {
        return refused(StatusCode::BAD_REQUEST, "bad request");
    };
    let _one_at_a_time = state.relay.storage.lock().await;
    let mut kept = kept_storage(state, tool);
    for (name, value) in changed {
        match value {
            Value::String(_) => {
                kept.insert(name, value);
            }
            Value::Null => {
                kept.remove(&name);
            }
            _ => return refused(StatusCode::BAD_REQUEST, "bad request"),
        }
    }
    let text = Value::Object(kept).to_string();
    if text.len() > STORAGE_LIMIT {
        return refused(StatusCode::PAYLOAD_TOO_LARGE, "too large");
    }
    match state.store.set_meta(&storage_key(tool), &text) {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(_) => refused(StatusCode::INTERNAL_SERVER_ERROR, "storage"),
    }
}

/// The page with the scheme script and the storage script put first in its head, if it has one.
fn added(page: &[u8]) -> Vec<u8> {
    let mut page = page.to_vec();
    if let Some(at) = head_opened(&page) {
        page.splice(at..at, SCHEME_SCRIPT.iter().chain(STORAGE_SCRIPT).copied());
    }
    page
}

/// Where the opening tag of the page's head ends: `<head>` or `<head …>`, not `<header>`.
fn head_opened(page: &[u8]) -> Option<usize> {
    let mut from = 0;
    while let Some(at) = page[from..].windows(5).position(|window| window.eq_ignore_ascii_case(b"<head")).map(|found| found + from) {
        if matches!(page.get(at + 5), Some(b'>' | b' ' | b'\t' | b'\n' | b'\r')) {
            return page[at..].iter().position(|&byte| byte == b'>').map(|end| at + end + 1);
        }
        from = at + 5;
    }
    None
}

/// Done once the device is signed in no more. Until then the tool on `port` is in use.
async fn signed_out(state: AppState, device: i64, port: u16) {
    let mut sign_outs = state.sign_outs.subscribe();
    let mut check = tokio::time::interval(SOCKET_CHECK);
    while auth::device_signed_in(&state, device) {
        state.doors.origin(device, &Behind::Port(port));
        tokio::select! {
            _ = sign_outs.changed() => {}
            _ = check.tick() => {}
        }
    }
}

/// Passes the request to the tool as if it had come to the tool's own port from the
/// tool's own page, and passes the answer back as it is, but for a page, which gets the
/// scheme script.
async fn forward(state: &AppState, port: u16, device: i64, host: &str, outside: Option<&str>, mut request: Request, signed: Option<(String, String)>) -> Response {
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
    // A page that gets labdeck's script has to come whole and readable, not from the browser's
    // own copy and not compressed.
    let page = request.method() == Method::GET && request.headers().get(ACCEPT).and_then(|v| v.to_str().ok()).is_some_and(|accept| accept.contains("text/html"));
    let referer = request.headers().get(REFERER).and_then(|v| v.to_str().ok()).map(|referer| referer.replacen(outside.filter(|outside| referer.starts_with(outside)).unwrap_or(&own), &theirs, 1));
    let app_frames = signed.is_some() && framed_by_app(&request, state.config.port);
    let headers = request.headers_mut();
    if app_frames {
        headers.insert("sec-fetch-site", HeaderValue::from_static("same-site"));
    }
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
                // What is open is in use, though no request comes while it is.
                state.doors.origin(device, &Behind::Port(port));
            }
        });
    }
    let mut response = response.map(Body::new);
    // An answer that tells no length may go on for good (server-sent events): like the joined
    // sockets, it ends with the device's sign-in.
    if response.status() != StatusCode::SWITCHING_PROTOCOLS && !response.headers().contains_key(CONTENT_LENGTH) && !response.body().is_end_stream() {
        let ended = signed_out(state.clone(), device, port);
        response = response.map(|body| Body::from_stream(body.into_data_stream().take_until(ended)));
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
    // Signed in as the user (a tool with a sign-in, a port of their own), on the machine itself.
    if signed.is_some() && outside.is_none() {
        framed_from_any_port(response.headers_mut(), state.config.port);
    }
    let html = response.headers().get(CONTENT_TYPE).and_then(|v| v.to_str().ok()).is_some_and(|kind| kind.starts_with("text/html"));
    let length = response.headers().get(CONTENT_LENGTH).and_then(|v| v.to_str().ok()).and_then(|length| length.parse::<usize>().ok());
    if !(page && html && response.status() == StatusCode::OK) || response.headers().contains_key(CONTENT_ENCODING) || length.is_some_and(|length| length > PAGE_LIMIT) {
        return response;
    }
    let (mut head, body) = response.into_parts();
    let (mut read, mut rest) = (Vec::new(), body.into_data_stream());
    while let Some(part) = rest.next().await {
        let Ok(part) = part else { return refused(StatusCode::BAD_GATEWAY, "도구가 답하지 않습니다.") };
        read.extend_from_slice(&part);
        // Its length was not told, and it is larger than the script is added to: it goes on as it is.
        if read.len() > PAGE_LIMIT {
            let read = futures_util::stream::iter([Ok(read.into())]);
            return Response::from_parts(head, Body::from_stream(read.chain(rest)));
        }
    }
    let body = added(&read);
    // The page is whole now, whatever way it came.
    head.headers.remove(TRANSFER_ENCODING);
    head.headers.insert(CONTENT_LENGTH, HeaderValue::from(body.len()));
    head.headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    Response::from_parts(head, Body::from(body))
}

/// Where 8770 is taken, the Mac app has labdeck on another port of the Mac, which the server is
/// not told (see `xpra_csp`). A policy that lets labdeck's own local origin frame the page lets
/// the same names at any port; nothing else of it changes. `X-Frame-Options` cannot say that.
fn framed_from_any_port(headers: &mut HeaderMap, own: u16) {
    let own = ["localhost", "127.0.0.1", "labdeck.localhost"].map(|name| format!("http://{name}:{own}"));
    let mut widened = false;
    let policies: Vec<HeaderValue> = headers
        .get_all(CONTENT_SECURITY_POLICY)
        .iter()
        .map(|value| {
            let Ok(text) = value.to_str() else { return value.clone() };
            let policies = text.split(',').map(|policy| {
                let directives = policy.split(';').map(|directive| {
                    let mut words = directive.split_ascii_whitespace();
                    let lets_in = words.next().is_some_and(|name| name.eq_ignore_ascii_case("frame-ancestors")) && words.any(|source| own.iter().any(|own| own == source));
                    if !lets_in {
                        return directive.to_string();
                    }
                    widened = true;
                    format!("{directive} http://localhost:* http://127.0.0.1:* http://labdeck.localhost:*")
                });
                directives.collect::<Vec<_>>().join(";")
            });
            HeaderValue::from_str(&policies.collect::<Vec<_>>().join(",")).unwrap_or_else(|_| value.clone())
        })
        .collect();
    if widened {
        headers.remove(CONTENT_SECURITY_POLICY);
        for policy in policies {
            headers.append(CONTENT_SECURITY_POLICY, policy);
        }
        headers.remove(X_FRAME_OPTIONS);
    }
}

fn own_cookie(cookie: &str) -> bool {
    let mut parts = cookie.split(';');
    let name = parts.next().and_then(|pair| pair.split_once('=')).map_or("", |(name, _)| name.trim());
    !name.to_ascii_lowercase().starts_with("labdeck_") && !parts.any(|part| part.split('=').next().is_some_and(|key| key.trim().eq_ignore_ascii_case("domain")))
}
