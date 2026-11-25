use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{delete, get, patch, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::app::AppState;
use crate::auth::Authed;
use crate::error::{ApiError, Body};
use crate::tmux::ids::{PaneId, SessionId, WindowId};
use crate::tmux::list::{self, Snapshot};
use crate::tmux::{ops, TmuxError};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/tmux", get(snapshot))
        .route("/api/tmux/sessions", post(create_session))
        .route("/api/tmux/sessions/{session}", delete(delete_session))
        .route("/api/tmux/sessions/{session}/windows", post(create_window))
        .route("/api/tmux/windows/{window}", patch(rename_window).delete(delete_window))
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
    let path = std::path::Path::new(&body.path);
    if !path.is_absolute() || !path.is_dir() {
        return Err(ApiError::bad_request("bad_path", "그 폴더가 없습니다. 전체 경로로 적어 주세요."));
    }
    let id = ops::new_session(&state.tmux, &body.name, &body.path).await.map_err(tmux_error)?;
    state.hub.refresh();
    Ok((StatusCode::CREATED, Json(json!({"id": id}))))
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
