//! API for the workspaces of the Programs screen: a terminal, a display and an agent each.

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use axum::routing::{get, patch, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::app::AppState;
use crate::auth::Authed;
use crate::error::{ApiError, Body};
use crate::workspaces::{self, agent};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/programs", get(overview))
        .route("/api/programs/workspaces", post(create))
        .route("/api/programs/workspaces/{id}", patch(rename).delete(close))
        .route("/api/programs/workspaces/{id}/display", post(start_display))
        .route("/api/programs/workspaces/{id}/terminal", post(new_terminal))
        .route("/api/programs/workspaces/{id}/agent", post(start_agent).delete(end_agent))
        .route("/api/programs/workspaces/{id}/control", post(control))
        .route("/api/programs/workspaces/{id}/line", post(line))
        .route("/api/programs/workspaces/{id}/open", post(open))
        .route("/api/programs/workspaces/{id}/windows/{wid}/close", post(close_window))
        .route("/api/programs/favourites", post(add_favourite))
        .route("/api/programs/favourites/reorder", post(reorder_favourites))
        .route("/api/programs/favourites/{id}", patch(update_favourite).delete(delete_favourite))
}

/// The workspace as the page is told it.
async fn told(state: &AppState, id: &str) -> Result<Json<Value>, ApiError> {
    let found = workspaces::report(state, Some(id)).await?.pop();
    found.map(Json).ok_or_else(|| ApiError::not_found("이미 닫혔거나 없는 작업 공간입니다."))
}

/// Whether there is an xpra, the agents, the workspaces and the favourites.
async fn overview(State(state): State<AppState>, Authed(_): Authed) -> Result<Json<Value>, ApiError> {
    let availability = workspaces::availability(&state).await?;
    let installed = workspaces::Workspaces::agents(&state);
    let agents: Vec<Value> = agent::KINDS
        .iter()
        .map(|kind| json!({"kind": kind, "available": installed.contains_key(kind.name()), "path": installed.get(kind.name())}))
        .collect();
    let favourites = state
        .store
        .program_favourites()
        .map_err(|_| ApiError::internal("즐겨찾기를 불러오지 못했습니다."))?;
    Ok(Json(json!({
        "xpra": availability,
        "home": state.config.home.display().to_string(),
        "agents": agents,
        "workspaces": workspaces::report(&state, None).await?,
        "favourites": favourites,
        "old_session": workspaces::old_session(&state).await,
    })))
}

#[derive(Deserialize)]
struct NewWorkspace {
    folder: Option<String>,
    /// A line to put at the terminal's prompt, for the owner to send.
    line: Option<String>,
}

async fn create(State(state): State<AppState>, Authed(_): Authed, Body(body): Body<NewWorkspace>) -> Result<(StatusCode, Json<Value>), ApiError> {
    let workspace = workspaces::create(&state, body.folder, body.line).await?;
    Ok((StatusCode::CREATED, told(&state, &workspace.id).await?))
}

#[derive(Deserialize)]
struct Name {
    name: String,
}

async fn rename(State(state): State<AppState>, Authed(_): Authed, Path(id): Path<String>, Body(body): Body<Name>) -> Result<Json<Value>, ApiError> {
    workspaces::rename(&state, &*state.workspaces.get(&id)?, &body.name).await?;
    told(&state, &id).await
}

async fn close(State(state): State<AppState>, Authed(_): Authed, Path(id): Path<String>) -> Result<StatusCode, ApiError> {
    workspaces::close(&state, &id).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn start_display(State(state): State<AppState>, Authed(_): Authed, Path(id): Path<String>) -> Result<Json<Value>, ApiError> {
    workspaces::display_again(&state, &state.workspaces.get(&id)?)?;
    told(&state, &id).await
}

async fn new_terminal(State(state): State<AppState>, Authed(_): Authed, Path(id): Path<String>) -> Result<Json<Value>, ApiError> {
    workspaces::new_terminal(&state, &state.workspaces.get(&id)?).await?;
    told(&state, &id).await
}

#[derive(Deserialize)]
struct NewAgent {
    kind: agent::Kind,
    folder: Option<String>,
    expected: Option<String>,
    #[serde(default)]
    replace: bool,
}

async fn start_agent(State(state): State<AppState>, Authed(_): Authed, Path(id): Path<String>, Body(body): Body<NewAgent>) -> Result<Json<Value>, ApiError> {
    workspaces::start_agent(&state, &state.workspaces.get(&id)?, body.kind, body.folder, body.expected, body.replace).await?;
    told(&state, &id).await
}

#[derive(Deserialize)]
struct EndAgent {
    expected: Option<String>,
}

async fn end_agent(State(state): State<AppState>, Authed(_): Authed, Path(id): Path<String>, Query(query): Query<EndAgent>) -> Result<StatusCode, ApiError> {
    let workspace = state.workspaces.get(&id)?;
    let expected = query.expected.as_deref().filter(|s| !s.is_empty()).ok_or_else(|| {
        ApiError::conflict("agent_changed", "종료할 AI를 확인할 수 없습니다. 페이지를 새로고침한 뒤 다시 선택해 주세요.")
    })?;
    workspaces::end_agent(&state, &workspace, expected).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct Paused {
    paused: bool,
}

async fn control(State(state): State<AppState>, Authed(_): Authed, Path(id): Path<String>, Body(body): Body<Paused>) -> Result<Json<Value>, ApiError> {
    workspaces::pause(&state, &*state.workspaces.get(&id)?, body.paused).await?;
    told(&state, &id).await
}

#[derive(Deserialize)]
struct Line {
    line: String,
}

async fn line(State(state): State<AppState>, Authed(_): Authed, Path(id): Path<String>, Body(body): Body<Line>) -> Result<StatusCode, ApiError> {
    workspaces::put_line(&state, &*state.workspaces.get(&id)?, &body.line, std::time::Duration::ZERO).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct Opening {
    /// The page that asks, by a name it made up.
    viewer: String,
    /// The owner asked for it there; false when a page only connects again.
    take: bool,
}

/// The relay address (or outside tunnel) of the display.
async fn open(State(state): State<AppState>, Authed(device): Authed, Path(id): Path<String>, headers: HeaderMap, Body(body): Body<Opening>) -> Result<Response, ApiError> {
    let Some(display) = state.workspaces.display(&id).filter(|display| display.session().is_some()) else {
        return Err(ApiError::not_found("이 작업 공간의 화면이 꺼져 있습니다."));
    };
    if !display.lets(&body.viewer, body.take) {
        return Err(ApiError::conflict("taken", "다른 기기나 창에서 이 화면을 보고 있습니다."));
    }
    crate::relay::open_screen(&state, device.id, &id, &headers)
}

async fn close_window(State(state): State<AppState>, Authed(_): Authed, Path((id, wid)): Path<(String, u32)>) -> Result<StatusCode, ApiError> {
    workspaces::close_window(&state, &id, wid).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct FavouriteBody {
    name: String,
    line: String,
}

fn checked(body: &FavouriteBody) -> Result<(String, String), ApiError> {
    workspaces::check_line(&body.line)?;
    Ok((workspaces::check_name(&body.name)?, body.line.trim().to_string()))
}

async fn add_favourite(
    State(state): State<AppState>,
    Authed(_): Authed,
    Body(body): Body<FavouriteBody>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    let (name, line) = checked(&body)?;
    let fav = state
        .store
        .add_program_favourite(&name, &line)
        .map_err(|_| ApiError::internal("즐겨찾기를 저장하지 못했습니다."))?;
    Ok((StatusCode::CREATED, Json(json!({ "favourite": fav }))))
}

async fn update_favourite(
    State(state): State<AppState>,
    Authed(_): Authed,
    Path(id): Path<i64>,
    Body(body): Body<FavouriteBody>,
) -> Result<StatusCode, ApiError> {
    let (name, line) = checked(&body)?;
    let updated = state
        .store
        .update_program_favourite(id, &name, &line)
        .map_err(|_| ApiError::internal("즐겨찾기를 수정하지 못했습니다."))?;
    if !updated {
        return Err(ApiError::not_found("즐겨찾기를 찾지 못했습니다."));
    }
    Ok(StatusCode::NO_CONTENT)
}

async fn delete_favourite(
    State(state): State<AppState>,
    Authed(_): Authed,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    let deleted = state
        .store
        .delete_program_favourite(id)
        .map_err(|_| ApiError::internal("즐겨찾기를 지우지 못했습니다."))?;
    if !deleted {
        return Err(ApiError::not_found("즐겨찾기를 찾지 못했습니다."));
    }
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct ReorderBody {
    ids: Vec<i64>,
}

async fn reorder_favourites(
    State(state): State<AppState>,
    Authed(_): Authed,
    Body(body): Body<ReorderBody>,
) -> Result<StatusCode, ApiError> {
    state
        .store
        .reorder_program_favourites(&body.ids)
        .map_err(|_| ApiError::internal("순서를 저장하지 못했습니다."))?;
    Ok(StatusCode::NO_CONTENT)
}
