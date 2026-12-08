//! The picture behind the desktop's windows, one put up for the account, so another device
//! shows the same. Which wallpaper a device shows is that device's own choice.

use axum::body::Body;
use axum::extract::{DefaultBodyLimit, State};
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::Router;

use crate::app::AppState;
use crate::auth::Authed;
use crate::error::ApiError;

/// Larger than a photo from a phone needs.
const LIMIT: usize = 20 * 1024 * 1024;
/// The kinds of picture a browser shows behind a page.
const KINDS: [&str; 4] = ["image/png", "image/jpeg", "image/webp", "image/gif"];

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/wallpaper", get(read).put(keep).delete(forget).layer(DefaultBodyLimit::disable()))
}

fn storage() -> ApiError {
    ApiError::internal("저장소를 쓰지 못했습니다.")
}

fn none() -> ApiError {
    ApiError::not_found("배경화면으로 올린 이미지가 없습니다.")
}

fn path(state: &AppState) -> std::path::PathBuf {
    state.config.state_dir.join("wallpaper")
}

async fn read(State(state): State<AppState>, Authed(_): Authed) -> Result<Response, ApiError> {
    let kind = state.store.meta("wallpaper_type").map_err(|_| storage())?.ok_or_else(none)?;
    let picture = tokio::fs::read(path(&state)).await.map_err(|_| none())?;
    Ok(([(CONTENT_TYPE, kind), (CACHE_CONTROL, "no-cache".to_string())], picture).into_response())
}

async fn keep(State(state): State<AppState>, Authed(_): Authed, headers: HeaderMap, body: Body) -> Result<StatusCode, ApiError> {
    let kind = headers.get(CONTENT_TYPE).and_then(|v| v.to_str().ok()).map(|v| v.split(';').next().unwrap_or("").trim().to_ascii_lowercase());
    let Some(kind) = kind.filter(|kind| KINDS.contains(&kind.as_str())) else {
        return Err(ApiError::bad_request("bad_kind", "PNG, JPEG, WebP, GIF 이미지만 배경화면으로 쓸 수 있습니다."));
    };
    let picture = axum::body::to_bytes(body, LIMIT)
        .await
        .map_err(|_| ApiError::new(StatusCode::PAYLOAD_TOO_LARGE, "too_large", "이미지가 너무 큽니다. 20MB까지 올릴 수 있습니다."))?;
    if picture.is_empty() {
        return Err(ApiError::bad_request("empty", "이미지가 비어 있습니다."));
    }
    // Written beside it and then renamed, so a half-written picture is never shown.
    let path = path(&state);
    let part = path.with_extension("part");
    tokio::fs::create_dir_all(&state.config.state_dir).await.map_err(|_| storage())?;
    tokio::fs::write(&part, &picture).await.map_err(|_| storage())?;
    tokio::fs::rename(&part, &path).await.map_err(|_| storage())?;
    state.store.set_meta("wallpaper_type", &kind).map_err(|_| storage())?;
    Ok(StatusCode::NO_CONTENT)
}

async fn forget(State(state): State<AppState>, Authed(_): Authed) -> Result<StatusCode, ApiError> {
    state.store.delete_meta("wallpaper_type").map_err(|_| storage())?;
    let _ = tokio::fs::remove_file(path(&state)).await;
    Ok(StatusCode::NO_CONTENT)
}
