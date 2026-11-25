//! The paper library and the notes written on its PDFs.

use std::path::PathBuf;
use std::time::Duration;

use axum::extract::{DefaultBodyLimit, Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::app::AppState;
use crate::auth::Authed;
use crate::error::{ApiError, Body};
use crate::tools::{at, fill};
use crate::{papers, reviews};

const NOTES_LIMIT: usize = 16 * 1024 * 1024;
/// What Sunlight itself accepts.
const SEND_LIMIT: u64 = 300 * 1024 * 1024;
const SEND_WAIT: Duration = Duration::from_secs(120);

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/papers", get(list))
        .route("/api/papers/notes", get(notes).put(save).layer(DefaultBodyLimit::max(NOTES_LIMIT)))
        .route("/api/papers/send", post(send))
}

#[derive(Deserialize)]
struct Target {
    path: Option<PathBuf>,
}

fn blocking<T>(joined: Result<T, tokio::task::JoinError>) -> Result<T, ApiError> {
    joined.map_err(|_| ApiError::internal("논문을 읽지 못했습니다."))
}

/// The PDF the request names; anything else, or outside the library, is not found.
async fn paper(state: &AppState, target: Target) -> Result<PathBuf, ApiError> {
    let path = target.path.ok_or_else(|| ApiError::bad_request("bad_path", "path가 필요합니다."))?;
    let dir = state.config.papers_dir.clone();
    blocking(tokio::task::spawn_blocking(move || papers::resolve(&dir, &path)).await)?.ok_or_else(|| ApiError::not_found("그런 논문이 없습니다."))
}

async fn list(State(state): State<AppState>, Authed(_): Authed) -> Result<Json<Value>, ApiError> {
    let dir = state.config.papers_dir.clone();
    let (folder, found) = blocking(tokio::task::spawn_blocking(move || papers::list(&dir)).await)?;
    let reader = reviews::readers(state.config.clone(), state.tools.clone()).await.first().map(|(_, port)| *port);
    Ok(Json(json!({"folder": folder, "papers": found, "reader": reader})))
}

async fn notes(State(state): State<AppState>, Authed(_): Authed, Query(target): Query<Target>) -> Result<Json<Value>, ApiError> {
    let pdf = paper(&state, target).await?;
    Ok(Json(blocking(tokio::task::spawn_blocking(move || papers::read_notes(&pdf)).await)?))
}

#[derive(Deserialize)]
struct Notes {
    version: u64,
    rev: u64,
    pages: serde_json::Map<String, Value>,
}

/// One save at a time, so two devices cannot both pass the revision check.
static SAVING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

async fn save(State(state): State<AppState>, Authed(_): Authed, Query(target): Query<Target>, Body(sent): Body<Notes>) -> Result<Json<Value>, ApiError> {
    if sent.version != 1 {
        return Err(ApiError::bad_request("bad_request", "요청 형식이 올바르지 않습니다."));
    }
    let pdf = paper(&state, target).await?;
    let _one = SAVING.lock().await;
    let tag = hex::encode(rand::random::<[u8; 4]>());
    let stored = tokio::task::spawn_blocking(move || {
        let stored = match papers::stored(&pdf) {
            papers::Stored::Notes(notes) => notes["rev"].as_u64().unwrap_or(0),
            _ => 0,
        };
        if stored != sent.rev {
            return Ok(None);
        }
        if matches!(papers::stored(&pdf), papers::Stored::Unreadable) {
            papers::set_aside(&pdf)?;
        }
        papers::write_notes(&pdf, sent.rev + 1, &Value::Object(sent.pages), &tag).map(|()| Some(sent.rev + 1))
    });
    match blocking(stored.await)? {
        Ok(Some(rev)) => Ok(Json(json!({"rev": rev}))),
        Ok(None) => Err(ApiError::conflict("stale", "다른 기기에서 필기가 바뀌었습니다.")),
        Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => {
            Err(ApiError::new(StatusCode::FORBIDDEN, "forbidden", "이 폴더에 쓸 권한이 없습니다."))
        }
        Err(_) => Err(ApiError::internal("필기를 저장하지 못했습니다.")),
    }
}

static SENDING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Hands the PDF to the running reader tool and tells where it opens there.
async fn send(State(state): State<AppState>, Authed(_): Authed, Query(target): Query<Target>) -> Result<Json<Value>, ApiError> {
    let pdf = paper(&state, target).await?;
    let Some((tool, port)) = reviews::readers(state.config.clone(), state.tools.clone()).await.into_iter().next() else {
        return Err(ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "no_reader", "돌고 있는 리더가 없습니다."));
    };
    let Some(to) = tool.send else { return Err(ApiError::internal("리더에 보낼 수 없습니다.")) };
    let size = tokio::fs::metadata(&pdf).await.map_or(0, |meta| meta.len());
    if size > SEND_LIMIT {
        return Err(ApiError::new(StatusCode::PAYLOAD_TOO_LARGE, "too_large", "300 MiB보다 큰 논문은 보낼 수 없습니다."));
    }
    // One at a time: a second press while the first is still going would send it twice.
    let Ok(_one) = SENDING.try_lock() else {
        return Err(ApiError::conflict("busy", "이미 논문을 보내는 중입니다."));
    };
    let boundary = format!("labdeck-{}", hex::encode(rand::random::<[u8; 16]>()));
    // The name goes inside quotes on one header line.
    let name: String = pdf.file_name().unwrap_or_default().to_string_lossy().chars().map(|c| if c == '"' { '\'' } else { c }).filter(|c| !c.is_control()).collect();
    let before = format!(
        "--{boundary}\r\nContent-Disposition: form-data; name=\"{}\"; filename=\"{name}\"\r\nContent-Type: application/pdf\r\n\r\n",
        to.field.replace('"', "")
    );
    let after = format!("\r\n--{boundary}--\r\n");
    let answer = reviews::post_file(port, &to.path, &format!("multipart/form-data; boundary={boundary}"), &before, &pdf, size, &after, SEND_WAIT).await;
    let id = answer.as_ref().map(|answer| at(answer, &to.id)).and_then(|id| id.as_str().map(str::to_string).or_else(|| id.as_u64().map(|id| id.to_string())));
    let Some(id) = id else {
        return Err(ApiError::new(StatusCode::BAD_GATEWAY, "reader_failed", "리더가 논문을 받지 않았습니다."));
    };
    Ok(Json(json!({"port": port, "path": fill(&to.open, &id)})))
}
