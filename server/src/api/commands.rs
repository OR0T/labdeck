//! Commands the user saved to run again with one tap. Shared by every device.

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{delete, get};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::app::AppState;
use crate::auth::Authed;
use crate::error::{ApiError, Body};

const MAX_CHARS: usize = 500;

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/commands", get(list).post(add)).route("/api/commands/{id}", delete(remove))
}

fn db(error: rusqlite::Error) -> ApiError {
    tracing::error!(%error, "database");
    ApiError::internal("저장소를 읽지 못했습니다.")
}

async fn list(State(state): State<AppState>, Authed(_): Authed) -> Result<Json<Value>, ApiError> {
    let rows = state.store.commands().map_err(db)?;
    Ok(Json(rows.into_iter().map(|(id, text)| json!({"id": id, "text": text})).collect()))
}

#[derive(Deserialize)]
struct NewCommand {
    text: String,
}

async fn add(
    State(state): State<AppState>,
    Authed(_): Authed,
    Body(body): Body<NewCommand>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    let text = body.text.trim();
    // One line only: the terminal runs it by typing it and pressing Enter once.
    if text.is_empty() || text.chars().count() > MAX_CHARS || text.chars().any(char::is_control) {
        return Err(ApiError::bad_request("bad_command", "명령은 한 줄이어야 하고 500자를 넘을 수 없습니다."));
    }
    let id = state.store.add_command(text).map_err(db)?;
    Ok((StatusCode::CREATED, Json(json!({"id": id}))))
}

async fn remove(State(state): State<AppState>, Authed(_): Authed, Path(id): Path<String>) -> Result<StatusCode, ApiError> {
    let id: i64 = id.parse().map_err(|_| ApiError::bad_request("bad_id", "명령 번호가 올바르지 않습니다."))?;
    if state.store.delete_command(id).map_err(db)? {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::not_found("그 명령은 이미 지워졌습니다."))
    }
}
