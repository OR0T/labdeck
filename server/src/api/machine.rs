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
    Router::new().route("/api/machine", get(sample)).route("/api/machine/alive", post(alive)).route("/api/machine/homes", get(homes).post(homes_anew)).route("/api/usage", get(usage))
}

async fn sample(State(state): State<AppState>, Authed(_): Authed) -> Json<Value> {
    let sample = state.machine.sample(&state).await;
    Json(serde_json::to_value(&*sample).unwrap_or(Value::Null))
}

/// How much every account's home takes up. Looking is what starts the count, once a day.
async fn homes(State(state): State<AppState>, Authed(_): Authed) -> Json<machine::homes::Shown> {
    Json(state.homes.shown(&state, false))
}

async fn homes_anew(State(state): State<AppState>, Authed(_): Authed) -> Json<machine::homes::Shown> {
    Json(state.homes.shown(&state, true))
}

/// How much of the user's AI subscriptions is used.
async fn usage(State(state): State<AppState>, Authed(_): Authed) -> Json<Value> {
    let now = state.clock.now();
    let (home, kept) = (state.config.account.clone(), state.config.state_dir.clone());
    let read = tokio::task::spawn_blocking(move || [crate::usage::claude(&kept, &home, now), crate::usage::codex(&home, now)]);
    let mut tools: Vec<crate::usage::Tool> = read.await.map(|found| found.into_iter().flatten().collect()).unwrap_or_default();
    tools.extend(crate::usage::antigravity(&state, now));
    Json(json!({"tools": tools}))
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
    let alive = tokio::task::spawn_blocking(move || machine::alive(&config, &asked.jobs))
        .await
        .map_err(|_| ApiError::internal("작업 상태를 읽지 못했습니다."))?;
    Ok(Json(json!({"alive": alive})))
}
