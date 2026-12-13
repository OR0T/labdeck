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
        .route("/api/panes/{pane}/menu", get(menu).post(answer))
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

async fn screen_menu(state: &AppState, pane: &PaneId) -> Result<Option<claude::menu::Menu>, ApiError> {
    let screen = state.tmux.run(&["capture-pane", "-p", "-t", pane.as_str()]).await.map_err(tmux_error)?;
    Ok(claude::menu::parse(&screen))
}

/// The menu Claude Code waits on in this pane, read off its screen; null when there is none.
async fn menu(State(state): State<AppState>, Authed(_): Authed, Path(pane): Path<PaneId>) -> Result<Json<Value>, ApiError> {
    if claude::inspect(&state, &pane).await.is_none() {
        return Ok(Json(json!({"menu": null})));
    }
    Ok(Json(json!({"menu": screen_menu(&state, &pane).await?})))
}

#[derive(Deserialize)]
struct Answer {
    number: Option<u32>,
    label: Option<String>,
    #[serde(default)]
    next: bool,
}

/// Takes a choice of the menu on screen: its number, sent only while that number still
/// carries the label the app showed, so a tap made on an older screen never lands on another
/// choice; or, with `next`, the → that leaves a check-box question. Gives the menu after it.
async fn answer(
    State(state): State<AppState>,
    Authed(_): Authed,
    Path(pane): Path<PaneId>,
    Body(body): Body<Answer>,
) -> Result<Json<Value>, ApiError> {
    agent(&state, &pane).await?;
    let moved = || ApiError::conflict("needs_terminal", "화면의 선택지가 바뀌었습니다. 터미널에서 확인해 주세요.");
    let _one = state.answering.lock().await;
    let shown = screen_menu(&state, &pane).await?.ok_or_else(moved)?;
    let key = if body.next {
        if !shown.next {
            return Err(moved());
        }
        "Right".to_string()
    } else {
        let (Some(number), Some(label)) = (body.number, body.label.as_deref()) else {
            return Err(ApiError::bad_request("bad_choice", "고를 번호와 이름이 없습니다."));
        };
        let choice = shown.choices.iter().find(|c| c.number == number && c.label == label).ok_or_else(moved)?;
        if choice.typed || number > 9 {
            return Err(ApiError::conflict("needs_terminal", "이 선택지는 터미널에서 답해 주세요."));
        }
        number.to_string()
    };
    ops::send_key(&state.tmux, &pane, &key).await.map_err(tmux_error)?;
    // Claude Code redraws a moment after the key.
    tokio::time::sleep(Duration::from_millis(300)).await;
    Ok(Json(json!({"menu": screen_menu(&state, &pane).await?})))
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
