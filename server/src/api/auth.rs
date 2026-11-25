use axum::extract::{Path, State};
use axum::http::header::SET_COOKIE;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::app::AppState;
use crate::auth::{self, Authed};
use crate::error::{ApiError, Body};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/auth/state", get(state))
        .route("/api/auth/setup", post(setup))
        .route("/api/auth/login", post(login))
        .route("/api/auth/logout", post(logout))
        .route("/api/auth/password", post(change_password))
        .route("/api/auth/devices", get(devices))
        .route("/api/auth/devices/{id}", delete(revoke))
}

fn db(error: rusqlite::Error) -> ApiError {
    tracing::error!(%error, "database error");
    ApiError::internal("저장소를 읽거나 쓰지 못했습니다.")
}

fn too_many() -> ApiError {
    ApiError::new(StatusCode::TOO_MANY_REQUESTS, "too_many_attempts", "여러 번 틀렸습니다. 1분 뒤에 다시 시도해 주세요.")
}

fn weak_password() -> ApiError {
    ApiError::bad_request("weak_password", format!("비밀번호는 {}자 이상이어야 합니다.", auth::MIN_PASSWORD_CHARS))
}

fn session_cookie(token: &str, remember: bool) -> String {
    let mut cookie = format!("{}={token}; HttpOnly; SameSite=Strict; Path=/", auth::COOKIE_NAME);
    if remember {
        cookie.push_str(&format!("; Max-Age={}", auth::REMEMBER_SECONDS));
    }
    cookie
}

/// Creates a device session and answers 204 with its cookie.
fn sign_in(state: &AppState, headers: &HeaderMap, remember: bool) -> Result<Response, ApiError> {
    let token = auth::new_token();
    let ttl = if remember { auth::REMEMBER_SECONDS } else { auth::SESSION_SECONDS };
    state
        .store
        .add_device(&auth::sha256_hex(&token), &auth::device_label(headers), state.clock.now(), ttl)
        .map_err(db)?;
    Ok((StatusCode::NO_CONTENT, [(SET_COOKIE, session_cookie(&token, remember))]).into_response())
}

async fn hash(password: String) -> Result<String, ApiError> {
    tokio::task::spawn_blocking(move || auth::hash_password(&password))
        .await
        .map_err(|_| ApiError::internal("비밀번호를 처리하지 못했습니다."))
}

async fn verify(password: String, stored: String) -> bool {
    // Argon2 takes about 19 MB per check, so checks run one at a time.
    static ONE_AT_A_TIME: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
    let _turn = ONE_AT_A_TIME.acquire().await;
    tokio::task::spawn_blocking(move || auth::verify_password(&password, &stored)).await.unwrap_or(false)
}

async fn state(State(state): State<AppState>, headers: HeaderMap) -> Result<Json<Value>, ApiError> {
    let configured = state.store.meta("password_hash").map_err(db)?.is_some();
    let authed = auth::device_from_headers(&state, &headers).is_some();
    if !authed {
        return Ok(Json(json!({"configured": configured, "authed": false})));
    }
    let host = std::fs::read_to_string("/proc/sys/kernel/hostname").unwrap_or_default();
    Ok(Json(json!({"configured": configured, "authed": true, "host": host.trim()})))
}

#[derive(Deserialize)]
struct Setup {
    code: String,
    password: String,
    #[serde(default)]
    remember: bool,
}

async fn setup(State(state): State<AppState>, headers: HeaderMap, Body(body): Body<Setup>) -> Result<Response, ApiError> {
    let now = state.clock.now();
    if !state.limiter.attempt(now) {
        return Err(too_many());
    }
    if !auth::setup_code_matches(&state.store, &body.code, now).map_err(db)? {
        return Err(ApiError::new(StatusCode::UNAUTHORIZED, "bad_code", "설정 코드가 틀렸거나 시간이 지났습니다."));
    }
    state.limiter.succeeded(now);
    if body.password.chars().count() < auth::MIN_PASSWORD_CHARS {
        return Err(weak_password());
    }
    let hashed = hash(body.password).await?;
    state.store.set_meta("password_hash", &hashed).map_err(db)?;
    state.store.delete_meta("setup_code_hash").map_err(db)?;
    state.store.delete_meta("setup_code_expires").map_err(db)?;
    // A reset means the old password may be lost or leaked, so every device signs in again.
    state.store.delete_devices_except(None).map_err(db)?;
    state.sign_outs.send_modify(|n| *n += 1);
    tracing::info!("password set with a setup code");
    sign_in(&state, &headers, body.remember)
}

#[derive(Deserialize)]
struct Login {
    password: String,
    #[serde(default)]
    remember: bool,
}

async fn login(State(state): State<AppState>, headers: HeaderMap, Body(body): Body<Login>) -> Result<Response, ApiError> {
    let now = state.clock.now();
    if !state.limiter.attempt(now) {
        return Err(too_many());
    }
    let stored = state.store.meta("password_hash").map_err(db)?;
    let ok = match stored {
        Some(stored) => verify(body.password, stored).await,
        None => false,
    };
    if !ok {
        tracing::warn!("failed sign-in attempt");
        return Err(ApiError::new(StatusCode::UNAUTHORIZED, "bad_password", "비밀번호가 틀렸습니다."));
    }
    state.limiter.succeeded(now);
    sign_in(&state, &headers, body.remember)
}

async fn logout(State(state): State<AppState>, headers: HeaderMap) -> Result<Response, ApiError> {
    if let Some(device) = auth::device_from_headers(&state, &headers) {
        state.store.delete_device(device.id).map_err(db)?;
        state.sign_outs.send_modify(|n| *n += 1);
    }
    let cleared = format!("{}=; HttpOnly; SameSite=Strict; Path=/; Max-Age=0", auth::COOKIE_NAME);
    Ok((StatusCode::NO_CONTENT, [(SET_COOKIE, cleared)]).into_response())
}

#[derive(Deserialize)]
struct ChangePassword {
    current: String,
    new: String,
}

async fn change_password(
    State(state): State<AppState>,
    Authed(device): Authed,
    Body(body): Body<ChangePassword>,
) -> Result<StatusCode, ApiError> {
    let now = state.clock.now();
    if !state.limiter.attempt(now) {
        return Err(too_many());
    }
    let stored = state.store.meta("password_hash").map_err(db)?.unwrap_or_default();
    if !verify(body.current, stored).await {
        return Err(ApiError::new(StatusCode::UNAUTHORIZED, "bad_password", "지금 비밀번호가 틀렸습니다."));
    }
    state.limiter.succeeded(now);
    if body.new.chars().count() < auth::MIN_PASSWORD_CHARS {
        return Err(weak_password());
    }
    state.store.set_meta("password_hash", &hash(body.new).await?).map_err(db)?;
    state.store.delete_devices_except(Some(device.id)).map_err(db)?;
    state.sign_outs.send_modify(|n| *n += 1);
    tracing::info!("password changed");
    Ok(StatusCode::NO_CONTENT)
}

async fn devices(State(state): State<AppState>, Authed(device): Authed) -> Result<Json<Value>, ApiError> {
    let rows = state.store.devices(state.clock.now()).map_err(db)?;
    let list: Vec<Value> = rows
        .iter()
        .map(|d| json!({"id": d.id, "label": d.label, "created": d.created, "seen": d.seen, "current": d.id == device.id}))
        .collect();
    Ok(Json(Value::Array(list)))
}

async fn revoke(State(state): State<AppState>, Authed(_): Authed, Path(id): Path<String>) -> Result<StatusCode, ApiError> {
    if id == "all" {
        state.store.delete_devices_except(None).map_err(db)?;
        state.sign_outs.send_modify(|n| *n += 1);
        return Ok(StatusCode::NO_CONTENT);
    }
    let id: i64 = id.parse().map_err(|_| ApiError::bad_request("bad_id", "기기 번호가 올바르지 않습니다."))?;
    if !state.store.delete_device(id).map_err(db)? {
        return Err(ApiError::not_found("그 기기는 이미 로그아웃되어 있습니다."));
    }
    state.sign_outs.send_modify(|n| *n += 1);
    Ok(StatusCode::NO_CONTENT)
}
