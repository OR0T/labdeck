//! The windows of the desktop, kept for the account: which are open, where, and in what order.
//! The server only keeps them; what they mean is the app's.

use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::get;
use axum::{Json, Router};
use serde_json::{json, Value};

use crate::app::AppState;
use crate::auth::Authed;
use crate::error::{ApiError, Body};

/// Far more than a screen full of windows needs.
const LIMIT: usize = 64 * 1024;

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/desk", get(read).put(keep))
}

fn storage() -> ApiError {
    ApiError::internal("저장소를 쓰지 못했습니다.")
}

async fn read(State(state): State<AppState>, Authed(_): Authed) -> Result<Json<Value>, ApiError> {
    let kept = state.store.meta("desk").map_err(|_| storage())?;
    let desk = kept.and_then(|text| serde_json::from_str::<Value>(&text).ok()).unwrap_or(Value::Null);
    Ok(Json(json!({"desk": desk})))
}

async fn keep(State(state): State<AppState>, Authed(_): Authed, Body(body): Body<Value>) -> Result<StatusCode, ApiError> {
    let desk = &body["desk"];
    let text = desk.to_string();
    if !desk["windows"].is_array() || text.len() > LIMIT {
        return Err(ApiError::bad_request("bad_desk", "창 배치를 저장할 수 없습니다."));
    }
    state.store.set_meta("desk", &text).map_err(|_| storage())?;
    Ok(StatusCode::NO_CONTENT)
}
