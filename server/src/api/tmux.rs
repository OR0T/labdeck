use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, patch, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::app::AppState;
use crate::auth::Authed;
use crate::error::{ApiError, Body};
use crate::tmux::ids::{PaneId, SessionId, WindowId};
use crate::tmux::list::{self, Snapshot};
use crate::tmux::prefix::{self, Kind};
use crate::tmux::{ops, TmuxError};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/tmux", get(snapshot))
        .route("/api/tmux/sessions", post(create_session))
        .route("/api/tmux/sessions/{session}", patch(rename_session).delete(delete_session))
        .route("/api/tmux/sessions/{session}/windows", post(create_window))
        .route("/api/tmux/windows/{window}", patch(rename_window).delete(delete_window))
        .route("/api/tmux/prefix", get(prefix_keys))
        .route("/api/tmux/copied", get(copied))
        .route("/api/panes/{pane}/prefix", post(prefix))
        .route("/api/panes/{pane}/select", post(select))
        .route("/api/panes/{pane}/size", post(size))
}

pub fn tmux_error(error: TmuxError) -> ApiError {
    match error {
        TmuxError::NotFound | TmuxError::NoServer => ApiError::not_found("이미 닫혔거나 없는 대상입니다."),
        TmuxError::Failed(message) if message.contains("duplicate session") => {
            ApiError::conflict("duplicate_session", "같은 이름의 세션이 이미 있습니다.")
        }
        TmuxError::Failed(message) => {
            tracing::warn!(%message, "tmux command failed");
            ApiError::internal("tmux가 명령을 받아들이지 않았습니다.")
        }
    }
}

/// Names are shown in one line and passed to tmux, so keep them short and printable.
fn check_name(name: &str, forbidden: &[char]) -> Result<(), ApiError> {
    let bad = name.trim().is_empty()
        || name.chars().count() > 64
        || name.chars().any(|c| c.is_control() || forbidden.contains(&c));
    if bad {
        return Err(ApiError::bad_request("bad_name", "이름은 1자에서 64자 사이여야 하고 마침표와 쌍점은 쓸 수 없습니다."));
    }
    Ok(())
}

async fn snapshot(State(state): State<AppState>, Authed(_): Authed) -> Result<Json<Snapshot>, ApiError> {
    let mut snapshot = list::snapshot(&state.tmux).await.map_err(tmux_error)?;
    crate::claude::annotate(&state, &mut snapshot).await;
    Ok(Json(snapshot))
}

#[derive(Deserialize)]
struct NewSession {
    name: String,
    path: String,
}

async fn create_session(
    State(state): State<AppState>,
    Authed(_): Authed,
    Body(body): Body<NewSession>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    check_name(&body.name, &['.', ':'])?;
    // A first session has no previous working directory to suggest. Resolve only a blank
    // field here: a mistyped path must never silently start in another directory.
    let path = if body.path.is_empty() { state.config.home.as_path() } else { std::path::Path::new(&body.path) };
    if !path.is_absolute() || !path.is_dir() {
        return Err(ApiError::bad_request("bad_path", "그 폴더가 없습니다. 전체 경로로 적어 주세요."));
    }
    let path = path.to_str().ok_or_else(|| ApiError::bad_request("bad_path", "시작 폴더를 직접 입력해 주세요."))?;
    let id = ops::new_session(&state.tmux, &body.name, path).await.map_err(tmux_error)?;
    state.hub.refresh();
    // Read from now on, even when it is the first session of a new tmux server.
    state.terminals.changed();
    Ok((StatusCode::CREATED, Json(json!({"id": id}))))
}

async fn rename_session(
    State(state): State<AppState>,
    Authed(_): Authed,
    Path(session): Path<SessionId>,
    Body(body): Body<Rename>,
) -> Result<StatusCode, ApiError> {
    check_name(&body.name, &['.', ':'])?;
    ops::rename_session(&state.tmux, &session, &body.name).await.map_err(tmux_error)?;
    state.hub.refresh();
    Ok(StatusCode::NO_CONTENT)
}

async fn delete_session(
    State(state): State<AppState>,
    Authed(_): Authed,
    Path(session): Path<SessionId>,
) -> Result<StatusCode, ApiError> {
    ops::kill_session(&state.tmux, &session).await.map_err(tmux_error)?;
    state.hub.refresh();
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct NewWindow {
    from_pane: Option<PaneId>,
}

async fn create_window(
    State(state): State<AppState>,
    Authed(_): Authed,
    Path(session): Path<SessionId>,
    Body(body): Body<NewWindow>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    let path = match &body.from_pane {
        Some(pane) => Some(ops::pane_path(&state.tmux, pane).await.map_err(tmux_error)?),
        None => None,
    };
    let id = ops::new_window(&state.tmux, &session, path.as_deref()).await.map_err(tmux_error)?;
    state.hub.refresh();
    Ok((StatusCode::CREATED, Json(json!({"id": id}))))
}

#[derive(Deserialize)]
struct Rename {
    name: String,
}

async fn rename_window(
    State(state): State<AppState>,
    Authed(_): Authed,
    Path(window): Path<WindowId>,
    Body(body): Body<Rename>,
) -> Result<StatusCode, ApiError> {
    check_name(&body.name, &[])?;
    ops::rename_window(&state.tmux, &window, &body.name).await.map_err(tmux_error)?;
    state.hub.refresh();
    Ok(StatusCode::NO_CONTENT)
}

async fn delete_window(
    State(state): State<AppState>,
    Authed(_): Authed,
    Path(window): Path<WindowId>,
) -> Result<StatusCode, ApiError> {
    ops::kill_window(&state.tmux, &window).await.map_err(tmux_error)?;
    state.hub.refresh();
    Ok(StatusCode::NO_CONTENT)
}

async fn prefix_keys(State(state): State<AppState>, Authed(_): Authed) -> Result<Json<Value>, ApiError> {
    Ok(Json(json!({"keys": prefix::keys(&state.tmux).await.map_err(tmux_error)?})))
}

/// The text tmux has just copied, for the clipboard of the device that selected it.
async fn copied(State(state): State<AppState>, Authed(_): Authed) -> Json<Value> {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_secs() as i64);
    Json(json!({"text": ops::just_copied(&state.tmux, now).await}))
}

#[derive(Deserialize)]
struct Pressed {
    key: String,
    #[serde(default)]
    confirmed: bool,
}

/// A key pressed after the prefix: what the user's own table binds it to decides what happens.
async fn prefix(State(state): State<AppState>, Authed(_): Authed, Path(pane): Path<PaneId>, Body(pressed): Body<Pressed>) -> Result<Json<Value>, ApiError> {
    // Asked first so a pane that is gone is told as such, whatever the key.
    ops::pane_path(&state.tmux, &pane).await.map_err(tmux_error)?;
    let table = state.tmux.run(&["list-keys", "-T", "prefix"]).await.map_err(tmux_error)?;
    let answer = |did: &str, command: &str, repeat: bool| Ok(Json(json!({"did": did, "command": command, "repeat": repeat})));
    let Some(binding) = prefix::find(&table, &pressed.key) else {
        return answer("unbound", "", false);
    };
    let name = binding.command.split_whitespace().next().unwrap_or_default();
    match prefix::kind(&binding.command) {
        Kind::Panes => answer("panes", name, false),
        Kind::Leave => answer("leave", name, false),
        Kind::Unsupported => answer("unsupported", name, false),
        Kind::Confirm(command) if !pressed.confirmed => answer("confirm", &command, false),
        Kind::Confirm(command) => {
            prefix::run(&state.tmux, &pane, &command).await.map_err(tmux_error)?;
            answer("ran", &command, false)
        }
        Kind::Run => {
            prefix::run(&state.tmux, &pane, &binding.command).await.map_err(tmux_error)?;
            answer("ran", &binding.command, binding.repeat)
        }
    }
}

async fn select(State(state): State<AppState>, Authed(_): Authed, Path(pane): Path<PaneId>) -> Result<StatusCode, ApiError> {
    prefix::select(&state.tmux, &pane).await.map_err(tmux_error)?;
    Ok(StatusCode::NO_CONTENT)
}

/// The most columns or rows a pane is ever given.
const MAX_CELLS: u32 = 1000;

#[derive(Deserialize)]
struct Size {
    width: Option<u32>,
    height: Option<u32>,
}

/// Gives a pane a width or a height. tmux takes or gives the difference from the pane beside
/// it, which is what moving the line between the two is.
async fn size(State(state): State<AppState>, Authed(_): Authed, Path(pane): Path<PaneId>, Json(body): Json<Size>) -> Result<StatusCode, ApiError> {
    let (flag, cells) = match (body.width, body.height) {
        (Some(cells), None) => ("-x", cells),
        (None, Some(cells)) => ("-y", cells),
        _ => return Err(ApiError::bad_request("bad_size", "너비나 높이 중 하나를 정해 주세요.")),
    };
    if !(1..=MAX_CELLS).contains(&cells) {
        return Err(ApiError::bad_request("bad_size", "크기가 범위를 벗어났습니다."));
    }
    state.tmux.run(&["resize-pane", "-t", pane.as_str(), flag, &cells.to_string()]).await.map_err(tmux_error)?;
    Ok(StatusCode::NO_CONTENT)
}
