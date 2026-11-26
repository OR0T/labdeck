use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::get;
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::app::AppState;
use crate::auth::Authed;
use crate::error::{ApiError, Body};

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/outside", get(read).post(turn))
}

fn report(state: &AppState) -> Json<Value> {
    // A name set for good is somebody else's tunnel: there is none to start here.
    if let Some(name) = &state.config.public_host {
        return Json(json!({"available": false, "state": "fixed", "address": format!("https://{name}")}));
    }
    let (phase, address) = state.outside.report();
    Json(json!({"available": state.config.cloudflared.is_some(), "state": phase, "address": address}))
}

async fn read(State(state): State<AppState>, Authed(_): Authed) -> Json<Value> {
    report(&state)
}

#[derive(Deserialize)]
struct Turn {
    on: bool,
}

fn cannot(code: &'static str, message: &'static str) -> ApiError {
    ApiError::new(StatusCode::CONFLICT, code, message)
}

async fn turn(State(state): State<AppState>, Authed(_): Authed, Body(body): Body<Turn>) -> Result<Json<Value>, ApiError> {
    if !body.on {
        state.outside.close();
        state.doors.close_all();
        return Ok(report(&state));
    }
    if state.config.public_host.is_some() {
        return Err(cannot("fixed", "밖에서 여는 주소가 이미 정해져 있습니다."));
    }
    let Some(program) = &state.config.cloudflared else {
        return Err(cannot("no_cloudflared", "서버에 cloudflared가 없습니다. ~/.local/bin에 넣은 뒤 labdeck을 다시 시작해 주세요."));
    };
    let app_added = state.store.meta("totp_secret").map_err(|_| ApiError::internal("저장소를 읽지 못했습니다."))?.is_some();
    if !app_added {
        return Err(cannot("code_not_set", "먼저 인증 앱을 등록해 주세요. 밖에서는 비밀번호와 앱의 코드로 로그인합니다."));
    }
    if !state.outside.open(program, state.config.port, &state.config.state_dir) {
        return Err(ApiError::internal("cloudflared를 시작하지 못했습니다."));
    }
    Ok(report(&state))
}
