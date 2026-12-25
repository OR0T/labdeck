use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::get;
use axum::{Json, Router};
use std::time::{Duration, Instant};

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
    let storage = |_| ApiError::internal("저장소를 읽지 못했습니다.");
    if !body.on {
        // The wish goes first, so a server that stops halfway does not open the door again; the
        // door is shut now whatever came of that.
        let forgotten = crate::outside::want(&state.store, false);
        state.outside.close();
        state.doors.close_all();
        if forgotten.is_err() {
            return Err(ApiError::internal("지금은 닫았지만 저장소에 적지 못해 labdeck이 다시 시작하면 열릴 수 있습니다. 다시 닫아 주세요."));
        }
        return Ok(report(&state));
    }
    if state.config.public_host.is_some() {
        return Err(cannot("fixed", "밖에서 여는 주소가 이미 정해져 있습니다."));
    }
    let Some(program) = &state.config.cloudflared else {
        return Err(cannot("no_cloudflared", "서버에 cloudflared가 없습니다. ~/.local/bin에 넣은 뒤 labdeck을 다시 시작해 주세요."));
    };
    let app_added = state.store.meta("totp_secret").map_err(storage)?.is_some();
    if !app_added {
        return Err(cannot("code_not_set", "먼저 인증 앱을 등록해 주세요. 밖에서는 비밀번호와 앱의 코드로 로그인합니다."));
    }
    crate::outside::want(&state.store, true).map_err(storage)?;
    if !state.outside.open(program, state.config.port, &state.config.state_dir) {
        // A door that could not be opened is not opened again at the next start either.
        if crate::outside::want(&state.store, false).is_err() {
            tracing::warn!("cannot note that access from outside is closed; it may open when labdeck starts again");
        }
        return Err(ApiError::internal("cloudflared를 시작하지 못했습니다."));
    }
    Ok(report(&state))
}

/// The longest wait between tries at the start, and how often a door still not open is told.
const LONGEST: Duration = Duration::from_secs(5 * 60);
const QUIET: Duration = Duration::from_secs(60 * 60);

/// Whether the door is to be opened again now: the owner left it open, and it can be opened on
/// the same terms as from the page (no name set for good, a `cloudflared`, an authenticator app
/// for signing in there). Each reason it cannot is told once.
fn still_wanted(state: &AppState) -> Option<std::path::PathBuf> {
    match crate::outside::wanted(&state.store) {
        Ok(true) => {}
        Ok(false) => return None,
        Err(e) => {
            tracing::warn!("cannot read whether access from outside was open: {e}; it stays closed");
            return None;
        }
    }
    if state.config.public_host.is_some() {
        tracing::info!("access from outside was open when labdeck stopped, but the outside name is now set for good: no tunnel is started");
        return None;
    }
    let Some(program) = &state.config.cloudflared else {
        tracing::warn!("access from outside was open when labdeck stopped, but there is no cloudflared to open it again");
        return None;
    };
    if !state.store.meta("totp_secret").is_ok_and(|key| key.is_some()) {
        tracing::warn!("access from outside was open when labdeck stopped, but no authenticator app is added: it stays closed");
        return None;
    }
    Some(program.clone())
}

/// Opens the door again at the start when the owner left it open, and keeps trying, waiting
/// longer each time, until it is open or the owner closes it from the page. A tunnel that ends
/// later is left as it is, as one opened from the page.
pub(crate) async fn reopen(state: AppState) {
    let mut wait = state.config.reopen_wait;
    let mut tries = 0u32;
    let mut told: Option<Instant> = None;
    loop {
        let Some(program) = still_wanted(&state) else { return };
        match state.outside.report().0 {
            "on" => {
                if tries == 1 {
                    tracing::info!("access from outside was open when labdeck stopped; opened it again");
                } else if tries > 1 {
                    tracing::info!("access from outside is open again, after {tries} tries");
                }
                return;
            }
            "starting" => {
                tokio::time::sleep(Duration::from_millis(250)).await;
                continue;
            }
            _ if tries > 0 => {
                // Told when it first fails, when the waits reach the longest, then once an hour.
                let longest = wait >= LONGEST;
                if tries == 1 || (longest && told.is_none_or(|said| said.elapsed() >= QUIET)) {
                    let quiet = if longest { " (told at most once an hour from now on)" } else { "" };
                    tracing::warn!("access from outside could not be opened again; trying again in {}s{quiet}", wait.as_secs().max(1));
                    if longest {
                        told = Some(Instant::now());
                    }
                }
                tokio::time::sleep(wait).await;
                wait = (wait * 2).min(LONGEST);
                // The owner may have closed or opened it from the page meanwhile.
                if still_wanted(&state).is_none() || state.outside.report().0 != "failed" {
                    continue;
                }
            }
            _ => {}
        }
        tries += 1;
        if !state.outside.open(&program, state.config.port, &state.config.state_dir) && tries == 1 {
            tracing::warn!("cannot start {}", program.display());
        }
        // Closed from the page while this was being opened: closed it stays.
        if !crate::outside::wanted(&state.store).unwrap_or(false) {
            state.outside.close();
            return;
        }
    }
}
