//! GDSII layouts: what is in one, and what a window on one of its cells shows.
//!
//! A layout that is open is kept, so that panning does not read the file again. It is
//! dropped when the file changes, when nobody has asked for it for a while, or when the
//! next one needs the room.

use std::fs::Metadata;
use std::io::{Read, Write};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use axum::extract::{Query, State};
use axum::http::header::{ACCEPT_ENCODING, CACHE_CONTROL, CONTENT_ENCODING, CONTENT_TYPE};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::Router;
use gdsview::geom::Rect;
use gdsview::view::{view, Frame, Request, FLAT};
use gdsview::{Error, Library, Limits};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::safety::{decode_path, io_error, open_regular_nonblock, resolve_existing};
use super::text::in_turn;
use crate::app::AppState;
use crate::auth::Authed;
use crate::error::ApiError;

/// The largest file taken on, as it lies on the disk.
const FILE_LIMIT: u64 = 1 << 30;
const LYP_LIMIT: u64 = 4 << 20;
/// What all open layouts together may hold, and how many of them there may be.
const KEPT_BYTES: usize = 1 << 30;
const KEPT: usize = 4;
const IDLE: Duration = Duration::from_secs(5 * 60);

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/files/gds/info", get(info)).route("/api/files/gds/view", get(window))
}

struct Open {
    path: PathBuf,
    stamp: String,
    library: Arc<Library>,
    bytes: usize,
    used: Instant,
}

/// The layouts that are open.
pub struct GdsCache {
    open: Mutex<Vec<Open>>,
    /// One file is read at a time, which also keeps two requests from reading the same one.
    reading: Arc<tokio::sync::Mutex<()>>,
    /// Views being worked out at once.
    viewing: Arc<tokio::sync::Semaphore>,
    sweeping: Mutex<bool>,
}

impl Default for GdsCache {
    fn default() -> Self {
        GdsCache {
            open: Mutex::default(),
            reading: Arc::default(),
            viewing: Arc::new(tokio::sync::Semaphore::new(2)),
            sweeping: Mutex::default(),
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Gives the memory of dropped layouts back to the machine. Both take a while with a large
/// one: call it off the async threads, and with nothing locked.
fn free(dropped: Vec<Open>) {
    if !dropped.is_empty() {
        drop(dropped);
        trim();
    }
}

fn trim() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    // SAFETY: takes no pointers; it only returns free memory of the allocator's.
    unsafe {
        libc::malloc_trim(0);
    }
}

/// Takes out what `gone` names.
fn take(open: &mut Vec<Open>, gone: impl Fn(&Open) -> bool) -> Vec<Open> {
    let (dropped, left) = std::mem::take(open).into_iter().partition(gone);
    *open = left;
    dropped
}

/// All of it blocks for a while when a large layout goes.
impl GdsCache {
    /// The layout read from `path` as it is now; anything read from an older one goes.
    fn kept(&self, path: &Path, stamp: &str) -> Option<Arc<Library>> {
        let mut open = lock(&self.open);
        let dropped = take(&mut open, |o| o.path == path && o.stamp != stamp);
        let found = open.iter_mut().find(|o| o.path == path).map(|o| {
            o.used = Instant::now();
            o.library.clone()
        });
        drop(open);
        free(dropped);
        found
    }

    fn keep(&self, path: PathBuf, stamp: String, library: Arc<Library>) {
        let bytes = library.bytes();
        let mut dropped = Vec::new();
        let mut open = lock(&self.open);
        open.push(Open { path, stamp, library, bytes, used: Instant::now() });
        // The oldest give way; the newest stays however large it is.
        while open.len() > 1 && (open.len() > KEPT || open.iter().map(|o| o.bytes).sum::<usize>() > KEPT_BYTES) {
            let oldest = open.iter().enumerate().min_by_key(|(_, o)| o.used).map(|(i, _)| i).unwrap_or(0);
            dropped.push(open.remove(oldest));
        }
        drop(open);
        drop(dropped);
        trim();
    }

    /// Drops what has not been asked for since `idle` before `now`, and says how many are left.
    fn sweep(&self, now: Instant, idle: Duration) -> usize {
        let mut open = lock(&self.open);
        let dropped = take(&mut open, |o| now.saturating_duration_since(o.used) >= idle);
        let left = open.len();
        drop(open);
        free(dropped);
        left
    }

    /// Sweeps until nothing is open, unless a sweeper is already at it.
    fn watch(self: &Arc<Self>) {
        let mut sweeping = lock(&self.sweeping);
        if *sweeping {
            return;
        }
        *sweeping = true;
        let cache = self.clone();
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(30)).await;
                let cache = cache.clone();
                let swept = tokio::task::spawn_blocking(move || {
                    let mut sweeping = lock(&cache.sweeping);
                    *sweeping = cache.sweep(Instant::now(), IDLE) > 0;
                    *sweeping
                });
                if !swept.await.unwrap_or(false) {
                    return;
                }
            }
        });
    }
}

fn stamp(m: &Metadata) -> String {
    format!(
        "{:x}-{:x}-{:x}-{:x}-{:x}-{:x}-{:x}",
        m.dev(),
        m.ino(),
        m.size(),
        m.mtime(),
        m.mtime_nsec(),
        m.ctime(),
        m.ctime_nsec()
    )
}

fn refused(error: Error) -> ApiError {
    let (code, message) = match error {
        Error::Io(e) => return io_error(e),
        Error::Malformed(_) => ("bad_gds", "GDSII 파일로 읽을 수 없습니다. 파일이 잘렸거나 다른 형식입니다."),
        Error::TooBig(_) => ("too_big", "이 레이아웃은 너무 커서 여기서 열 수 없습니다."),
        Error::Cycle => ("gds_cycle", "셀이 서로를 다시 포함하고 있어 열 수 없습니다."),
    };
    ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, code, message)
}

fn broken() -> ApiError {
    ApiError::internal("레이아웃을 읽지 못했습니다.")
}

fn changed() -> ApiError {
    ApiError::conflict("changed", "파일이 바뀌었습니다. 다시 불러옵니다.")
}

/// The file behind a path, its stamp, and its layout: the open one, or one read now.
async fn library(state: &AppState, raw: &str) -> Result<(PathBuf, String, Arc<Library>), ApiError> {
    let path = resolve_existing(&decode_path(raw)?).await?;
    let (opening, cache) = (path.clone(), state.gds.clone());
    let (file, size, stamp, open) = tokio::task::spawn_blocking(move || {
        let (file, _) = open_regular_nonblock(&opening, true)?;
        let seen = file.metadata()?;
        let stamp = stamp(&seen);
        let open = cache.kept(&opening, &stamp);
        std::io::Result::Ok((file, seen.len(), stamp, open))
    })
    .await
    .map_err(|_| broken())?
    .map_err(|e| match e.kind() {
        std::io::ErrorKind::InvalidInput => ApiError::bad_request("not_a_file", "파일이 아닙니다."),
        _ => io_error(e),
    })?;
    if let Some(library) = open {
        return Ok((path, stamp, library));
    }
    if size > FILE_LIMIT {
        return Err(refused(Error::TooBig("file")));
    }
    let cache = state.gds.clone();
    let turn = cache.reading.clone().lock_owned().await;
    let (keeping, at, mark) = (cache.clone(), path.clone(), stamp.clone());
    // The turn goes with the reading, which carries on if the request is given up.
    let library = tokio::task::spawn_blocking(move || {
        let _turn = turn;
        // Another request may have read it while this one waited.
        if let Some(library) = keeping.kept(&at, &mark) {
            return Ok(library);
        }
        keeping.watch();
        let library = Arc::new(gdsview::read(file, &Limits::default())?);
        keeping.keep(at, mark, library.clone());
        Ok::<_, Error>(library)
    })
    .await
    .map_err(|_| broken())?
    .map_err(refused)?;
    Ok((path, stamp, library))
}

/// The `.lyp` beside a layout: the one with its name, or else the only one in its folder.
fn layer_properties(path: &Path) -> Option<String> {
    let folder = path.parent()?;
    let name = path.file_name()?.to_string_lossy().into_owned();
    let mut stem = name.as_str();
    for end in [".gz", ".gds2", ".gdsii", ".gds"] {
        if stem.len() > end.len() && stem.to_ascii_lowercase().ends_with(end) {
            stem = &stem[..stem.len() - end.len()];
        }
    }
    let mut found = folder.join(format!("{stem}.lyp"));
    if !found.is_file() {
        let mut others = std::fs::read_dir(folder)
            .ok()?
            .take(20_000)
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("lyp")));
        found = others.next().filter(|_| others.next().is_none())?;
    }
    let (file, _) = open_regular_nonblock(&found, true).ok()?;
    let mut text = Vec::new();
    file.take(LYP_LIMIT + 1).read_to_end(&mut text).ok()?;
    (text.len() as u64 <= LYP_LIMIT).then(|| String::from_utf8_lossy(&text).into_owned())
}

#[derive(Deserialize)]
struct Wanted {
    path: String,
}

async fn info(
    State(state): State<AppState>,
    Authed(_): Authed,
    headers: HeaderMap,
    Query(wanted): Query<Wanted>,
) -> Result<Response, ApiError> {
    let (path, stamp, library) = library(&state, &wanted.path).await?;
    let gzip = takes_gzip(&headers);
    in_turn(&state.gds.viewing, move || {
        let lyp = layer_properties(&path);
        let body = serde_json::to_vec(&described(&library, &stamp, lyp.as_deref())).map_err(|_| broken())?;
        Ok(packed(gzip, "application/json", body))
    })
    .await?
}

fn described(library: &Library, stamp: &str, lyp: Option<&str>) -> Value {
    let cells: Vec<Value> = library
        .cells
        .iter()
        .map(|c| {
            json!({
                "name": c.name,
                "top": c.top && !c.missing,
                "missing": c.missing,
                "bbox": c.bbox.map(|b| [b.x0, b.y0, b.x1, b.y1]),
                "height": c.height,
                "shapes": c.expanded,
            })
        })
        .collect();
    let layers: Vec<Value> = gdsview::lyp::styles(&library.layers, lyp)
        .into_iter()
        .map(|s| {
            json!({
                "index": s.index,
                "layer": s.layer,
                "datatype": s.datatype,
                "name": s.name,
                "frame": format!("#{:06x}", s.frame),
                "fill": format!("#{:06x}", s.fill),
                "pattern": s.pattern,
                "visible": s.visible,
            })
        })
        .collect();
    json!({
        "stamp": stamp,
        "metres_per_dbu": library.metres_per_dbu,
        "main": library.main_cell(),
        "cells": cells,
        "layers": layers,
        "lyp": lyp.is_some(),
    })
}

#[derive(Deserialize)]
struct Window {
    path: String,
    stamp: String,
    cell: u32,
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
    scale: f64,
    depth: u32,
    /// Layer indices not to send, separated by commas.
    hidden: Option<String>,
}

async fn window(
    State(state): State<AppState>,
    Authed(_): Authed,
    headers: HeaderMap,
    Query(q): Query<Window>,
) -> Result<Response, ApiError> {
    let bad = || ApiError::bad_request("bad_request", "요청 형식이 올바르지 않습니다.");
    if ![q.x0, q.y0, q.x1, q.y1, q.scale].iter().all(|v| v.is_finite()) || q.scale <= 0.0 || q.x0 > q.x1 || q.y0 > q.y1
    {
        return Err(bad());
    }
    let (_, stamp, library) = library(&state, &q.path).await?;
    if stamp != q.stamp {
        return Err(changed());
    }
    if q.cell as usize >= library.cells.len() {
        return Err(ApiError::not_found("그런 셀이 없습니다."));
    }
    let mut layers = vec![true; library.layers.len()];
    for part in q.hidden.as_deref().unwrap_or("").split(',').filter(|p| !p.is_empty()) {
        if let Some(seen) = layers.get_mut(part.parse::<usize>().map_err(|_| bad())?) {
            *seen = false;
        }
    }
    let request = Request {
        cell: q.cell,
        window: Rect::new(q.x0, q.y0, q.x1, q.y1),
        scale: q.scale,
        layers,
        depth: q.depth,
    };
    let gzip = takes_gzip(&headers);
    in_turn(&state.gds.viewing, move || packed(gzip, "application/octet-stream", encode(view(&library, &request)))).await
}

/// Where a list lies among the numbers of a frame, and how many it has.
type Place = [usize; 2];

#[derive(Serialize)]
struct Head {
    origin: [f64; 2],
    min_px: f64,
    truncated: bool,
    groups: Vec<GroupHead>,
    outlines: Vec<Value>,
    labels: Vec<Value>,
}

#[derive(Serialize)]
struct GroupHead {
    cell: Option<u32>,
    boxed: bool,
    instances: Place,
    layers: Vec<LayerHead>,
}

#[derive(Serialize)]
struct LayerHead {
    layer: u32,
    rects: Place,
    counts: Place,
    points: Place,
}

/// A frame as the page takes it: the length of a JSON header, the header, then every
/// number as a little-endian `f32`. The header says where in those each list lies.
fn encode(frame: Frame) -> Vec<u8> {
    let mut total = 0;
    let mut place = |n: usize| {
        total += n;
        [total - n, n]
    };
    let groups = frame
        .groups
        .iter()
        .map(|g| GroupHead {
            cell: (g.cell != FLAT).then_some(g.cell),
            boxed: g.boxed,
            instances: place(g.instances.as_flattened().len()),
            layers: g
                .layers
                .iter()
                .map(|l| LayerHead {
                    layer: l.layer,
                    rects: place(l.rects.len()),
                    counts: place(l.counts.len()),
                    points: place(l.points.len()),
                })
                .collect(),
        })
        .collect();
    let head = Head {
        origin: [frame.origin.0, frame.origin.1],
        min_px: frame.min_px,
        truncated: frame.truncated,
        groups,
        outlines: frame.outlines.iter().map(|o| json!([o.cell, o.rect[0], o.rect[1], o.rect[2], o.rect[3]])).collect(),
        labels: frame.labels.iter().map(|l| json!([l.layer, l.at[0], l.at[1], l.text])).collect(),
    };
    let mut text = serde_json::to_vec(&head).expect("numbers and text");
    // The numbers start on a multiple of four bytes.
    text.resize(text.len().next_multiple_of(4), b' ');
    let mut out = Vec::with_capacity(4 + text.len() + total * 4);
    out.extend((text.len() as u32).to_le_bytes());
    out.extend(text);
    let mut put = |values: &[f32]| values.iter().for_each(|v| out.extend_from_slice(&v.to_le_bytes()));
    // What was written goes at once: a frame may be 64 MiB.
    for g in frame.groups {
        put(g.instances.as_flattened());
        for l in g.layers {
            put(&l.rects);
            put(&l.counts);
            put(&l.points);
        }
    }
    out
}

fn takes_gzip(headers: &HeaderMap) -> bool {
    headers.get(ACCEPT_ENCODING).and_then(|v| v.to_str().ok()).is_some_and(|v| v.contains("gzip"))
}

/// Compressed when it is large and the browser takes it: a tablet may be far away. Takes up
/// to a second: call it off the async threads.
fn packed(gzip: bool, kind: &'static str, body: Vec<u8>) -> Response {
    let mut out = HeaderMap::new();
    out.insert(CONTENT_TYPE, HeaderValue::from_static(kind));
    out.insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    let body = if gzip && body.len() > 64 * 1024 {
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        match gz.write_all(&body).and_then(|()| gz.finish()) {
            Ok(small) => {
                out.insert(CONTENT_ENCODING, HeaderValue::from_static("gzip"));
                small
            }
            Err(_) => body,
        }
    } else {
        body
    };
    (out, body).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(cache: &GdsCache, name: &str) {
        cache.keep(PathBuf::from(name), "1".into(), Arc::new(Library::default()));
    }

    #[test]
    fn the_cache_empties_when_idle_drops_changed_files_and_stays_small() {
        let cache = GdsCache::default();
        entry(&cache, "/a");
        assert!(cache.kept(Path::new("/a"), "1").is_some());
        assert!(cache.kept(Path::new("/a"), "2").is_none());
        assert!(cache.kept(Path::new("/a"), "1").is_none(), "the old one is gone, not just passed over");
        for i in 0..KEPT + 3 {
            entry(&cache, &format!("/{i}"));
        }
        assert_eq!(lock(&cache.open).len(), KEPT);
        assert_eq!(cache.sweep(Instant::now(), IDLE), KEPT);
        assert_eq!(cache.sweep(Instant::now() + IDLE, IDLE), 0);
    }
}
