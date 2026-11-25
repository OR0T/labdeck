//! The review servers the user has running.

use axum::extract::State;
use axum::routing::get;
use axum::{Json, Router};

use crate::app::AppState;
use crate::auth::Authed;
use crate::reviews::{self, Review};

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/reviews", get(list))
}

async fn list(State(state): State<AppState>, Authed(_): Authed) -> Json<Vec<Review>> {
    Json(reviews::list(state.config.clone(), state.tools.clone(), state.reviews.clone(), state.clock.now()).await)
}
