//! Office files for reading: the model of a document or a presentation, a workbook's sheets a
//! window of rows at a time, and the pictures inside them.

use std::os::unix::fs::MetadataExt;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use axum::extract::{Query, State};
use axum::http::header::{CACHE_CONTROL, CONTENT_SECURITY_POLICY, CONTENT_TYPE, X_CONTENT_TYPE_OPTIONS};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};
use tokio::sync::Semaphore;

use crate::app::AppState;
use crate::auth::Authed;
use crate::error::ApiError;
use crate::office::{self, xlsx::Book, Kind, Limits, Opened, Refused, Stop};

use super::safety::{decode_path, io_error, open_regular_nonblock, resolve_existing};

/// Files read at once; each may hold some hundreds of megabytes while it is.
static READING: Semaphore = Semaphore::const_new(2);
/// Workbooks kept for their rows, newest last.
static BOOKS: Mutex<Vec<(Stamp, Arc<Book>)>> = Mutex::new(Vec::new());
const BOOKS_KEPT: usize = 3;
const BOOKS_BYTES: usize = 256 << 20;

/// What names one state of one file.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Stamp {
    device: u64,
    inode: u64,
    size: u64,
    seconds: i64,
    nanos: i64,
}

impl Stamp {
    fn text(&self) -> String {
        format!("{:x}-{:x}-{:x}.{:x}", self.inode, self.size, self.seconds, self.nanos)
    }
}

#[derive(Deserialize)]
pub struct Wanted {
    path: String,
    #[serde(default)]
    sheet: usize,
    #[serde(default)]
    from: u32,
    count: Option<u32>,
    part: Option<String>,
    /// The stamp of the workbook the page holds, whose rows it asks for.
    v: Option<String>,
}

fn refused(why: Refused) -> ApiError {
    let (code, message) = match why {
        Refused::Broken => ("broken", "파일이 손상되었거나 형식이 맞지 않습니다."),
        Refused::TooLarge => ("too_large", "파일이 너무 커서 여기에서는 볼 수 없습니다."),
        Refused::Encrypted => ("encrypted", "암호가 걸린 파일입니다."),
        Refused::OldFormat => ("old_format", "옛 형식의 파일입니다."),
    };
    ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, code, message)
}

async fn opened(raw: &str) -> Result<(PathBuf, std::fs::File, Stamp), ApiError> {
    let path = resolve_existing(&decode_path(raw)?).await?;
    let open_path = path.clone();
    let (file, _) = tokio::task::spawn_blocking(move || open_regular_nonblock(&open_path, true))
        .await
        .map_err(|_| ApiError::internal("파일을 읽지 못했습니다."))?
        .map_err(|e| match e.kind() {
            std::io::ErrorKind::InvalidInput => ApiError::bad_request("not_a_file", "파일이 아닙니다."),
            _ => io_error(e),
        })?;
    let m = file.metadata().map_err(io_error)?;
    let stamp = Stamp { device: m.dev(), inode: m.ino(), size: m.size(), seconds: m.mtime(), nanos: m.mtime_nsec() };
    Ok((path, file, stamp))
}

/// Tells a reading that its request is gone.
struct Gone(Stop);

impl Drop for Gone {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// Runs a reader off the async threads, two at a time. A reader that panics is a broken file.
/// The turn goes with the reading, which ends soon after the request is given up.
async fn read<T: Send + 'static>(work: impl FnOnce(Stop) -> Result<T, Refused> + Send + 'static) -> Result<T, ApiError> {
    let turn = READING.acquire().await.map_err(|_| ApiError::internal("파일을 읽지 못했습니다."))?;
    let stop = Stop::default();
    let _gone = Gone(stop.clone());
    let reading = tokio::task::spawn_blocking(move || {
        let _turn = turn;
        work(stop)
    });
    reading.await.map_err(|_| refused(Refused::Broken))?.map_err(refused)
}

fn kept(stamp: Stamp) -> Option<Arc<Book>> {
    let mut books = BOOKS.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let at = books.iter().position(|(s, _)| *s == stamp)?;
    let entry = books.remove(at);
    let book = entry.1.clone();
    books.push(entry);
    Some(book)
}

fn keep(stamp: Stamp, book: Arc<Book>) {
    let mut books = BOOKS.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    books.retain(|(s, _)| *s != stamp);
    books.push((stamp, book));
    while books.len() > BOOKS_KEPT || (books.len() > 1 && books.iter().map(|b| b.1.bytes).sum::<usize>() > BOOKS_BYTES) {
        books.remove(0);
    }
}

fn kind_of(path: &std::path::Path) -> Result<Kind, ApiError> {
    path.extension()
        .and_then(|e| Kind::of(&e.to_string_lossy()))
        .ok_or_else(|| ApiError::bad_request("not_office", "여기에서 볼 수 있는 문서가 아닙니다."))
}

/// Gives the memory a file was read into back to the machine: some hundreds of megabytes stay with
/// the server otherwise.
fn trim() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    // SAFETY: takes no pointers; it only returns free memory of the allocator's.
    unsafe {
        libc::malloc_trim(0);
    }
}

fn json_response(body: Vec<u8>) -> Response {
    ([(CONTENT_TYPE, "application/json"), (CACHE_CONTROL, "no-store")], body).into_response()
}

/// An answer with the state of the file it is about.
#[derive(Serialize)]
struct Stamped<'a, T> {
    stamp: String,
    #[serde(flatten)]
    answer: &'a T,
}

fn body_of<T: Serialize>(answer: &T, stamp: Stamp) -> Result<Vec<u8>, Refused> {
    serde_json::to_vec(&Stamped { stamp: stamp.text(), answer }).map_err(|_| Refused::Broken)
}

/// The workbook in this state of the file: the one kept, or read now.
fn workbook(file: std::fs::File, stamp: Stamp, stop: Stop) -> Result<Arc<Book>, Refused> {
    // Looked for when the turn has come: the request before may have read it.
    if let Some(book) = kept(stamp) {
        return Ok(book);
    }
    let opened = office::open_with(file, Kind::Xlsx, &Limits::default(), stop.clone());
    trim();
    let Opened::Book(book) = opened? else { return Err(Refused::Broken) };
    let book = Arc::new(book);
    // One left half read is nobody's.
    if !stop.load(Ordering::Relaxed) {
        keep(stamp, book.clone());
    }
    Ok(book)
}

pub async fn model(State(_): State<AppState>, Authed(_): Authed, Query(wanted): Query<Wanted>) -> Result<Response, ApiError> {
    let (path, file, stamp) = opened(&wanted.path).await?;
    let kind = kind_of(&path)?;
    let body = read(move |stop| {
        if kind == Kind::Xlsx {
            return body_of(workbook(file, stamp, stop)?.meta(), stamp);
        }
        let opened = office::open_with(file, kind, &Limits::default(), stop);
        let body = opened.and_then(|o| if let Opened::Model(value) = o { body_of(&value, stamp) } else { Err(Refused::Broken) });
        trim();
        body
    })
    .await?;
    Ok(json_response(body))
}

pub async fn rows(Authed(_): Authed, Query(wanted): Query<Wanted>) -> Result<Response, ApiError> {
    let (path, file, stamp) = opened(&wanted.path).await?;
    if kind_of(&path)? != Kind::Xlsx {
        return Err(ApiError::bad_request("not_office", "표 문서가 아닙니다."));
    }
    // Rows of another state of the file would go under sheets and styles that are not theirs.
    if wanted.v.is_some_and(|v| v != stamp.text()) {
        return Err(ApiError::conflict("changed", "파일이 바뀌었습니다. 다시 불러옵니다."));
    }
    let (sheet, from, count) = (wanted.sheet, wanted.from, wanted.count.unwrap_or(office::xlsx::WINDOW_ROWS));
    let body = read(move |stop| body_of(&workbook(file, stamp, stop)?.rows(sheet, from, count), stamp)).await?;
    Ok(json_response(body))
}

/// A picture inside the file. It is shown by an `img`; opened by itself it may run nothing.
pub async fn media(Authed(_): Authed, Query(wanted): Query<Wanted>) -> Result<Response, ApiError> {
    let (path, file, _) = opened(&wanted.path).await?;
    kind_of(&path)?;
    let part = wanted.part.ok_or_else(|| ApiError::bad_request("bad_path", "그림 이름이 없습니다."))?;
    let (kind, bytes) = read(move |_| office::media(file, &part)).await?;
    Ok((
        [
            (CONTENT_TYPE, kind),
            (X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (CACHE_CONTROL, "private, max-age=600"),
            (CONTENT_SECURITY_POLICY, "default-src 'none'; style-src 'unsafe-inline'; sandbox"),
        ],
        bytes,
    )
        .into_response())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;
    use std::time::{Duration, Instant};

    #[tokio::test]
    async fn requests_given_up_leave_no_more_readings_than_the_two_there_may_be() {
        static NOW: AtomicUsize = AtomicUsize::new(0);
        static MOST: AtomicUsize = AtomicUsize::new(0);
        let start = Instant::now();
        for _ in 0..8 {
            // A reading that would take ten seconds, for a page closed at once.
            let request = tokio::spawn(read(|stop| {
                MOST.fetch_max(NOW.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
                let start = Instant::now();
                while !stop.load(Ordering::Relaxed) && start.elapsed() < Duration::from_secs(10) {
                    std::thread::sleep(Duration::from_millis(1));
                }
                NOW.fetch_sub(1, Ordering::SeqCst);
                Ok(())
            }));
            tokio::time::sleep(Duration::from_millis(50)).await;
            request.abort();
        }
        assert!(MOST.load(Ordering::SeqCst) <= 2, "{} at once", MOST.load(Ordering::SeqCst));
        let _turns = READING.acquire_many(2).await.unwrap();
        assert_eq!(NOW.load(Ordering::SeqCst), 0, "a turn comes back when its reading has ended");
        assert!(start.elapsed() < Duration::from_secs(5), "and that is soon after nobody waits");
    }
}
