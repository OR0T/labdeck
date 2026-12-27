//! Text of any size: read by place and by line, searched and counted in bounded steps.
//! Each request works for a short time and says where to go on, so closing a page or
//! changing the search stops the work.

mod index;
mod outline;
mod report;
mod scan;
mod severity;
mod sniff;
mod source;
mod table;

use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

use axum::extract::{Query, State};
use axum::http::header::{CACHE_CONTROL, CONTENT_SECURITY_POLICY, CONTENT_TYPE, X_CONTENT_TYPE_OPTIONS};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::sync::Semaphore;

use crate::app::AppState;
use crate::auth::Authed;
use crate::error::ApiError;

use super::safety::{decode_path, io_error, resolve_existing, resolve_no_follow};
use scan::Matcher;
use source::Source;

const HEAD: usize = 64 * 1024;
/// The most a whole file may be to be sent at once, for the JSON tree.
const WHOLE_LIMIT: u64 = 8 << 20;
const STEP: Duration = Duration::from_millis(400);
const PAGE_LINES: usize = 1000;
const QUERY_CUT: usize = 200;
/// The most of one record that is sent whole.
const RECORD_CUT: usize = 512 * 1024;

/// Scans at a time, so that many open pages cannot take every core and the disk.
static SCANS: LazyLock<Arc<Semaphore>> = LazyLock::new(|| Arc::new(Semaphore::new(6)));

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/files/text/open", get(open))
        .route("/api/files/text/lines", get(lines))
        .route("/api/files/text/index", get(line_index))
        .route("/api/files/text/count", get(count))
        .route("/api/files/text/outline", get(outline_of))
        .route("/api/files/text/series", get(series))
        .route("/api/files/text/raw", get(raw))
        .route("/api/files/report", get(report::report))
}

/// Runs `work` on the file at `path`, off the async threads.
async fn with_source<T: Send + 'static>(
    state: &AppState,
    path: &str,
    work: impl FnOnce(&Source) -> Result<T, ApiError> + Send + 'static,
) -> Result<T, ApiError> {
    let path = resolve_existing(&decode_path(path)?).await?;
    // Unpacking may take seconds: it waits for its own turn, not in a scan's place.
    let source = source::open(path, state.config.state_dir.join("textcache")).await?;
    in_turn(&SCANS, move || work(&source)).await?
}

/// Runs `work` off the async threads when it has a turn. The turn goes with the work, which
/// carries on if the request is given up.
pub(super) async fn in_turn<T: Send + 'static>(turns: &Arc<Semaphore>, work: impl FnOnce() -> T + Send + 'static) -> Result<T, ApiError> {
    let failed = || ApiError::internal("파일을 읽지 못했습니다.");
    let turn = turns.clone().acquire_owned().await.map_err(|_| failed())?;
    tokio::task::spawn_blocking(move || {
        let _turn = turn;
        work()
    })
    .await
    .map_err(|_| failed())
}

#[derive(Deserialize)]
struct Path {
    path: String,
}

async fn open(State(state): State<AppState>, Authed(_): Authed, Query(q): Query<Path>) -> Result<Json<Value>, ApiError> {
    let decoded = decode_path(&q.path)?;
    let symlink = match resolve_no_follow(&decoded).await {
        Ok(unfollowed) => tokio::fs::symlink_metadata(&unfollowed).await.is_ok_and(|m| m.file_type().is_symlink()),
        Err(_) => false,
    };
    let name = decoded.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    with_source(&state, &q.path, move |source| {
        let head = source.read(0, HEAD).map_err(io_error)?;
        let whole = source.size <= HEAD as u64;
        let tail = if whole { Vec::new() } else { source.read(source.size - HEAD as u64, HEAD).map_err(io_error)? };
        let found = sniff::sniff(&name, &head, &tail, whole);
        let report = (found.kind != "binary").then(|| report::recognise(&head)).flatten();
        Ok(Json(json!({
            "kind": found.kind,
            "dialect": found.dialect,
            "table": found.table,
            "report": report,
            "size": source.size,
            "id": source.id,
            "gz": source.gz,
            "cut": source.cut,
            "symlink": symlink,
        })))
    })
    .await
}

#[derive(Deserialize)]
struct Matching {
    /// "error", "warning", "issue" (either) or "text".
    #[serde(rename = "match")]
    what: Option<String>,
    q: Option<String>,
    case: Option<String>,
}

fn matcher(m: &Matching) -> Result<Option<Matcher>, ApiError> {
    let level = |errors, warnings| Some(Matcher::Level { errors, warnings });
    Ok(match m.what.as_deref() {
        None | Some("") => None,
        Some("error") => level(true, false),
        Some("warning") => level(false, true),
        Some("issue") => level(true, true),
        Some("text") => {
            let q = m.q.as_deref().unwrap_or_default();
            if q.is_empty() || q.len() > QUERY_CUT || q.contains(['\n', '\r']) {
                return Err(ApiError::bad_request("bad_query", "찾을 말이 올바르지 않습니다."));
            }
            Some(Matcher::text(q, m.case.as_deref() == Some("1")))
        }
        Some(_) => return Err(ApiError::bad_request("bad_query", "찾을 말이 올바르지 않습니다.")),
    })
}

#[derive(Deserialize)]
struct Lines {
    path: String,
    /// A byte where a line begins, or "end".
    at: Option<String>,
    back: Option<String>,
    max: Option<usize>,
    #[serde(rename = "match")]
    what: Option<String>,
    q: Option<String>,
    case: Option<String>,
    /// `at` may be inside a line: start from that line's beginning.
    snap: Option<String>,
    /// The one line at `at`, up to 512 KiB of it.
    whole: Option<String>,
}

async fn lines(State(state): State<AppState>, Authed(_): Authed, Query(q): Query<Lines>) -> Result<Json<Value>, ApiError> {
    let matcher = matcher(&Matching { what: q.what, q: q.q, case: q.case })?;
    let at = match q.at.as_deref() {
        None => Some(0),
        Some("end") => None,
        Some(n) => Some(n.parse::<u64>().map_err(|_| ApiError::bad_request("bad_request", "요청 형식이 올바르지 않습니다."))?),
    };
    let back = q.back.is_some();
    let (snap, whole) = (q.snap.is_some(), q.whole.is_some());
    let max = q.max.unwrap_or(PAGE_LINES).clamp(1, PAGE_LINES);
    with_source(&state, &q.path, move |source| {
        let mut at = at.unwrap_or(source.size).min(source.size);
        if snap && at > 0 {
            let inside = at.min(source.size.saturating_sub(1));
            at = scan::Reader::new(source).start_before(inside + 1).map_err(io_error)?;
        }
        let deadline = Instant::now() + STEP;
        let mut page = if whole {
            let lines = if at < source.size { vec![scan::whole_line(source, at, RECORD_CUT).map_err(io_error)?] } else { Vec::new() };
            scan::Page { next: lines.last().map_or(at, |l: &scan::Line| l.e), done: true, lines }
        } else if back {
            scan::backward(source, at, max, matcher.as_ref(), deadline).map_err(io_error)?
        } else {
            scan::forward(source, at, max, matcher.as_ref(), deadline).map_err(io_error)?
        };
        if let Some(last) = page.lines.last() {
            let upto = last.o;
            let index = index::of(source);
            let mut index = index.lock().unwrap_or_else(|p| p.into_inner());
            // A small file, or a short way past what was scanned, is scanned at once.
            if upto <= index.scanned() + 16 * index::BLOCK {
                index.advance(source, deadline, |i| i.scanned() >= upto).map_err(io_error)?;
            }
            index.number(source, &mut page.lines).map_err(io_error)?;
        }
        Ok(Json(json!({
            "id": source.id,
            "size": source.size,
            "lines": page.lines,
            "next": page.next,
            "done": page.done,
        })))
    })
    .await
}

#[derive(Deserialize)]
struct Wanted {
    path: String,
    /// A line, from 1, whose place is asked.
    line: Option<u64>,
    /// A byte where a line begins, whose number is asked.
    at: Option<u64>,
}

/// Grows the line index for a moment and answers what it can.
async fn line_index(State(state): State<AppState>, Authed(_): Authed, Query(q): Query<Wanted>) -> Result<Json<Value>, ApiError> {
    with_source(&state, &q.path, move |source| {
        let index = index::of(source);
        let mut index = index.lock().unwrap_or_else(|p| p.into_inner());
        let deadline = Instant::now() + STEP;
        index.advance(source, deadline, |_| false).map_err(io_error)?;
        let total = index.total(source);
        let mut offset = None;
        if let Some(line) = q.line {
            // Past the end means the last line.
            let line = total.map_or(line.max(1), |t| line.clamp(1, t.max(1)));
            offset = index.offset_of(source, line - 1).map_err(io_error)?;
        }
        let number = match q.at {
            Some(at) => index.line_of(source, at).map_err(io_error)?,
            None => None,
        };
        Ok(Json(json!({
            "scanned": index.scanned(),
            "size": source.size,
            "total": total,
            "offset": offset,
            "number": number,
        })))
    })
    .await
}

#[derive(Deserialize)]
struct Counting {
    path: String,
    from: Option<u64>,
    #[serde(rename = "match")]
    what: Option<String>,
    q: Option<String>,
    case: Option<String>,
}

async fn count(State(state): State<AppState>, Authed(_): Authed, Query(q): Query<Counting>) -> Result<Response, ApiError> {
    let matcher = matcher(&Matching { what: q.what, q: q.q, case: q.case })?
        .ok_or_else(|| ApiError::bad_request("bad_query", "찾을 말이 올바르지 않습니다."))?;
    with_source(&state, &q.path, move |source| {
        let counts = scan::count(source, q.from.unwrap_or(0), &matcher, Instant::now() + STEP).map_err(io_error)?;
        Ok(Json(counts).into_response())
    })
    .await
}

#[derive(Deserialize)]
struct Outlining {
    path: String,
    dialect: String,
    from: Option<u64>,
    line: Option<u64>,
}

async fn outline_of(State(state): State<AppState>, Authed(_): Authed, Query(q): Query<Outlining>) -> Result<Response, ApiError> {
    with_source(&state, &q.path, move |source| {
        let found = outline::outline(source, q.from.unwrap_or(0), q.line.unwrap_or(0), &q.dialect, Instant::now() + STEP)
            .map_err(io_error)?;
        Ok(Json(found).into_response())
    })
    .await
}

#[derive(Deserialize)]
struct Plotting {
    path: String,
    from: Option<u64>,
    row: Option<u64>,
    delim: char,
    x: Option<usize>,
    /// Columns, separated by commas.
    y: String,
    logx: Option<String>,
}

async fn series(State(state): State<AppState>, Authed(_): Authed, Query(q): Query<Plotting>) -> Result<Response, ApiError> {
    let ys: Vec<usize> = q.y.split(',').filter_map(|c| c.parse().ok()).filter(|&c| c < table::MAX_COLUMNS).take(8).collect();
    if ys.is_empty() {
        return Err(ApiError::bad_request("bad_request", "그릴 열을 골라 주세요."));
    }
    with_source(&state, &q.path, move |source| {
        let out = table::series(source, q.from.unwrap_or(0), q.row.unwrap_or(0), q.delim, q.x, &ys, q.logx.is_some(), Instant::now() + STEP)
            .map_err(io_error)?;
        Ok(Json(out).into_response())
    })
    .await
}

/// The whole of a small file as text, unpacked if it was packed.
async fn raw(State(state): State<AppState>, Authed(_): Authed, Query(q): Query<Path>) -> Result<Response, ApiError> {
    with_source(&state, &q.path, move |source| {
        if source.size > WHOLE_LIMIT || source.cut {
            return Err(ApiError::new(axum::http::StatusCode::PAYLOAD_TOO_LARGE, "too_large", "파일이 너무 큽니다."));
        }
        let bytes = source.read(0, source.size as usize).map_err(io_error)?;
        Ok((
            [
                (CONTENT_TYPE, "text/plain; charset=utf-8"),
                (X_CONTENT_TYPE_OPTIONS, "nosniff"),
                (CACHE_CONTROL, "no-store"),
                (CONTENT_SECURITY_POLICY, "sandbox; frame-ancestors 'self'"),
            ],
            scan::decode(&bytes),
        )
            .into_response())
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_turn_lasts_as_long_as_the_work_not_the_request() {
        let turns = Arc::new(Semaphore::new(1));
        let (started, begun) = tokio::sync::oneshot::channel();
        let (finish, end) = std::sync::mpsc::channel::<()>();
        let held = turns.clone();
        let request = tokio::spawn(async move {
            in_turn(&held, move || {
                started.send(()).unwrap();
                end.recv().unwrap();
            })
            .await
        });
        begun.await.unwrap();
        request.abort();
        assert!(request.await.unwrap_err().is_cancelled());
        assert_eq!(turns.available_permits(), 0, "the work still runs");
        finish.send(()).unwrap();
        let turn = tokio::time::timeout(Duration::from_secs(20), turns.acquire()).await;
        assert!(turn.expect("the turn comes back").is_ok());
    }
}
