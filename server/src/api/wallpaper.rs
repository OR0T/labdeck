//! The picture behind the desktop's windows, one put up for the account, so another device
//! shows the same. Which wallpaper a device shows is that device's own choice.

use axum::body::Body;
use axum::extract::{DefaultBodyLimit, State};
use axum::http::header::{CACHE_CONTROL, CONTENT_LENGTH, CONTENT_TYPE};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::Router;
use futures_util::StreamExt;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::app::AppState;
use crate::auth::Authed;
use crate::error::ApiError;

/// Larger than a photo from a phone needs.
const LIMIT: u64 = 20 * 1024 * 1024;
const CHUNK: usize = 64 * 1024;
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

fn too_large() -> ApiError {
    ApiError::new(StatusCode::PAYLOAD_TOO_LARGE, "too_large", "이미지가 너무 큽니다. 20MB까지 올릴 수 있습니다.")
}

fn path(state: &AppState) -> std::path::PathBuf {
    state.config.state_dir.join("wallpaper")
}

struct Partial {
    path: std::path::PathBuf,
    keep: bool,
}

impl Drop for Partial {
    fn drop(&mut self) {
        if !self.keep {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

async fn read(State(state): State<AppState>, Authed(_): Authed) -> Result<Response, ApiError> {
    let kind = state.store.meta("wallpaper_type").map_err(|_| storage())?.ok_or_else(none)?;
    let file = tokio::fs::File::open(path(&state)).await.map_err(|_| none())?;
    let len = file.metadata().await.map_err(|_| none())?.len();
    let stream = futures_util::stream::unfold((file, len), |(mut file, left)| async move {
        if left == 0 {
            return None;
        }
        let mut chunk = vec![0u8; CHUNK.min(left as usize)];
        match file.read(&mut chunk).await {
            Ok(0) => None,
            Ok(got) => {
                chunk.truncate(got);
                Some((Ok(chunk), (file, left - got as u64)))
            }
            Err(error) => Some((Err(error), (file, 0))),
        }
    });
    let mut headers = HeaderMap::new();
    headers.insert(CONTENT_TYPE, HeaderValue::from_str(&kind).map_err(|_| storage())?);
    headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    headers.insert(CONTENT_LENGTH, HeaderValue::from(len));
    Ok((headers, Body::from_stream(stream)).into_response())
}

async fn keep(State(state): State<AppState>, Authed(_): Authed, headers: HeaderMap, body: Body) -> Result<StatusCode, ApiError> {
    let kind = headers.get(CONTENT_TYPE).and_then(|v| v.to_str().ok()).map(|v| v.split(';').next().unwrap_or("").trim().to_ascii_lowercase());
    let Some(kind) = kind.filter(|kind| KINDS.contains(&kind.as_str())) else {
        return Err(ApiError::bad_request("bad_kind", "PNG, JPEG, WebP, GIF 이미지만 배경화면으로 쓸 수 있습니다."));
    };
    if let Some(announced) = headers.get(CONTENT_LENGTH).and_then(|v| v.to_str().ok()).and_then(|v| v.parse::<u64>().ok()) {
        if announced > LIMIT {
            return Err(too_large());
        }
    }
    // Streamed beside its destination and renamed, so a 20 MB image is never buffered in RAM
    // and a half-written picture is never shown.
    let dest = path(&state);
    tokio::fs::create_dir_all(&state.config.state_dir).await.map_err(|_| storage())?;
    let tag = hex::encode(rand::random::<[u8; 4]>());
    let mut partial = Partial { path: state.config.state_dir.join(format!("wallpaper.{tag}.part")), keep: false };
    let mut file = tokio::fs::OpenOptions::new().write(true).create_new(true).open(&partial.path).await.map_err(|_| storage())?;
    let mut stream = body.into_data_stream();
    let mut size = 0u64;
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|_| ApiError::bad_request("broken_upload", "올리는 중에 연결이 끊겼습니다."))?;
        size += chunk.len() as u64;
        if size > LIMIT {
            return Err(too_large());
        }
        file.write_all(&chunk).await.map_err(|_| storage())?;
    }
    if size == 0 {
        return Err(ApiError::bad_request("empty", "이미지가 비어 있습니다."));
    }
    file.flush().await.map_err(|_| storage())?;
    drop(file);
    tokio::fs::rename(&partial.path, &dest).await.map_err(|_| storage())?;
    partial.keep = true;
    state.store.set_meta("wallpaper_type", &kind).map_err(|_| storage())?;
    Ok(StatusCode::NO_CONTENT)
}

async fn forget(State(state): State<AppState>, Authed(_): Authed) -> Result<StatusCode, ApiError> {
    state.store.delete_meta("wallpaper_type").map_err(|_| storage())?;
    let _ = tokio::fs::remove_file(path(&state)).await;
    Ok(StatusCode::NO_CONTENT)
}
