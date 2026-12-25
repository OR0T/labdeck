//! Streamed, cancellable, time- and result-bounded filename search under a folder.

use std::collections::HashSet;
use std::convert::Infallible;
use std::os::unix::fs::MetadataExt;
use std::path::PathBuf;
use std::time::{Duration, Instant, UNIX_EPOCH};

use axum::extract::Query;
use axum::response::sse::{Event, KeepAlive, Sse};
use futures_util::stream::Stream;
use serde::Deserialize;
use serde_json::json;
use tokio::sync::mpsc;

use crate::auth::Authed;
use crate::error::ApiError;

use super::safety::{decode_path, encode_raw_path, fold_korean_nfd, io_error, resolve_existing};

const DEFAULT_LIMIT: usize = 300;
const MAX_LIMIT: usize = 1000;
const MAX_VISITED: usize = 100_000;
const MAX_QUEUE: usize = 100_000;
const TIME_BUDGET: Duration = Duration::from_secs(10);

#[derive(Deserialize)]
pub struct SearchQuery {
    pub path: String,
    pub q: String,
    pub hidden: Option<String>,
    pub limit: Option<usize>,
}

pub async fn search(
    Authed(_): Authed,
    Query(query): Query<SearchQuery>,
) -> Result<Sse<impl Stream<Item = Result<Event, Infallible>>>, ApiError> {
    let root = resolve_existing(&decode_path(&query.path)?).await?;
    if !tokio::fs::metadata(&root).await.map_err(io_error)?.is_dir() {
        return Err(ApiError::bad_request("not_a_folder", "폴더가 아닙니다."));
    }
    let needle = fold_korean_nfd(query.q.trim());
    let limit = query.limit.unwrap_or(DEFAULT_LIMIT).clamp(1, MAX_LIMIT);
    let include_hidden = matches!(query.hidden.as_deref(), Some("1" | "true" | "yes"));

    let (tx, rx) = mpsc::channel::<Event>(64);
    tokio::task::spawn_blocking(move || {
        if needle.is_empty() {
            let _ = tx.blocking_send(
                Event::default()
                    .event("done")
                    .data(json!({"count": 0, "truncated": false}).to_string()),
            );
            return;
        }
        let started = Instant::now();
        let mut queue = std::collections::VecDeque::new();
        queue.push_back(root.clone());
        let mut seen_dirs: HashSet<(u64, u64)> = HashSet::new();
        let mut count = 0usize;
        let mut visited = 0usize;
        let mut truncated = false;

        'walk: while let Some(dir) = queue.pop_front() {
            if tx.is_closed() {
                return;
            }
            if started.elapsed() >= TIME_BUDGET || visited >= MAX_VISITED {
                truncated = true;
                break;
            }
            if let Ok(dmeta) = std::fs::symlink_metadata(&dir) {
                if !seen_dirs.insert((dmeta.dev(), dmeta.ino())) {
                    continue;
                }
            }
            let Ok(rd) = std::fs::read_dir(&dir) else { continue };
            for entry in rd.flatten() {
                if visited.is_multiple_of(64) && tx.is_closed() {
                    return;
                }
                if started.elapsed() >= TIME_BUDGET || visited >= MAX_VISITED {
                    truncated = true;
                    break 'walk;
                }
                visited += 1;
                let fname = entry.file_name();
                let name = fname.to_string_lossy().into_owned();
                let hidden = name.starts_with('.');
                if hidden && !include_hidden {
                    continue;
                }
                let path: PathBuf = entry.path();
                let Ok(lmeta) = std::fs::symlink_metadata(&path) else { continue };
                let symlink = lmeta.file_type().is_symlink();
                if !symlink && lmeta.is_dir() && queue.len() < MAX_QUEUE {
                    queue.push_back(path.clone());
                }

                if fold_korean_nfd(&name).contains(&needle) {
                    let (kind, size, modified, mode) = if symlink {
                        match std::fs::metadata(&path) {
                            Ok(m) => (
                                if m.is_dir() { "dir" } else if m.is_file() { "file" } else { "other" },
                                if m.is_file() { m.len() } else { 0 },
                                m.modified()
                                    .ok()
                                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                                    .map_or(0, |d| d.as_secs()),
                                m.mode() & 0o7777,
                            ),
                            Err(_) => ("other", 0, 0, lmeta.mode() & 0o7777),
                        }
                    } else {
                        (
                            if lmeta.is_dir() { "dir" } else if lmeta.is_file() { "file" } else { "other" },
                            if lmeta.is_file() { lmeta.len() } else { 0 },
                            lmeta
                                .modified()
                                .ok()
                                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                                .map_or(0, |d| d.as_secs()),
                            lmeta.mode() & 0o7777,
                        )
                    };
                    let rel = path
                        .strip_prefix(&root)
                        .ok()
                        .map(|p| p.to_string_lossy().into_owned())
                        .unwrap_or_else(|| name.clone());
                    let mut hit = json!({
                        "name": name,
                        "path": path.to_string_lossy(),
                        "rel": rel,
                        "parent": dir.to_string_lossy(),
                        "kind": kind,
                        "symlink": symlink,
                        "size": size,
                        "modified": modified,
                        "mode": mode,
                        "hidden": hidden,
                    });
                    if let Some(raw) = encode_raw_path(&path) {
                        hit["raw"] = serde_json::Value::String(raw);
                    }
                    if tx.blocking_send(Event::default().event("hit").data(hit.to_string())).is_err() {
                        // Client cancelled/disconnected: stop immediately.
                        return;
                    }
                    count += 1;
                    if count >= limit {
                        truncated = true;
                        break 'walk;
                    }
                }
            }
        }
        let _ = tx.blocking_send(
            Event::default()
                .event("done")
                .data(json!({"count": count, "truncated": truncated}).to_string()),
        );
    });

    let stream = futures_util::stream::unfold(rx, |mut rx| async move {
        let ev = rx.recv().await?;
        Some((Ok(ev), rx))
    });
    Ok(Sse::new(stream).keep_alive(KeepAlive::new().interval(Duration::from_secs(15))))
}
