use std::sync::Arc;

use axum::extract::State;
use axum::routing::get;
use axum::{middleware, Json, Router};
use serde_json::{json, Value};

use crate::config::Config;
use crate::{assets, guard};

#[derive(Clone)]
pub struct AppState {
    pub config: Arc<Config>,
    pub instance: String,
}

pub fn build(state: AppState) -> Router {
    Router::new()
        .route("/api/health", get(health))
        .fallback(assets::serve)
        .layer(middleware::from_fn_with_state(state.clone(), guard::check))
        .with_state(state)
}

async fn health(State(state): State<AppState>) -> Json<Value> {
    Json(json!({"app": "labdeck", "instance": state.instance}))
}
