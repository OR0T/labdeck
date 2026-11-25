//! Browsing folders and reading files of the machine labdeck runs on.
//!
//! Anyone signed in already has a terminal, so no folder is off limits. What needs care
//! is the browser: a file must never be able to run as a page of this app.

use std::io::SeekFrom;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use axum::body::Body;
use axum::extract::{DefaultBodyLimit, Query, State};
use axum::http::header::{
    ACCEPT_RANGES, CONTENT_DISPOSITION, CONTENT_LENGTH, CONTENT_RANGE, CONTENT_SECURITY_POLICY, CONTENT_TYPE, RANGE,
    X_CONTENT_TYPE_OPTIONS,
};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};
use futures_util::StreamExt;
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};

use crate::app::AppState;
use crate::auth::Authed;
use crate::error::ApiError;

const MAX_ENTRIES: usize = 5000;
/// Folders larger than this are not even sorted; the terminal is the tool for those.
const MAX_READ: usize = 100_000;
const CHUNK: usize = 64 * 1024;
const SNIFF: usize = 8 * 1024;

const ATTACH_LIMIT: u64 = 100 * 1024 * 1024;
const ATTACH_DAYS: u64 = 30;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/files/list", get(list))
        // Uploads are counted as they arrive, against a limit far above axum's default.
        .route("/api/files/content", get(content).put(upload).layer(DefaultBodyLimit::disable()))
        .route("/api/files/attach", post(attach).layer(DefaultBodyLimit::disable()))
}

#[derive(Deserialize)]
struct Target {
    path: Option<PathBuf>,
    download: Option<String>,
}

fn io_error(error: std::io::Error) -> ApiError {
    match error.kind() {
        std::io::ErrorKind::NotFound => ApiError::not_found("그런 파일이나 폴더가 없습니다."),
        std::io::ErrorKind::PermissionDenied => {
            ApiError::new(StatusCode::FORBIDDEN, "forbidden", "읽을 권한이 없습니다.")
        }
        _ => ApiError::internal("파일을 읽지 못했습니다."),
    }
}

/// For failures while storing a file.
fn write_error(error: std::io::Error) -> ApiError {
    match error.kind() {
        std::io::ErrorKind::PermissionDenied => {
            ApiError::new(StatusCode::FORBIDDEN, "forbidden", "이 폴더에 쓸 권한이 없습니다.")
        }
        _ => ApiError::internal("파일을 저장하지 못했습니다."),
    }
}

/// The folder or file a request names, with dots and links resolved.
async fn resolve(path: &Path) -> Result<PathBuf, ApiError> {
    if !path.is_absolute() {
        return Err(ApiError::bad_request("bad_path", "경로는 /로 시작해야 합니다."));
    }
    tokio::fs::canonicalize(path).await.map_err(io_error)
}

struct Entry {
    name: String,
    dir: bool,
    path: PathBuf,
}

fn read_folder(folder: &Path) -> std::io::Result<(Vec<Value>, bool)> {
    let mut entries = Vec::new();
    for entry in std::fs::read_dir(folder)?.take(MAX_READ) {
        let Ok(entry) = entry else { continue };
        let Ok(mut kind) = entry.file_type() else { continue };
        if kind.is_symlink() {
            // A link is listed as what it points to. A broken one is neither file nor folder.
            if let Ok(meta) = std::fs::metadata(entry.path()) {
                kind = meta.file_type();
            }
        }
        entries.push(Entry { name: entry.file_name().to_string_lossy().into_owned(), dir: kind.is_dir(), path: entry.path() });
    }
    entries.sort_by_cached_key(|e| (!e.dir, e.name.to_lowercase(), e.name.clone()));
    let truncated = entries.len() > MAX_ENTRIES;
    entries.truncate(MAX_ENTRIES);
    let listed = entries
        .into_iter()
        .map(|entry| {
            let meta = std::fs::metadata(&entry.path).ok();
            let kind = match &meta {
                Some(m) if m.is_dir() => "dir",
                Some(m) if m.is_file() => "file",
                _ => "other",
            };
            let modified = meta.as_ref().and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(UNIX_EPOCH).ok());
            json!({
                "name": entry.name,
                "kind": kind,
                "size": meta.as_ref().filter(|m| m.is_file()).map_or(0, |m| m.len()),
                "modified": modified.map_or(0, |d| d.as_secs()),
                "hidden": entry.name.starts_with('.'),
            })
        })
        .collect();
    Ok((listed, truncated))
}

async fn list(State(state): State<AppState>, Authed(_): Authed, Query(target): Query<Target>) -> Result<Json<Value>, ApiError> {
    let folder = resolve(target.path.as_deref().unwrap_or(&state.config.home)).await?;
    if !tokio::fs::metadata(&folder).await.map_err(io_error)?.is_dir() {
        return Err(ApiError::bad_request("not_a_folder", "폴더가 아닙니다."));
    }
    let reading = folder.clone();
    let (entries, truncated) = tokio::task::spawn_blocking(move || read_folder(&reading))
        .await
        .map_err(|_| ApiError::internal("폴더를 읽지 못했습니다."))?
        .map_err(io_error)?;
    Ok(Json(json!({"path": folder, "parent": folder.parent(), "entries": entries, "truncated": truncated})))
}

/// Formats a browser may show in place. Everything readable as text goes out as plain
/// text, HTML and scripts included, so nothing a file holds can run with this app's cookie.
enum Shown {
    As(&'static str),
    Text,
    Download,
}

const BINARY: &[&str] = &[
    "zip", "gz", "tgz", "tar", "bz2", "xz", "zst", "7z", "rar", "pt", "pth", "ckpt", "safetensors", "bin", "npy", "npz",
    "pkl", "pickle", "h5", "hdf5", "parquet", "feather", "db", "sqlite", "so", "o", "a", "exe", "dll", "class", "jar",
    "whl", "pyc", "gds", "oas", "doc", "docx", "xls", "xlsx", "ppt", "pptx", "iso", "dmg",
];

fn shown(path: &Path, head: &[u8]) -> Shown {
    let extension = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    match extension.as_str() {
        "png" => Shown::As("image/png"),
        "jpg" | "jpeg" => Shown::As("image/jpeg"),
        "gif" => Shown::As("image/gif"),
        "webp" => Shown::As("image/webp"),
        "svg" => Shown::As("image/svg+xml"),
        "pdf" => Shown::As("application/pdf"),
        "mp3" => Shown::As("audio/mpeg"),
        "wav" => Shown::As("audio/wav"),
        "m4a" => Shown::As("audio/mp4"),
        "ogg" => Shown::As("audio/ogg"),
        "mp4" | "m4v" => Shown::As("video/mp4"),
        "webm" => Shown::As("video/webm"),
        "mov" => Shown::As("video/quicktime"),
        other if BINARY.contains(&other) => Shown::Download,
        _ if looks_like_text(head) => Shown::Text,
        _ => Shown::Download,
    }
}

fn looks_like_text(head: &[u8]) -> bool {
    if head.contains(&0) {
        return false;
    }
    match std::str::from_utf8(head) {
        Ok(_) => true,
        // The sample may end in the middle of a character.
        Err(error) => error.error_len().is_none(),
    }
}

/// `filename*=UTF-8''…`, which carries any name without quoting problems.
fn disposition(kind: &str, path: &Path) -> HeaderValue {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let mut value = format!("{kind}; filename*=UTF-8''");
    for byte in name.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_') {
            value.push(byte as char);
        } else {
            value.push_str(&format!("%{byte:02X}"));
        }
    }
    HeaderValue::from_str(&value).unwrap_or(HeaderValue::from_static("attachment"))
}

/// The first and last byte asked for, or None when the header cannot be met.
fn parse_range(header: &str, len: u64) -> Option<(u64, u64)> {
    let (first, last) = header.strip_prefix("bytes=")?.split_once('-')?;
    if first.is_empty() {
        let count: u64 = last.parse().ok()?;
        return (count > 0 && len > 0).then(|| (len.saturating_sub(count), len - 1));
    }
    let first: u64 = first.parse().ok()?;
    let last: u64 = if last.is_empty() { len.saturating_sub(1) } else { last.parse().ok()? };
    (first <= last && first < len).then(|| (first, last.min(len - 1)))
}

async fn content(Authed(_): Authed, Query(target): Query<Target>, headers: HeaderMap) -> Result<Response, ApiError> {
    let path = resolve(&target.path.ok_or_else(|| ApiError::bad_request("bad_path", "경로가 없습니다."))?).await?;
    let mut file = tokio::fs::File::open(&path).await.map_err(io_error)?;
    let meta = file.metadata().await.map_err(io_error)?;
    if !meta.is_file() {
        return Err(ApiError::bad_request("not_a_file", "파일이 아닙니다."));
    }
    let len = meta.len();
    let mut head = vec![0u8; SNIFF.min(len as usize)];
    file.read_exact(&mut head).await.map_err(io_error)?;

    let download = target.download.is_some();
    let (kind, inline) = match shown(&path, &head) {
        Shown::As(kind) => (kind, true),
        Shown::Text => ("text/plain; charset=utf-8", true),
        Shown::Download => ("application/octet-stream", false),
    };
    let mut response_headers = HeaderMap::new();
    response_headers.insert(CONTENT_TYPE, HeaderValue::from_static(kind));
    response_headers.insert(X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    response_headers.insert(ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    response_headers.insert(CONTENT_DISPOSITION, disposition(if inline && !download { "inline" } else { "attachment" }, &path));
    // The browser's PDF viewer does not start inside a sandbox, and a PDF cannot script this app.
    // The app shows PDFs in a frame, so its own pages may embed what is served here.
    let policy = if kind == "application/pdf" { "frame-ancestors 'self'" } else { "sandbox; frame-ancestors 'self'" };
    response_headers.insert(CONTENT_SECURITY_POLICY, HeaderValue::from_static(policy));

    let range = headers.get(RANGE).and_then(|v| v.to_str().ok());
    let (status, first, last) = match range {
        Some(_) if len == 0 => (StatusCode::OK, 0, 0),
        Some(header) => match parse_range(header, len) {
            Some((first, last)) => (StatusCode::PARTIAL_CONTENT, first, last),
            None => {
                response_headers.insert(CONTENT_RANGE, HeaderValue::from_str(&format!("bytes */{len}")).expect("ascii"));
                return Ok((StatusCode::RANGE_NOT_SATISFIABLE, response_headers).into_response());
            }
        },
        None => (StatusCode::OK, 0, len.saturating_sub(1)),
    };
    let count = if len == 0 { 0 } else { last - first + 1 };
    if status == StatusCode::PARTIAL_CONTENT {
        let value = format!("bytes {first}-{last}/{len}");
        response_headers.insert(CONTENT_RANGE, HeaderValue::from_str(&value).expect("ascii"));
    }
    response_headers.insert(CONTENT_LENGTH, HeaderValue::from(count));
    file.seek(SeekFrom::Start(first)).await.map_err(io_error)?;

    // A file that shrinks while it is being sent ends the response early; the length
    // already promised then tells the browser that it got less than the whole.
    let stream = futures_util::stream::unfold((file, count), |(mut file, left)| async move {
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
    Ok((status, response_headers, Body::from_stream(stream)).into_response())
}

/// A file being received. Unless it is kept, it is removed when this goes away, which
/// also happens when the connection breaks and the request is dropped half way.
struct Partial {
    path: PathBuf,
    keep: bool,
}

impl Drop for Partial {
    fn drop(&mut self) {
        if !self.keep {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

/// Writes the request body to a new file at `partial`, refusing more than `limit` bytes.
async fn receive(body: Body, partial: &Partial, limit: u64) -> Result<u64, ApiError> {
    let too_large = || ApiError::new(StatusCode::PAYLOAD_TOO_LARGE, "too_large", "파일이 너무 큽니다.");
    let mut file = tokio::fs::OpenOptions::new().write(true).create_new(true).open(&partial.path).await.map_err(write_error)?;
    let mut stream = body.into_data_stream();
    let mut size = 0u64;
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|_| ApiError::bad_request("broken_upload", "올리는 중에 연결이 끊겼습니다."))?;
        size += chunk.len() as u64;
        if size > limit {
            return Err(too_large());
        }
        file.write_all(&chunk).await.map_err(write_error)?;
    }
    file.flush().await.map_err(write_error)?;
    Ok(size)
}

fn random_tag() -> String {
    hex::encode(rand::random::<[u8; 4]>())
}

#[derive(Deserialize)]
struct Upload {
    path: PathBuf,
    overwrite: Option<String>,
}

async fn upload(
    State(state): State<AppState>,
    Authed(_): Authed,
    Query(target): Query<Upload>,
    headers: HeaderMap,
    body: Body,
) -> Result<Response, ApiError> {
    let bad_name = || ApiError::bad_request("bad_name", "올릴 파일의 이름이 올바르지 않습니다.");
    // `file_name` is None for "/" and for paths ending in "..".
    let name = target.path.file_name().ok_or_else(bad_name)?.to_owned();
    if name.len() > 255 {
        return Err(bad_name());
    }
    let folder = resolve(target.path.parent().ok_or_else(bad_name)?).await?;
    let dest = folder.join(&name);
    let exists = || ApiError::conflict("exists", "같은 이름의 파일이 이미 있습니다.");
    let overwrite = target.overwrite.is_some();
    let old = tokio::fs::metadata(&dest).await.ok();
    if old.as_ref().is_some_and(|meta| meta.is_dir() || !overwrite) {
        return Err(exists());
    }
    let announced = headers.get(CONTENT_LENGTH).and_then(|v| v.to_str().ok()).and_then(|v| v.parse::<u64>().ok());
    if announced.is_some_and(|size| size > state.config.upload_limit) {
        return Err(ApiError::new(StatusCode::PAYLOAD_TOO_LARGE, "too_large", "파일이 너무 큽니다."));
    }

    // Received next to its destination, so the last step is a rename on one file system
    // and nobody ever sees half a file under the real name.
    let mut partial = Partial { path: folder.join(format!(".labdeck-upload-{}.part", random_tag())), keep: false };
    let size = receive(body, &partial, state.config.upload_limit).await?;
    if overwrite {
        // A replaced script stays runnable.
        if let Some(old) = old {
            tokio::fs::set_permissions(&partial.path, old.permissions()).await.map_err(write_error)?;
        }
        tokio::fs::rename(&partial.path, &dest).await.map_err(write_error)?;
        partial.keep = true;
    } else {
        // A hard link fails if the name was taken in the meantime; a rename would replace it.
        match tokio::fs::hard_link(&partial.path, &dest).await {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => return Err(exists()),
            // File systems without hard links.
            Err(_) => {
                tokio::fs::rename(&partial.path, &dest).await.map_err(write_error)?;
                partial.keep = true;
            }
        }
    }
    Ok((StatusCode::CREATED, Json(json!({"path": dest, "size": size}))).into_response())
}

#[derive(Deserialize)]
struct Attach {
    name: String,
}

/// Keeps letters (Hangul included), digits, dots, dashes and underscores.
fn clean_name(name: &str) -> String {
    let base = name.rsplit('/').next().unwrap_or("");
    let cleaned: String =
        base.chars().map(|c| if c.is_alphanumeric() || matches!(c, '.' | '-' | '_') { c } else { '_' }).take(100).collect();
    let cleaned = cleaned.trim_start_matches('.');
    if cleaned.is_empty() { "file".to_string() } else { cleaned.to_string() }
}

fn attachments_dir(state_dir: &Path) -> PathBuf {
    state_dir.join("attachments")
}

/// Files picked in the message box are stored where Claude Code, running as the same
/// user, can read them, and the app puts the path into the message.
async fn attach(
    State(state): State<AppState>,
    Authed(_): Authed,
    Query(target): Query<Attach>,
    body: Body,
) -> Result<Response, ApiError> {
    use std::os::unix::fs::DirBuilderExt;
    let folder = attachments_dir(&state.config.state_dir);
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&folder).map_err(io_error)?;
    let folder = tokio::fs::canonicalize(&folder).await.map_err(io_error)?;
    let name = format!("{}-{}-{}", state.clock.now(), random_tag(), clean_name(&target.name));
    let mut partial = Partial { path: folder.join(name), keep: false };
    receive(body, &partial, ATTACH_LIMIT).await?;
    partial.keep = true;
    Ok((StatusCode::CREATED, Json(json!({"path": partial.path}))).into_response())
}

/// Attachments are copies made for one message; old ones are cleared when the server starts.
pub fn remove_old_attachments(state_dir: &Path) {
    let Ok(entries) = std::fs::read_dir(attachments_dir(state_dir)) else { return };
    let limit = std::time::Duration::from_secs(ATTACH_DAYS * 24 * 3600);
    for entry in entries.flatten() {
        let age = entry.metadata().ok().and_then(|m| m.modified().ok()).and_then(|t| t.elapsed().ok());
        if age.is_some_and(|age| age > limit) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}
