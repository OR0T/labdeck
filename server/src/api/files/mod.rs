//! Browsing folders and managing files of the machine labdeck runs on.
//!
//! Anyone signed in already has a terminal, so the reach is that of the server's user.
//! Mistakes must be recoverable (trash, conflict checks, atomic replaces) and nothing
//! served here may run as a script in this app's origin.

mod archive;
mod content;
mod gds;
mod info;
mod listing;
mod npy;
mod office;
mod ops;
pub(super) mod safety;
mod search;
mod text;
mod trash;
mod zip;

pub use gds::GdsCache;

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use axum::body::Body;
use axum::extract::{DefaultBodyLimit, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::app::AppState;
use crate::auth::Authed;
use crate::error::{ApiError, Body as JsonBody};

use content::{receive, Partial};
use safety::{decode_path, io_error, random_tag};

const ATTACH_LIMIT: u64 = 100 * 1024 * 1024;
const ATTACH_DAYS: u64 = 30;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/files/list", get(listing::list))
        .route("/api/files/watch", get(listing::watch))
        .route("/api/files/info", get(info::info))
        .route("/api/files/search", get(search::search))
        // Uploads are counted as they arrive, against a limit far above axum's default.
        .route("/api/files/content", get(content::content).put(content::upload).layer(DefaultBodyLimit::disable()))
        .merge(text::routes())
        .route("/api/files/office", get(office::model))
        .route("/api/files/office/rows", get(office::rows))
        .route("/api/files/office/media", get(office::media))
        .route("/api/files/archive", get(archive::list))
        .route("/api/files/npy", get(npy::show))
        .route("/api/files/attach", post(attach).layer(DefaultBodyLimit::disable()))
        .route("/api/files/ticket", post(ticket))
        .route("/api/files/zip-ticket", post(zip::zip_ticket))
        .route("/api/files/zip", get(zip::download_zip))
        .route("/api/files/mkdir", post(ops::mkdir))
        .route("/api/files/touch", post(ops::touch))
        .route("/api/files/rename", post(ops::rename))
        .route("/api/files/move", post(ops::move_items))
        .route("/api/files/copy", post(ops::copy_items))
        .route("/api/files/duplicate", post(ops::duplicate))
        .route("/api/files/chmod", post(ops::chmod))
        .route("/api/files/delete_permanent", post(ops::delete_permanent))
        .route("/api/files/trash", get(trash::list_trash).post(trash::trash_items))
        .route("/api/files/trash/restore", post(trash::restore_trash))
        .route("/api/files/trash/empty", post(trash::empty_trash))
        .merge(gds::routes())
}

/// How long a ticket for a download is good, in seconds.
const TICKET_SECONDS: i64 = 60;
/// The most tickets kept at once; the oldest give way, so asking cannot grow the server.
const TICKETS_KEPT: usize = 256;

/// One-time download tickets (for single files and streamed zip archives).
#[derive(Default)]
pub struct Tickets(Mutex<TicketStore>);

#[derive(Default)]
struct TicketStore {
    files: VecDeque<Ticket>,
    zips: VecDeque<ZipTicket>,
}

struct Ticket {
    ticket: String,
    path: PathBuf,
    cookies: Vec<String>,
    until: i64,
}

struct ZipTicket {
    ticket: String,
    paths: Vec<PathBuf>,
    name: String,
    cookies: Vec<String>,
    until: i64,
}

impl Tickets {
    pub(crate) fn give(&self, path: PathBuf, cookies: Vec<String>, now: i64) -> String {
        let ticket = crate::auth::new_token();
        let mut store = self.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        store.files.retain(|kept| now < kept.until);
        while store.files.len() >= TICKETS_KEPT {
            store.files.pop_front();
        }
        store.files.push_back(Ticket {
            ticket: ticket.clone(),
            path,
            cookies,
            until: now + TICKET_SECONDS,
        });
        ticket
    }

    pub(crate) fn spend(&self, ticket: &str, path: &Path, headers: &HeaderMap, now: i64) -> bool {
        let mut store = self.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let Some(at) = store.files.iter().position(|kept| kept.ticket == ticket) else {
            return false;
        };
        let Some(kept) = store.files.remove(at) else { return false };
        drop(store);
        let theirs = crate::auth::cookies_named(headers, crate::auth::COOKIE_NAME)
            .any(|token| kept.cookies.contains(&crate::auth::sha256_hex(token)));
        now < kept.until && kept.path == path && theirs
    }

    pub(crate) fn give_zip(&self, paths: Vec<PathBuf>, name: String, cookies: Vec<String>, now: i64) -> String {
        let ticket = crate::auth::new_token();
        let mut store = self.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        store.zips.retain(|kept| now < kept.until);
        while store.zips.len() >= TICKETS_KEPT {
            store.zips.pop_front();
        }
        store.zips.push_back(ZipTicket {
            ticket: ticket.clone(),
            paths,
            name,
            cookies,
            until: now + TICKET_SECONDS,
        });
        ticket
    }

    pub(crate) fn spend_zip(&self, ticket: &str, headers: &HeaderMap, now: i64) -> Option<(Vec<PathBuf>, String)> {
        let mut store = self.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let at = store.zips.iter().position(|kept| kept.ticket == ticket)?;
        let kept = store.zips.remove(at)?;
        drop(store);
        let theirs = crate::auth::cookies_named(headers, crate::auth::COOKIE_NAME)
            .any(|token| kept.cookies.contains(&crate::auth::sha256_hex(token)));
        (now < kept.until && theirs).then_some((kept.paths, kept.name))
    }
}

#[derive(Deserialize)]
struct Wanted {
    path: String,
}

/// A ticket for downloading the file at `path`.
async fn ticket(
    State(state): State<AppState>,
    Authed(_): Authed,
    headers: HeaderMap,
    JsonBody(wanted): JsonBody<Wanted>,
) -> Result<Json<Value>, ApiError> {
    let decoded = decode_path(&wanted.path)?;
    let cookies = crate::auth::cookies_named(&headers, crate::auth::COOKIE_NAME)
        .map(crate::auth::sha256_hex)
        .collect();
    Ok(Json(json!({"ticket": state.tickets.give(decoded, cookies, state.clock.now())})))
}

#[derive(Deserialize)]
struct Attach {
    name: String,
}

/// A name on disk holds 255 bytes, and an attachment's has the time and a tag before it.
const CLEAN_NAME_MAX: usize = 200;

/// Keeps letters (Hangul included), digits, dots, dashes and underscores.
fn clean_name(name: &str) -> String {
    let base = name.rsplit('/').next().unwrap_or("");
    let cleaned: String =
        base.chars().map(|c| if c.is_alphanumeric() || matches!(c, '.' | '-' | '_') { c } else { '_' }).collect();
    let cleaned = cleaned.trim_start_matches('.');
    if cleaned.is_empty() {
        return "file".to_string();
    }
    if cleaned.len() <= CLEAN_NAME_MAX {
        return cleaned.to_string();
    }
    let extension = cleaned.rfind('.').map(|at| &cleaned[at..]).filter(|e| e.len() <= 20).unwrap_or("");
    format!("{}{extension}", &cleaned[..cleaned.floor_char_boundary(CLEAN_NAME_MAX - extension.len())])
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
