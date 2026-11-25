use std::sync::Arc;

use axum::extract::State;
use axum::routing::get;
use axum::{middleware, Json, Router};
use serde_json::{json, Value};

use crate::auth::{Clock, Limiter};
use crate::config::Config;
use crate::store::Store;
use crate::{api, assets, guard};

#[derive(Clone)]
pub struct AppState {
    pub config: Arc<Config>,
    pub instance: String,
    pub store: Arc<Store>,
    pub clock: Arc<dyn Clock>,
    pub limiter: Arc<Limiter>,
}

impl AppState {
    pub fn new(config: Config, instance: String, clock: Arc<dyn Clock>) -> Result<AppState, String> {
        let store = Store::open(&config.state_dir).map_err(|e| format!("cannot open the database: {e}"))?;
        Ok(AppState {
            config: Arc::new(config),
            instance,
            store: Arc::new(store),
            clock,
            limiter: Arc::new(Limiter::default()),
        })
    }
}

pub fn build(state: AppState) -> Router {
    Router::new()
        .route("/api/health", get(health))
        .merge(api::auth::routes())
        .fallback(assets::serve)
        .layer(middleware::from_fn_with_state(state.clone(), guard::check))
        .with_state(state)
}

async fn health(State(state): State<AppState>) -> Json<Value> {
    Json(json!({"app": "labdeck", "instance": state.instance}))
}
