use std::time::Duration;

use axum::extract::{Path, Query, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::api::tmux::tmux_error;
use crate::app::AppState;
use crate::auth::Authed;
use crate::claude::{self, transcript, Info};
use crate::error::{ApiError, Body};
use crate::tmux::ids::PaneId;
use crate::tmux::ops;

const MAX_MESSAGE_CHARS: usize = 100_000;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/panes/{pane}/conversation", get(conversation))
        .route("/api/panes/{pane}/conversation/image", get(image))
        .route("/api/panes/{pane}/message", post(message))
        .route("/api/panes/{pane}/keys", post(keys))
        .route("/api/panes/{pane}/mode", get(mode))
        .route("/api/panes/{pane}/commands", get(commands))
}

#[derive(Deserialize)]
struct PageQuery {
    before: Option<u64>,
    limit: Option<usize>,
}

async fn conversation(
    State(state): State<AppState>,
    Authed(_): Authed,
    Path(pane): Path<PaneId>,
    Query(query): Query<PageQuery>,
) -> Result<Json<Value>, ApiError> {
    let Some(info) = claude::inspect(&state, &pane).await else {
        return Ok(Json(json!({"available": false, "state": null, "items": [], "before": null})));
    };
    let limit = query.limit.unwrap_or(50).clamp(1, 200);
    let path = info.located.transcript.clone();
    let page = tokio::task::spawn_blocking(move || transcript::read_tail(&path, query.before, limit))
        .await
        .map_err(|_| ApiError::internal("대화 기록을 읽지 못했습니다."))?
        .map_err(|error| {
            tracing::warn!(%error, "cannot read a transcript");
            ApiError::internal("대화 기록을 읽지 못했습니다.")
        })?;
    Ok(Json(json!({"available": true, "state": info.state.as_str(), "items": page.items, "before": page.before})))
}

#[derive(Deserialize)]
struct ImageQuery {
    at: u64,
    block: usize,
    part: Option<usize>,
}

/// One picture of the conversation, from the place an item named.
async fn image(State(state): State<AppState>, Authed(_): Authed, Path(pane): Path<PaneId>, Query(query): Query<ImageQuery>) -> Result<Response, ApiError> {
    let gone = || ApiError::not_found("그림을 찾을 수 없습니다.");
    let info = claude::inspect(&state, &pane).await.ok_or_else(gone)?;
    let path = info.located.transcript.clone();
    let (kind, bytes) = tokio::task::spawn_blocking(move || transcript::image(&path, query.at, query.block, query.part))
        .await
        .ok()
        .flatten()
        .ok_or_else(gone)?;
    Ok(([(header::CONTENT_TYPE, kind), (header::X_CONTENT_TYPE_OPTIONS, "nosniff".into()), (header::CACHE_CONTROL, "private, max-age=3600".into())], bytes).into_response())
}

/// The session in the pane, or the reason nothing may be sent to it.
async fn agent(state: &AppState, pane: &PaneId) -> Result<Info, ApiError> {
    claude::inspect(state, pane)
        .await
        .ok_or_else(|| ApiError::conflict("agent_gone", "이 pane에서 Claude Code가 끝났습니다. 터미널로 확인해 주세요."))
}

/// Refuses when Claude Code is waiting for a choice. The transcript shows a permission
/// prompt only after it has been quiet for a while, so the screen is read every time.
async fn typeable(state: &AppState, pane: &PaneId) -> Result<(), ApiError> {
    let info = agent(state, pane).await?;
    let screen = state.tmux.run(&["capture-pane", "-p", "-t", pane.as_str()]).await.map_err(tmux_error)?;
    if info.state.needs_terminal() || claude::status::has_menu(&screen) {
        return Err(ApiError::conflict("needs_terminal", "Claude가 선택을 기다리고 있습니다. 터미널에서 답해 주세요."));
    }
    Ok(())
}

#[derive(Deserialize)]
struct Message {
    text: String,
}

async fn message(
    State(state): State<AppState>,
    Authed(_): Authed,
    Path(pane): Path<PaneId>,
    Body(body): Body<Message>,
) -> Result<StatusCode, ApiError> {
    if body.text.trim().is_empty() {
        return Err(ApiError::bad_request("empty", "보낼 글이 없습니다."));
    }
    if body.text.chars().count() > MAX_MESSAGE_CHARS {
        return Err(ApiError::bad_request("too_long", "글이 너무 깁니다. 10만 자 아래로 줄여 주세요."));
    }
    // Checked again right here: what the app last saw may be seconds old, and text pasted
    // into a menu or a bare shell would be taken as an answer or a command.
    typeable(&state, &pane).await?;
    ops::paste(&state.tmux, &pane, &body.text).await.map_err(tmux_error)?;
    // Claude Code takes a moment to absorb a paste; an Enter sent with it can be swallowed.
    tokio::time::sleep(Duration::from_millis(150)).await;
    ops::send_key(&state.tmux, &pane, "Enter").await.map_err(tmux_error)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct Key {
    key: String,
}

async fn keys(
    State(state): State<AppState>,
    Authed(_): Authed,
    Path(pane): Path<PaneId>,
    Body(body): Body<Key>,
) -> Result<StatusCode, ApiError> {
    let key = match body.key.as_str() {
        "escape" => "Escape",
        "shift-tab" => "BTab",
        _ => return Err(ApiError::bad_request("bad_key", "보낼 수 없는 키입니다.")),
    };
    // Escape only cancels. Shift-Tab inside a permission menu picks "allow for the session".
    if key == "Escape" {
        agent(&state, &pane).await?;
    } else {
        typeable(&state, &pane).await?;
    }
    ops::send_key(&state.tmux, &pane, key).await.map_err(tmux_error)?;
    Ok(StatusCode::NO_CONTENT)
}

/// The mode Claude Code shows under its input box; none where no Claude Code runs.
async fn mode(State(state): State<AppState>, Authed(_): Authed, Path(pane): Path<PaneId>) -> Json<Value> {
    if claude::inspect(&state, &pane).await.is_none() {
        return Json(json!({"mode": null}));
    }
    let screen = state.tmux.run(&["capture-pane", "-p", "-t", pane.as_str()]).await.unwrap_or_default();
    Json(json!({"mode": claude::status::mode(&screen)}))
}

/// What can follow a slash in a message to the session in this pane.
async fn commands(State(state): State<AppState>, Authed(_): Authed, Path(pane): Path<PaneId>) -> Json<Value> {
    let folder = state.tmux.run(&["display-message", "-p", "-t", pane.as_str(), "#{pane_current_path}"]).await.ok();
    let folder = folder.map(|out| std::path::PathBuf::from(out.trim_end_matches('\n'))).filter(|path| path.is_absolute());
    let claude_dir = state.config.claude_dir.clone();
    let found = tokio::task::spawn_blocking(move || claude::commands::find(&claude_dir, folder.as_deref())).await.unwrap_or_default();
    Json(json!(found))
}
