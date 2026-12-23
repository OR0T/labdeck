//! The paper library and the notes written on its PDFs.

use std::path::PathBuf;
use std::time::Duration;

use axum::extract::{DefaultBodyLimit, Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::app::AppState;
use crate::auth::Authed;
use crate::error::{ApiError, Body};
use crate::tools::{at, fill};
use crate::{papers, reviews, sunlight};

const NOTES_LIMIT: usize = 16 * 1024 * 1024;
/// What Sunlight itself accepts.
const SEND_LIMIT: u64 = 300 * 1024 * 1024;
const SEND_WAIT: Duration = Duration::from_secs(120);

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/papers", get(list))
        .route("/api/papers/notes", get(notes).put(save).layer(DefaultBodyLimit::max(NOTES_LIMIT)))
        .route("/api/papers/send", post(send))
        .route("/api/papers/reader/start", post(start))
        .route("/api/papers/reader/launch", post(launch))
}

#[derive(Deserialize)]
struct Opening {
    port: u16,
    /// Where in the reader to land, as the tool's own address.
    path: String,
}

/// Every byte but the unreserved ones written as `%XX`, for a query value.
fn escaped(text: &str) -> String {
    text.bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (byte as char).to_string(),
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

/// For a reader whose pages a browser opens only once signed in: an address that signs the
/// browser in, made for this one opening. Answers 404 for a reader that needs none, whose
/// pages are opened as they are.
async fn launch(State(state): State<AppState>, Authed(_): Authed, Body(wanted): Body<Opening>) -> Result<Json<Value>, ApiError> {
    let readers = reviews::readers(state.config.clone(), state.tools.clone()).await;
    let Some((tool, port)) = readers.into_iter().find(|(_, port)| *port == wanted.port) else {
        return Err(ApiError::new(StatusCode::NOT_FOUND, "no_reader", "이 포트에는 돌고 있는 리더가 없습니다."));
    };
    let Some(launch) = &tool.launch else {
        return Err(ApiError::new(StatusCode::NOT_FOUND, "no_launch", "이 리더는 바로 열립니다."));
    };
    if !wanted.path.starts_with('/') || wanted.path.starts_with("//") {
        return Err(ApiError::bad_request("bad_path", "열 곳이 올바르지 않습니다."));
    }
    // Without its secret file it is a copy that has no sign-in (Sunlight before 1.8).
    let secret = tool.secret(&state.config.account);
    if secret.is_empty() {
        return Err(ApiError::new(StatusCode::NOT_FOUND, "no_launch", "이 리더는 바로 열립니다."));
    }
    let answer = reviews::post_empty(port, &launch.path, &secret).await;
    let Some(url) = answer.as_ref().and_then(|answer| at(answer, &launch.url).as_str()).filter(|url| url.starts_with("http://")) else {
        return Err(ApiError::new(StatusCode::BAD_GATEWAY, "reader_failed", "리더가 열 주소를 주지 않았습니다."));
    };
    let url = match &launch.next {
        Some(next) if wanted.path != "/" => format!("{url}{}{next}={}", if url.contains('?') { '&' } else { '?' }, escaped(&wanted.path)),
        _ => url.to_string(),
    };
    // Where the reader's pages may be held in a frame (Sunlight's `frame_ancestors` in config.ini):
    // asked under the host name it serves them at, as the relay does.
    let site = launch.home.as_ref().and_then(|home| answer.as_ref().and_then(|answer| at(answer, home).as_str()));
    let site = site.and_then(|site| site.strip_prefix("http://")).map(|site| site.trim_end_matches('/'));
    let frames = match site {
        Some(site) if site.bytes().all(|b| b.is_ascii_alphanumeric() || b"-.:".contains(&b)) => reviews::frame_ancestors(port, site, &secret).await.unwrap_or_default(),
        _ => Vec::new(),
    };
    // A running Sunlight that does not let labdeck frame it: the line is written for its next
    // start, and the screen says to restart it.
    let mut after_restart = Vec::new();
    if tool.name == "sunlight" && state.config.sunlight_site.is_some() {
        let missing: Vec<String> = sunlight::all_origins(&state.config).into_iter().filter(|origin| !frames.contains(origin)).collect();
        if !missing.is_empty() && sunlight::allow_frames(&state.config.account, &sunlight::all_origins(&state.config)).is_ok() {
            after_restart = missing;
        }
    }
    Ok(Json(json!({"url": url, "port": port, "frames": frames, "after_restart": after_restart})))
}

#[derive(Deserialize)]
struct Target {
    path: Option<PathBuf>,
}

fn blocking<T>(joined: Result<T, tokio::task::JoinError>) -> Result<T, ApiError> {
    joined.map_err(|_| ApiError::internal("논문을 읽지 못했습니다."))
}

/// The PDF the request names; anything else, or outside the library, is not found.
async fn paper(state: &AppState, target: Target) -> Result<PathBuf, ApiError> {
    let path = target.path.ok_or_else(|| ApiError::bad_request("bad_path", "path가 필요합니다."))?;
    let dir = state.config.papers_dir.clone();
    blocking(tokio::task::spawn_blocking(move || papers::resolve(&dir, &path)).await)?.ok_or_else(|| ApiError::not_found("그런 논문이 없습니다."))
}

async fn list(State(state): State<AppState>, Authed(_): Authed) -> Result<Json<Value>, ApiError> {
    let dir = state.config.papers_dir.clone();
    let (folder, mut found) = blocking(tokio::task::spawn_blocking(move || papers::list(&dir)).await)?;
    let reader = reviews::readers(state.config.clone(), state.tools.clone()).await.into_iter().next();
    // Which of them the reader tool already has.
    let name = reader.as_ref().map(|(tool, _)| tool.name.clone()).or_else(|| state.tools.iter().find(|tool| tool.send.is_some()).map(|tool| tool.name.clone()));
    if let Some(sent) = name.and_then(|name| state.store.links(&name).ok()) {
        let sent: std::collections::HashMap<String, String> = sent.into_iter().collect();
        for paper in &mut found {
            paper.reader_id = paper.path.to_str().and_then(|path| sent.get(path)).cloned();
        }
    }
    let can_start = reader.is_none() && (startable(&state).is_some() || sets_up_sunlight(&state).is_some());
    // What labdeck is doing to Sunlight before it starts it, or why it could not install it.
    let (preparing, setup_error) = match sunlight::phase(&state.config.account) {
        Some(sunlight::Phase::Installing) => (Some("install"), None),
        Some(sunlight::Phase::Updating) => (Some("update"), None),
        Some(sunlight::Phase::Failed(why)) => (None, Some(why)),
        None => (None, None),
    };
    Ok(Json(json!({"folder": folder, "papers": found, "reader": reader.map(|(_, port)| port), "can_start": can_start, "preparing": preparing, "setup_error": setup_error})))
}

async fn notes(State(state): State<AppState>, Authed(_): Authed, Query(target): Query<Target>) -> Result<Json<Value>, ApiError> {
    let pdf = paper(&state, target).await?;
    read_notes(papers::notes_file(&pdf)).await
}

#[derive(Deserialize)]
pub struct Notes {
    version: u64,
    rev: u64,
    pages: serde_json::Map<String, Value>,
}

async fn read_notes(file: PathBuf) -> Result<Json<Value>, ApiError> {
    Ok(Json(blocking(tokio::task::spawn_blocking(move || papers::read_notes(&file)).await)?))
}

/// One save at a time, so two devices cannot both pass the revision check.
static SAVING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

async fn save_notes(file: PathBuf, sent: Notes) -> Result<Json<Value>, ApiError> {
    if sent.version != 1 {
        return Err(ApiError::bad_request("bad_request", "요청 형식이 올바르지 않습니다."));
    }
    let _one = SAVING.lock().await;
    let tag = hex::encode(rand::random::<[u8; 4]>());
    let stored = tokio::task::spawn_blocking(move || papers::save_notes(&file, sent.rev, &Value::Object(sent.pages), &tag));
    match blocking(stored.await)? {
        Ok(Some(rev)) => Ok(Json(json!({"rev": rev}))),
        Ok(None) => Err(ApiError::conflict("stale", "다른 기기에서 필기가 바뀌었습니다.")),
        Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => {
            Err(ApiError::new(StatusCode::FORBIDDEN, "forbidden", "이 폴더에 쓸 권한이 없습니다."))
        }
        Err(_) => Err(ApiError::internal("필기를 저장하지 못했습니다.")),
    }
}

async fn save(State(state): State<AppState>, Authed(_): Authed, Query(target): Query<Target>, Body(sent): Body<Notes>) -> Result<Json<Value>, ApiError> {
    let pdf = paper(&state, target).await?;
    save_notes(papers::notes_file(&pdf), sent).await
}

/// The reader tool that labdeck could start now: none runs, and its program is there. Where
/// labdeck sets Sunlight up, one installed for every user is started where the administrator put it.
fn startable(state: &AppState) -> Option<(crate::tools::Start, PathBuf)> {
    state.tools.iter().filter(|tool| tool.send.is_some()).find_map(|tool| {
        let start = tool.start.clone()?;
        let command = match start.command.strip_prefix("~/") {
            Some(rest) => state.config.account.join(rest),
            None => PathBuf::from(&start.command),
        };
        let shared = (tool.name == "sunlight" && state.config.sunlight_site.is_some()).then(|| PathBuf::from(sunlight::SYSTEM));
        let command = std::iter::once(command).chain(shared).find(|command| command.is_file())?;
        Some((start, command))
    })
}

/// Where labdeck takes Sunlight from when it is to set it up here: the setting allows it, and
/// Sunlight is a tool labdeck starts.
pub(crate) fn sets_up_sunlight(state: &AppState) -> Option<String> {
    let site = state.config.sunlight_site.clone()?;
    state.tools.iter().any(|tool| tool.name == "sunlight" && tool.send.is_some() && tool.start.is_some()).then_some(site)
}

/// When each reader program was last started, so a second press while it comes up starts no
/// second one.
static STARTED: std::sync::Mutex<std::collections::BTreeMap<PathBuf, std::time::Instant>> = std::sync::Mutex::new(std::collections::BTreeMap::new());
const START_WAIT: Duration = Duration::from_secs(20);

fn started_lately(command: &std::path::Path) -> bool {
    let last = STARTED.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    last.get(command).is_some_and(|at| at.elapsed() < START_WAIT)
}

/// Starts the reader program on its own, so it goes on when labdeck restarts.
fn run_start(start: &crate::tools::Start, command: &std::path::Path) -> bool {
    use std::os::unix::process::CommandExt;
    use std::process::Stdio;
    let mut last = STARTED.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if last.get(command).is_some_and(|at| at.elapsed() < START_WAIT) {
        return true;
    }
    let mut program = std::process::Command::new(command);
    program.args(&start.args).envs(&start.env).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    if let Some(folder) = command.parent() {
        program.current_dir(folder);
    }
    // SAFETY: setsid is async-signal-safe and takes no arguments.
    unsafe {
        program.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    let Ok(mut child) = program.spawn() else { return false };
    last.insert(command.to_path_buf(), std::time::Instant::now());
    // Waited for, so it leaves no dead process behind when it ends.
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    true
}

/// Starts the reader tool, on its own: it goes on when labdeck restarts.
async fn start(State(state): State<AppState>, Authed(_): Authed) -> Result<Json<Value>, ApiError> {
    if !reviews::readers(state.config.clone(), state.tools.clone()).await.is_empty() {
        return Ok(Json(json!({"started": false})));
    }
    let installed = startable(&state);
    if installed.as_ref().is_some_and(|(_, command)| started_lately(command)) {
        return Ok(Json(json!({"started": false})));
    }
    // Sunlight is installed first when it is not, or brought up to date, which takes a while:
    // the screen looks until it listens, or until the list says why it could not be installed.
    if let Some(site) = sets_up_sunlight(&state) {
        let home = state.config.account.clone();
        if !sunlight::begin(&home) {
            return Ok(Json(json!({"started": false})));
        }
        let port = state.config.port;
        std::thread::spawn(move || {
            if sunlight::prepare(&home, port, &site) {
                if let Some((start, command)) = startable(&state) {
                    run_start(&start, &command);
                }
            }
        });
        return Ok(Json(json!({"started": true})));
    }
    let Some((start, command)) = installed else {
        return Err(ApiError::new(StatusCode::NOT_FOUND, "no_reader", "시작할 수 있는 리더가 없습니다."));
    };
    if !run_start(&start, &command) {
        return Err(ApiError::internal("리더를 시작하지 못했습니다."));
    }
    Ok(Json(json!({"started": true})))
}

/// Hands the PDF to the running reader tool and tells where it opens there.
async fn send(State(state): State<AppState>, Authed(_): Authed, Query(target): Query<Target>) -> Result<Json<Value>, ApiError> {
    let pdf = paper(&state, target).await?;
    let Some((tool, port)) = reviews::readers(state.config.clone(), state.tools.clone()).await.into_iter().next() else {
        return Err(ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "no_reader", "돌고 있는 리더가 없습니다."));
    };
    let secret = tool.secret(&state.config.account);
    let Some(to) = tool.send else { return Err(ApiError::internal("리더에 보낼 수 없습니다.")) };
    // A paper the reader was given before, and still has, is opened as it is there.
    let path = pdf.to_string_lossy().into_owned();
    if let (Some(check), Ok(Some(id))) = (&to.check, state.store.linked(&tool.name, &path)) {
        if reviews::answers(port, &fill(check, &id), &secret).await {
            return Ok(Json(json!({"port": port, "path": fill(&to.open, &id), "sent": false})));
        }
    }
    let size = tokio::fs::metadata(&pdf).await.map_or(0, |meta| meta.len());
    if size > SEND_LIMIT {
        return Err(ApiError::new(StatusCode::PAYLOAD_TOO_LARGE, "too_large", "300 MiB보다 큰 논문은 보낼 수 없습니다."));
    }
    // One at a time: a second press while the first is still going would send it twice.
    let Ok(_one) = state.sending.try_lock() else {
        return Err(ApiError::conflict("busy", "이미 논문을 보내는 중입니다."));
    };
    let boundary = format!("labdeck-{}", hex::encode(rand::random::<[u8; 16]>()));
    // The name goes inside quotes on one header line.
    let name: String = pdf.file_name().unwrap_or_default().to_string_lossy().chars().map(|c| if c == '"' { '\'' } else { c }).filter(|c| !c.is_control()).collect();
    let before = format!(
        "--{boundary}\r\nContent-Disposition: form-data; name=\"{}\"; filename=\"{name}\"\r\nContent-Type: application/pdf\r\n\r\n",
        to.field.replace('"', "")
    );
    let after = format!("\r\n--{boundary}--\r\n");
    let answer = reviews::post_file(port, &to.path, &secret, &format!("multipart/form-data; boundary={boundary}"), &before, &pdf, size, &after, SEND_WAIT).await;
    let id = answer.as_ref().map(|answer| at(answer, &to.id)).and_then(|id| id.as_str().map(str::to_string).or_else(|| id.as_u64().map(|id| id.to_string())));
    let Some(id) = id else {
        return Err(ApiError::new(StatusCode::BAD_GATEWAY, "reader_failed", "리더가 논문을 받지 않았습니다."));
    };
    let _ = state.store.link(&tool.name, &id, &path);
    Ok(Json(json!({"port": port, "path": fill(&to.open, &id), "sent": true})))
}
