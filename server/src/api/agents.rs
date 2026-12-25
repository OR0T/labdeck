//! What every Claude Code session of the account does. It only reads.

use axum::extract::State;
use axum::routing::get;
use axum::{Json, Router};
use serde_json::{json, Value};

use crate::app::AppState;
use crate::auth::Authed;
use crate::claude::overview;

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/agents", get(sessions))
}

async fn sessions(State(state): State<AppState>, Authed(_): Authed) -> Json<Value> {
    Json(json!({"sessions": overview::sessions(&state).await}))
}
