//! The review servers the user has running.

use axum::body::Bytes;
use axum::extract::State;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::app::AppState;
use crate::auth::Authed;
use crate::error::ApiError;
use crate::reviews::{self, Review};
use crate::start;

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/reviews", get(list)).route("/api/reviews/start", post(begin))
}

async fn list(State(state): State<AppState>, Authed(_): Authed) -> Json<Vec<Review>> {
    Json(reviews::list(state.config.clone(), state.tools.clone(), state.reviews.clone(), state.clock.now()).await)
}

#[derive(Deserialize, Default)]
struct Wanted {
    /// Only the tool of this group; every one when absent.
    title: Option<String>,
}

/// Starts the review tools labdeck starts that are not running, on their own: they go on when
/// labdeck restarts. A reader is started from the Papers screen instead. Answers the tools
/// started now and those started lately, which may still be coming up, so the screen keeps looking.
async fn begin(State(state): State<AppState>, Authed(_): Authed, body: Bytes) -> Result<Json<Value>, ApiError> {
    let wanted: Wanted = if body.is_empty() {
        Wanted::default()
    } else {
        serde_json::from_slice(&body).map_err(|_| ApiError::bad_request("bad_request", "요청 형식이 올바르지 않습니다."))?
    };
    let (config, tools) = (state.config.clone(), state.tools.clone());
    let running = tokio::task::spawn_blocking(move || reviews::find(&config, &tools)).await.unwrap_or_default();
    let mut started = Vec::new();
    for (index, tool) in state.tools.iter().enumerate() {
        let Some(how) = tool.start.as_ref().filter(|_| tool.send.is_none()) else { continue };
        if wanted.title.as_ref().is_some_and(|title| *title != tool.title) || running.iter().any(|(found, _)| *found == index) {
            continue;
        }
        let command = start::command(how, &state.config.account);
        if command.is_file() && (start::lately(&command) || start::run(how, &command)) {
            started.push(tool.name.clone());
        }
    }
    Ok(Json(json!({"started": started})))
}
