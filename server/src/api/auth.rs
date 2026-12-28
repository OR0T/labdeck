use axum::extract::{Path, State};
use axum::http::header::SET_COOKIE;
use axum::http::{HeaderMap, HeaderName, Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post, put};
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
        .route("/api/auth/totp/start", post(totp_start))
        .route("/api/auth/totp/confirm", post(totp_confirm))
        .route("/api/auth/totp/off", post(totp_off))
        .route("/api/auth/devices", get(devices))
        .route("/api/auth/devices/current", put(rename))
        .route("/api/auth/devices/{id}", delete(revoke))
}

fn db(error: rusqlite::Error) -> ApiError {
    tracing::error!(%error, "database error");
    ApiError::internal("저장소를 읽거나 쓰지 못했습니다.")
}

fn too_many() -> ApiError {
    ApiError::new(StatusCode::TOO_MANY_REQUESTS, "too_many_attempts", "여러 번 틀렸습니다. 잠시 뒤에 다시 시도해 주세요.")
}

/// Attempts from outside are counted apart, so guessing there cannot keep the owner out here.
fn limiter<'a>(state: &'a AppState, headers: &HeaderMap) -> &'a auth::Limiter {
    if crate::guard::outside(state, headers) {
        &state.outside_limiter
    } else {
        &state.limiter
    }
}

fn weak_password() -> ApiError {
    ApiError::bad_request("weak_password", format!("비밀번호는 {}자 이상이어야 합니다.", auth::MIN_PASSWORD_CHARS))
}

fn session_cookie(token: &str, remember: bool, secure: bool) -> String {
    let mut cookie = format!("{}={token}; HttpOnly; SameSite=Strict; Path=/", auth::COOKIE_NAME);
    if secure {
        cookie.push_str("; Secure");
    }
    if remember {
        cookie.push_str(&format!("; Max-Age={}", auth::REMEMBER_SECONDS));
    }
    cookie
}

/// Creates a device session and answers 204 with its cookie, and its key for the page to keep.
fn sign_in(state: &AppState, headers: &HeaderMap, remember: bool) -> Result<Response, ApiError> {
    let (token, key) = (auth::new_token(), auth::new_token());
    let ttl = if remember { auth::REMEMBER_SECONDS } else { auth::SESSION_SECONDS };
    state
        .store
        .add_device(&auth::session_hash(&token, &key), &auth::device_label(headers), state.clock.now(), ttl)
        .map_err(db)?;
    let cookie = session_cookie(&token, remember, crate::guard::outside(state, headers));
    Ok((StatusCode::NO_CONTENT, [(SET_COOKIE, cookie), (HeaderName::from_static(auth::KEY_HEADER), key)]).into_response())
}

/// Argon2 takes about 19 MB per operation, so hashes and checks run one at a time.
static ARGON2_TURN: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);

async fn hash(password: String) -> Result<String, ApiError> {
    let _turn = ARGON2_TURN.acquire().await;
    tokio::task::spawn_blocking(move || auth::hash_password(&password))
        .await
        .map_err(|_| ApiError::internal("비밀번호를 처리하지 못했습니다."))
}

async fn verify(password: String, stored: String) -> bool {
    let _turn = ARGON2_TURN.acquire().await;
    tokio::task::spawn_blocking(move || auth::verify_password(&password, &stored)).await.unwrap_or(false)
}

async fn state(State(state): State<AppState>, headers: HeaderMap, method: Method, uri: Uri) -> Result<Json<Value>, ApiError> {
    let configured = state.store.meta("password_hash").map_err(db)?.is_some();
    let authed = auth::device_from_request(&state, &headers, &method, &uri).is_some();
    let totp = state.store.meta(TOTP).map_err(db)?.is_some();
    let held = state.ipv6_held.get().copied();
    if !authed {
        let mut answer = json!({"configured": configured, "authed": false});
        if let Some(port) = held {
            answer["ipv6_held"] = json!(port);
        }
        // Outside the sign-in page asks for the app's code, or says that none can be given yet.
        if crate::guard::outside(&state, &headers) {
            answer["code"] = json!(if totp { "asked" } else { "unset" });
        }
        return Ok(Json(answer));
    }
    let host = std::fs::read_to_string("/proc/sys/kernel/hostname").unwrap_or_default();
    let mut answer = json!({"configured": configured, "authed": true, "host": host.trim(), "totp": totp, "public_host": state.config.public_host});
    if let Some(port) = held {
        answer["ipv6_held"] = json!(port);
    }
    // Not once this program is that version or a later one, however it was installed.
    let running = env!("CARGO_PKG_VERSION");
    if let Some(version) = crate::update::refused(&state.config.state_dir).filter(|version| crate::update::newer(version, running)) {
        answer["update_refused"] = json!({"version": version, "running": running});
    }
    Ok(Json(answer))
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
    if !limiter(&state, &headers).attempt(now) {
        return Err(too_many());
    }
    if !auth::setup_code_matches(&state.store, &body.code, now).map_err(db)? {
        return Err(ApiError::new(StatusCode::UNAUTHORIZED, "bad_code", "설정 코드가 틀렸거나 시간이 지났습니다."));
    }
    limiter(&state, &headers).succeeded(now);
    if body.password.chars().count() < auth::MIN_PASSWORD_CHARS {
        return Err(weak_password());
    }
    let hashed = hash(body.password).await?;
    state.store.set_meta("password_hash", &hashed).map_err(db)?;
    state.store.delete_meta("setup_code_hash").map_err(db)?;
    state.store.delete_meta("setup_code_expires").map_err(db)?;
    // The phone may be what was lost: the app is added anew.
    forget_totp(&state)?;
    // A reset means the old password may be lost or leaked, so every device signs in again.
    state.store.delete_devices_except(None).map_err(db)?;
    state.sign_outs.send_modify(|n| *n += 1);
    tracing::info!("password set with a setup code");
    sign_in(&state, &headers, body.remember)
}

#[derive(Deserialize)]
struct Login {
    password: String,
    /// The authenticator app's six digits; asked for outside only.
    #[serde(default)]
    code: String,
    #[serde(default)]
    remember: bool,
}

async fn login(State(state): State<AppState>, headers: HeaderMap, Body(body): Body<Login>) -> Result<Response, ApiError> {
    let now = state.clock.now();
    let outside = crate::guard::outside(&state, &headers);
    let key = if outside {
        // The password alone never opens the server to the internet.
        let key = state.store.meta(TOTP).map_err(db)?.and_then(|key| hex::decode(key).ok());
        Some(key.ok_or_else(|| ApiError::new(StatusCode::FORBIDDEN, "code_not_set", "밖에서 로그인하려면 먼저 서버 쪽 주소(localhost)로 들어가 설정에서 인증 앱을 등록해 주세요."))?)
    } else {
        None
    };
    if !limiter(&state, &headers).attempt(now) {
        return Err(too_many());
    }
    let stored = state.store.meta("password_hash").map_err(db)?;
    let mut ok = match stored.clone() {
        Some(stored) => verify(body.password, stored).await,
        None => false,
    };
    // Changed while it was checked, it was the old one: nobody signs in with that any more.
    ok &= state.store.meta("password_hash").map_err(db)? == stored;
    if let Some(key) = key {
        // A code is spent by being tried, whatever the password was.
        ok &= spend_code(&state, &key, &body.code, now)?;
    }
    if !ok {
        tracing::warn!(outside, "failed sign-in attempt");
        return Err(if outside {
            ApiError::new(StatusCode::UNAUTHORIZED, "bad_sign_in", "비밀번호 또는 인증 코드가 틀렸습니다.")
        } else {
            ApiError::new(StatusCode::UNAUTHORIZED, "bad_password", "비밀번호가 틀렸습니다.")
        });
    }
    limiter(&state, &headers).succeeded(now);
    sign_in(&state, &headers, body.remember)
}

const TOTP: &str = "totp_secret";
const TOTP_PENDING: &str = "totp_pending";
const TOTP_LAST: &str = "totp_last";

/// Whether the code is this key's now; if so no code up to this one works again.
fn spend_code(state: &AppState, key: &[u8], code: &str, now: i64) -> Result<bool, ApiError> {
    let last = state.store.meta(TOTP_LAST).map_err(db)?.and_then(|step| step.parse().ok()).unwrap_or(i64::MIN);
    let Some(step) = auth::totp_step(key, code, now, last) else {
        return Ok(false);
    };
    state.store.set_meta(TOTP_LAST, &step.to_string()).map_err(db)?;
    Ok(true)
}

fn forget_totp(state: &AppState) -> Result<(), ApiError> {
    for key in [TOTP, TOTP_PENDING, TOTP_LAST] {
        state.store.delete_meta(key).map_err(db)?;
    }
    Ok(())
}

/// A new key for an authenticator app. It counts once the app has shown a code of it.
async fn totp_start(State(state): State<AppState>, Authed(_): Authed) -> Result<Json<Value>, ApiError> {
    let key = rand::random::<[u8; 20]>();
    state.store.set_meta(TOTP_PENDING, &hex::encode(key)).map_err(db)?;
    let secret = auth::base32(&key);
    let uri = format!("otpauth://totp/labdeck?secret={secret}&issuer=labdeck");
    let svg = qrcode::QrCode::new(uri.as_bytes())
        .map(|code| code.render::<qrcode::render::svg::Color>().min_dimensions(220, 220).build())
        .map_err(|_| ApiError::internal("QR 코드를 만들지 못했습니다."))?;
    Ok(Json(json!({"secret": secret, "uri": uri, "svg": svg})))
}

#[derive(Deserialize)]
struct Code {
    code: String,
}

async fn totp_confirm(State(state): State<AppState>, Authed(_): Authed, headers: HeaderMap, Body(body): Body<Code>) -> Result<StatusCode, ApiError> {
    let now = state.clock.now();
    if !limiter(&state, &headers).attempt(now) {
        return Err(too_many());
    }
    let pending = state.store.meta(TOTP_PENDING).map_err(db)?;
    let key = pending.as_deref().and_then(|key| hex::decode(key).ok()).unwrap_or_default();
    let Some(step) = auth::totp_step(&key, &body.code, now, i64::MIN).filter(|_| !key.is_empty()) else {
        return Err(ApiError::new(StatusCode::UNAUTHORIZED, "bad_code", "인증 코드가 틀렸습니다. 앱에 지금 보이는 숫자를 넣어 주세요."));
    };
    limiter(&state, &headers).succeeded(now);
    state.store.set_meta(TOTP, &hex::encode(&key)).map_err(db)?;
    state.store.set_meta(TOTP_LAST, &step.to_string()).map_err(db)?;
    state.store.delete_meta(TOTP_PENDING).map_err(db)?;
    tracing::info!("authenticator app added");
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct Password {
    password: String,
}

async fn totp_off(State(state): State<AppState>, Authed(_): Authed, headers: HeaderMap, Body(body): Body<Password>) -> Result<StatusCode, ApiError> {
    let now = state.clock.now();
    if !limiter(&state, &headers).attempt(now) {
        return Err(too_many());
    }
    let stored = state.store.meta("password_hash").map_err(db)?.unwrap_or_default();
    if !verify(body.password, stored).await {
        return Err(ApiError::new(StatusCode::UNAUTHORIZED, "bad_password", "비밀번호가 틀렸습니다."));
    }
    limiter(&state, &headers).succeeded(now);
    forget_totp(&state)?;
    tracing::info!("authenticator app removed");
    Ok(StatusCode::NO_CONTENT)
}

async fn logout(State(state): State<AppState>, headers: HeaderMap, method: Method, uri: Uri) -> Result<Response, ApiError> {
    if let Some(device) = auth::device_from_request(&state, &headers, &method, &uri) {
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
    headers: HeaderMap,
    Body(body): Body<ChangePassword>,
) -> Result<StatusCode, ApiError> {
    let now = state.clock.now();
    if !limiter(&state, &headers).attempt(now) {
        return Err(too_many());
    }
    let stored = state.store.meta("password_hash").map_err(db)?.unwrap_or_default();
    if !verify(body.current, stored).await {
        return Err(ApiError::new(StatusCode::UNAUTHORIZED, "bad_password", "지금 비밀번호가 틀렸습니다."));
    }
    limiter(&state, &headers).succeeded(now);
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

/// The longest name a device can be given, in characters.
const DEVICE_NAME_CHARS: usize = 40;

#[derive(Deserialize)]
struct Rename {
    label: String,
}

/// Names the device that asks. An empty name brings back the one guessed from its browser.
async fn rename(State(state): State<AppState>, Authed(device): Authed, headers: HeaderMap, Body(body): Body<Rename>) -> Result<StatusCode, ApiError> {
    let name = body.label.trim();
    if name.chars().count() > DEVICE_NAME_CHARS || name.chars().any(char::is_control) {
        return Err(ApiError::bad_request("bad_name", format!("기기 이름은 한 줄, {DEVICE_NAME_CHARS}자까지입니다.")));
    }
    let label = if name.is_empty() { auth::device_label(&headers) } else { name.to_string() };
    state.store.rename_device(device.id, &label).map_err(db)?;
    Ok(StatusCode::NO_CONTENT)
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
