//! Folder listing, filesystem free space, and cheap folder change watching.

use std::convert::Infallible;
use std::ffi::CString;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, UNIX_EPOCH};

use axum::extract::{Query, State};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::Json;
use futures_util::stream::Stream;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::app::AppState;
use crate::auth::Authed;
use crate::error::ApiError;

use super::safety::{
    canonicalize_loose, decode_path, encode_raw_path, fold_korean_nfd, io_error, resolve_existing, CancelOnDrop,
};
use super::trash::home_trash_dir;

pub const DEFAULT_MAX_ENTRIES: usize = 50_000;
const MAX_READ: usize = 100_000;
const LIST_TIME_BUDGET: Duration = Duration::from_secs(15);

#[derive(Deserialize)]
pub struct ListQuery {
    pub path: Option<String>,
    pub limit: Option<usize>,
}

struct Entry {
    name: String,
    sort_key: String,
    raw: Option<String>,
    dir: bool,
    symlink: bool,
    broken: bool,
    kind: &'static str,
    size: u64,
    modified: u64,
    mode: u32,
}

fn statvfs_space(path: &Path) -> Option<(u64, u64)> {
    let cpath = CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
    let rc = unsafe { libc::statvfs(cpath.as_ptr(), &mut stat) };
    if rc != 0 {
        return None;
    }
    let frsize = if stat.f_frsize > 0 { stat.f_frsize } else { stat.f_bsize };
    let free = stat.f_bavail.saturating_mul(frsize);
    let total = stat.f_blocks.saturating_mul(frsize);
    Some((free, total))
}

fn folder_version_sync(path: &Path) -> Option<String> {
    let meta = std::fs::metadata(path).ok()?;
    Some(format!("{}:{}:{}:{}", meta.mtime(), meta.mtime_nsec(), meta.ctime(), meta.ctime_nsec()))
}

async fn folder_version_async(path: &Path) -> Option<String> {
    let meta = tokio::fs::metadata(path).await.ok()?;
    Some(format!("{}:{}:{}:{}", meta.mtime(), meta.mtime_nsec(), meta.ctime(), meta.ctime_nsec()))
}

struct FolderRead {
    entries: Vec<Value>,
    truncated: bool,
    space: Option<(u64, u64)>,
    version: Option<String>,
}

fn read_folder(folder: &Path, max_entries: usize, cancelled: &Arc<AtomicBool>) -> std::io::Result<FolderRead> {
    let started = Instant::now();
    let mut entries = Vec::new();
    let mut hit_cap = false;

    for (seen, entry) in std::fs::read_dir(folder)?.enumerate() {
        if seen.is_multiple_of(256) {
            if cancelled.load(Ordering::Relaxed) {
                return Err(std::io::Error::new(std::io::ErrorKind::Interrupted, "cancelled"));
            }
            if started.elapsed() >= LIST_TIME_BUDGET {
                hit_cap = true;
                break;
            }
        }
        if seen >= MAX_READ {
            hit_cap = true;
            break;
        }
        let Ok(entry) = entry else { continue };
        let path = entry.path();
        let Ok(lmeta) = std::fs::symlink_metadata(&path) else { continue };
        let symlink = lmeta.file_type().is_symlink();
        let (target_meta, broken) = if symlink {
            match std::fs::metadata(&path) {
                Ok(m) => (Some(m), false),
                Err(_) => (None, true),
            }
        } else {
            (Some(lmeta.clone()), false)
        };
        let kind = match &target_meta {
            Some(m) if m.is_dir() => "dir",
            Some(m) if m.is_file() => "file",
            _ => "other",
        };
        let dir = kind == "dir";
        let size = target_meta.as_ref().filter(|m| m.is_file()).map_or(0, |m| m.len());
        let modified = target_meta
            .as_ref()
            .unwrap_or(&lmeta)
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_secs());
        let mode = target_meta.as_ref().unwrap_or(&lmeta).mode() & 0o7777;
        let name = entry.file_name().to_string_lossy().into_owned();
        let sort_key = fold_korean_nfd(&name);
        let raw = encode_raw_path(&path);
        entries.push(Entry { name, sort_key, raw, dir, symlink, broken, kind, size, modified, mode });
    }
    if cancelled.load(Ordering::Relaxed) {
        return Err(std::io::Error::new(std::io::ErrorKind::Interrupted, "cancelled"));
    }
    entries.sort_by(|a, b| {
        (!a.dir)
            .cmp(&(!b.dir))
            .then_with(|| a.sort_key.cmp(&b.sort_key))
            .then_with(|| a.name.cmp(&b.name))
    });
    let truncated = hit_cap || entries.len() > max_entries;
    entries.truncate(max_entries);
    let listed = entries
        .into_iter()
        .map(|entry| {
            let mut obj = json!({
                "name": entry.name,
                "kind": entry.kind,
                "size": entry.size,
                "modified": entry.modified,
                "mode": entry.mode,
                "symlink": entry.symlink,
                "broken": entry.broken,
                "hidden": entry.name.starts_with('.'),
            });
            if let Some(raw) = entry.raw {
                obj["raw"] = Value::String(raw);
            }
            obj
        })
        .collect();
    let space = statvfs_space(folder);
    let version = folder_version_sync(folder);
    Ok(FolderRead { entries: listed, truncated, space, version })
}

pub async fn list(
    State(state): State<AppState>,
    Authed(_): Authed,
    Query(query): Query<ListQuery>,
) -> Result<Json<Value>, ApiError> {
    let target = match query.path {
        Some(raw) => decode_path(&raw)?,
        None => state.config.home.clone(),
    };
    let folder = resolve_existing(&target).await?;
    if !tokio::fs::metadata(&folder).await.map_err(io_error)?.is_dir() {
        return Err(ApiError::bad_request("not_a_folder", "폴더가 아닙니다."));
    }
    let max_entries = query.limit.unwrap_or(DEFAULT_MAX_ENTRIES).clamp(1, DEFAULT_MAX_ENTRIES);
    let reading = folder.clone();
    let (_cancel_guard, cancel_flag) = CancelOnDrop::new();
    let FolderRead { entries, truncated, space, version } =
        tokio::task::spawn_blocking(move || read_folder(&reading, max_entries, &cancel_flag))
            .await
            .map_err(|_| ApiError::internal("폴더를 읽지 못했습니다."))?
            .map_err(io_error)?;
    let home = canonicalize_loose(&state.config.home);
    let trash_dir = home_trash_dir(&home);
    let mut payload = json!({
        "path": folder.to_string_lossy(),
        "parent": folder.parent().map(|p| p.to_string_lossy().into_owned()),
        "home": home.to_string_lossy(),
        "trash_path": trash_dir.join("files").to_string_lossy(),
        "entries": entries,
        "truncated": truncated,
        "free_bytes": space.map(|(f, _)| f),
        "total_bytes": space.map(|(_, t)| t),
        "version": version,
    });
    if let Some(raw) = encode_raw_path(&folder) {
        payload["raw"] = Value::String(raw);
    }
    Ok(Json(payload))
}

#[derive(Deserialize)]
pub struct WatchQuery {
    pub path: String,
}

/// Streams a `changed` SSE event whenever the folder's mtime/ctime changes.
/// Uses async `tokio::fs::metadata` every 1.2s so it works on NFS/FUSE/tmpfs without
/// inotify watch limits and never blocks executor threads.
pub async fn watch(
    Authed(_): Authed,
    Query(query): Query<WatchQuery>,
) -> Result<Sse<impl Stream<Item = Result<Event, Infallible>>>, ApiError> {
    let target = decode_path(&query.path)?;
    let folder = resolve_existing(&target).await?;
    if !tokio::fs::metadata(&folder).await.map_err(io_error)?.is_dir() {
        return Err(ApiError::bad_request("not_a_folder", "폴더가 아닙니다."));
    }
    let initial = folder_version_async(&folder).await;
    let stream = futures_util::stream::unfold((folder, initial), |(folder, mut last)| async move {
        loop {
            tokio::time::sleep(Duration::from_millis(1200)).await;
            let now = folder_version_async(&folder).await;
            if now != last {
                last = now.clone();
                let data = json!({"version": now}).to_string();
                return Some((Ok(Event::default().event("changed").data(data)), (folder, last)));
            }
        }
    });
    Ok(Sse::new(stream).keep_alive(KeepAlive::new().interval(Duration::from_secs(20))))
}
