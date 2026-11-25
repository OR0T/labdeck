//! The machine's load and the user's jobs.

use axum::extract::State;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::app::AppState;
use crate::auth::Authed;
use crate::error::ApiError;
use crate::machine;

const ALIVE_LIMIT: usize = 50;

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/machine", get(sample)).route("/api/machine/alive", post(alive))
}

async fn sample(State(state): State<AppState>, Authed(_): Authed) -> Json<Value> {
    let sample = state.machine.sample(&state).await;
    Json(serde_json::to_value(&*sample).unwrap_or(Value::Null))
}

#[derive(Deserialize)]
struct Asked {
    jobs: Vec<String>,
}

async fn alive(State(state): State<AppState>, Authed(_): Authed, Json(asked): Json<Asked>) -> Result<Json<Value>, ApiError> {
    if asked.jobs.len() > ALIVE_LIMIT {
        return Err(ApiError::bad_request("too_many", "한 번에 50개까지 물을 수 있습니다."));
    }
    let config = state.config.clone();
    let alive = tokio::task::spawn_blocking(move || asked.jobs.iter().map(|id| machine::alive(&config, id)).collect::<Vec<bool>>())
        .await
        .map_err(|_| ApiError::internal("작업 상태를 읽지 못했습니다."))?;
    Ok(Json(json!({"alive": alive})))
}
