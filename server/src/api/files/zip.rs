//! Streaming ZIP download of multiple files and folders without creating any temporary file.

use std::collections::HashSet;
use std::io::Read;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use axum::body::Body;
use axum::extract::{Query, State};
use axum::http::header::{CONTENT_DISPOSITION, CONTENT_TYPE, X_CONTENT_TYPE_OPTIONS};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::sync::mpsc;

use crate::app::AppState;
use crate::auth::Authed;
use crate::error::{ApiError, Body as JsonBody};

use super::content::disposition;
use super::safety::{decode_path, io_error, open_regular_nonblock, resolve_no_follow};

const CHUNK: usize = 64 * 1024;
const MAX_ZIP_ENTRIES: usize = 50_000;

/// Compile-time 256-entry IEEE 802.3 CRC-32 lookup table (~8-10x faster than bit-by-bit).
const CRC32_TABLE: [u32; 256] = {
    let mut table = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut crc = i as u32;
        let mut j = 0;
        while j < 8 {
            if crc & 1 != 0 {
                crc = (crc >> 1) ^ 0xEDB8_8320;
            } else {
                crc >>= 1;
            }
            j += 1;
        }
        table[i] = crc;
        i += 1;
    }
    table
};

fn crc32_update(mut crc: u32, data: &[u8]) -> u32 {
    crc = !crc;
    for &byte in data {
        crc = (crc >> 8) ^ CRC32_TABLE[((crc ^ byte as u32) & 0xFF) as usize];
    }
    !crc
}

#[derive(Deserialize)]
pub struct ZipTicketBody {
    pub paths: Vec<String>,
    pub name: Option<String>,
}

pub async fn zip_ticket(
    State(state): State<AppState>,
    Authed(_): Authed,
    headers: HeaderMap,
    JsonBody(body): JsonBody<ZipTicketBody>,
) -> Result<Json<Value>, ApiError> {
    if body.paths.is_empty() {
        return Err(ApiError::bad_request("empty", "내려받을 항목을 선택해 주세요."));
    }
    let mut resolved = Vec::with_capacity(body.paths.len());
    for raw in &body.paths {
        // Use resolve_no_follow so top-level symlinks are never silently followed into arbitrary directories.
        let p = resolve_no_follow(&decode_path(raw)?).await?;
        tokio::fs::symlink_metadata(&p).await.map_err(io_error)?;
        resolved.push(p);
    }
    let counted = resolved.clone();
    let count = tokio::task::spawn_blocking(move || entries(&counted)).await.map_err(|_| ApiError::internal("파일을 읽지 못했습니다."))?;
    if count > MAX_ZIP_ENTRIES {
        return Err(ApiError::new(StatusCode::PAYLOAD_TOO_LARGE, "too_many", "파일이 5만 개를 넘어 한 번에 내려받을 수 없습니다. 나누어 받아 주세요."));
    }
    let name = body
        .name
        .filter(|n| !n.trim().is_empty())
        .unwrap_or_else(|| {
            if resolved.len() == 1 {
                let base = resolved[0]
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "archive".to_string());
                format!("{base}.zip")
            } else {
                "archive.zip".to_string()
            }
        });
    let cookies = crate::auth::cookies_named(&headers, crate::auth::COOKIE_NAME)
        .map(crate::auth::sha256_hex)
        .collect();
    let ticket = state.tickets.give_zip(resolved, name, cookies, state.clock.now());
    Ok(Json(json!({"ticket": ticket})))
}

/// How many entries the archive would have; no longer counted once they are too many.
fn entries(roots: &[PathBuf]) -> usize {
    let mut stack = roots.to_vec();
    let mut count = 0;
    while let Some(path) = stack.pop() {
        let Ok(meta) = std::fs::symlink_metadata(&path) else { continue };
        if !meta.is_file() && !meta.is_dir() {
            continue;
        }
        count += 1;
        if count > MAX_ZIP_ENTRIES {
            break;
        }
        if let (true, Ok(folder)) = (meta.is_dir(), std::fs::read_dir(&path)) {
            stack.extend(folder.flatten().take(MAX_ZIP_ENTRIES + 1).map(|entry| entry.path()));
        }
    }
    count
}

#[derive(Deserialize)]
pub struct ZipQuery {
    pub ticket: String,
}

pub async fn download_zip(
    State(state): State<AppState>,
    Query(query): Query<ZipQuery>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let Some((paths, archive_name)) = state.tickets.spend_zip(&query.ticket, &headers, state.clock.now()) else {
        return Err(ApiError::unauthorized());
    };
    for p in &paths {
        tokio::fs::symlink_metadata(p).await.map_err(io_error)?;
    }

    let (tx, rx) = mpsc::channel::<Result<Vec<u8>, std::io::Error>>(16);
    tokio::task::spawn_blocking(move || {
        stream_zip(paths, tx);
    });

    let body_stream = futures_util::stream::unfold(rx, |mut rx| async move {
        let item = rx.recv().await?;
        Some((item, rx))
    });

    let mut resp_headers = HeaderMap::new();
    resp_headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/zip"));
    resp_headers.insert(X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    resp_headers.insert(CONTENT_DISPOSITION, disposition("attachment", &archive_name));
    Ok((StatusCode::OK, resp_headers, Body::from_stream(body_stream)).into_response())
}

struct CdEntry {
    name: Vec<u8>,
    crc: u32,
    size: u64,
    /// Its sizes are of eight bytes, as the head before the file said.
    large: bool,
    offset: u64,
    dos_time: u16,
    dos_date: u16,
    external_attr: u32,
    is_dir: bool,
}

fn unix_to_dos(secs: i64) -> (u16, u16) {
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    unsafe {
        libc::localtime_r(&secs, &mut tm);
    }
    let year = (tm.tm_year + 1900).clamp(1980, 2107) as u16;
    let month = (tm.tm_mon + 1).clamp(1, 12) as u16;
    let day = tm.tm_mday.clamp(1, 31) as u16;
    let hour = tm.tm_hour.clamp(0, 23) as u16;
    let min = tm.tm_min.clamp(0, 59) as u16;
    let sec = (tm.tm_sec.clamp(0, 59) / 2) as u16;
    let dos_time = (hour << 11) | (min << 5) | sec;
    let dos_date = ((year - 1980) << 9) | (month << 5) | day;
    (dos_time, dos_date)
}

struct ZipStreamer {
    tx: mpsc::Sender<Result<Vec<u8>, std::io::Error>>,
    offset: u64,
    entries: Vec<CdEntry>,
    /// What is not in the archive, and why.
    left: Vec<String>,
    aborted: bool,
}

/// Told in the archive itself, by a file that lists them: at most this many.
const MOST_LEFT: usize = 2000;
/// From this size on a file's sizes are written with eight bytes; a little below what four hold,
/// as the file may still grow.
const LARGE: u64 = 0xFFFF_FFFF - 64 * 1024 * 1024;

impl ZipStreamer {
    fn is_cancelled(&self) -> bool {
        self.aborted || self.tx.is_closed()
    }

    fn send(&mut self, bytes: Vec<u8>) -> bool {
        if self.is_cancelled() {
            self.aborted = true;
            return false;
        }
        self.offset = self.offset.saturating_add(bytes.len() as u64);
        if self.tx.blocking_send(Ok(bytes)).is_err() {
            self.aborted = true;
            return false;
        }
        true
    }

    fn abort_with_error(&mut self, err: std::io::Error) {
        self.aborted = true;
        let _ = self.tx.blocking_send(Err(err));
    }

    fn write_dir(&mut self, zip_name: &str, mtime: i64, mode: u32) -> bool {
        let mut name = zip_name.as_bytes().to_vec();
        if !name.ends_with(b"/") {
            name.push(b'/');
        }
        let (dos_time, dos_date) = unix_to_dos(mtime);
        let offset = self.offset;
        let mut hdr = Vec::with_capacity(30 + name.len());
        hdr.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        hdr.extend_from_slice(&20u16.to_le_bytes());
        hdr.extend_from_slice(&0x0800u16.to_le_bytes());
        hdr.extend_from_slice(&0u16.to_le_bytes());
        hdr.extend_from_slice(&dos_time.to_le_bytes());
        hdr.extend_from_slice(&dos_date.to_le_bytes());
        hdr.extend_from_slice(&0u32.to_le_bytes());
        hdr.extend_from_slice(&0u32.to_le_bytes());
        hdr.extend_from_slice(&0u32.to_le_bytes());
        hdr.extend_from_slice(&(name.len() as u16).to_le_bytes());
        hdr.extend_from_slice(&0u16.to_le_bytes());
        hdr.extend_from_slice(&name);
        if !self.send(hdr) {
            return false;
        }
        self.entries.push(CdEntry {
            name,
            crc: 0,
            size: 0,
            large: false,
            offset,
            dos_time,
            dos_date,
            external_attr: ((0o040000 | (mode & 0o7777)) << 16) | 0x10,
            is_dir: true,
        });
        true
    }

    fn write_file(&mut self, disk_path: &Path, zip_name: &str, mtime: i64, mode: u32) -> bool {
        // Open with O_NOFOLLOW | O_NONBLOCK and verify S_ISREG so FIFOs never hang and symlinks are never followed.
        let Ok((mut file, _)) = open_regular_nonblock(disk_path, false) else {
            self.leave(zip_name, UNREADABLE);
            return true;
        };
        let large = file.metadata().is_ok_and(|meta| meta.len() >= LARGE);
        self.write_from(&mut file, large, zip_name, mtime, mode)
    }

    fn leave(&mut self, zip_name: &str, why: &str) {
        if self.left.len() < MOST_LEFT {
            self.left.push(format!("{zip_name} ({why})"));
        } else if self.left.len() == MOST_LEFT {
            self.left.push("…".into());
        }
    }

    fn write_from(&mut self, file: &mut dyn Read, large: bool, zip_name: &str, mtime: i64, mode: u32) -> bool {
        let name = zip_name.as_bytes().to_vec();
        let (dos_time, dos_date) = unix_to_dos(mtime);
        let offset = self.offset;

        let mut hdr = Vec::with_capacity(30 + name.len());
        hdr.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        hdr.extend_from_slice(&(if large { 45u16 } else { 20 }).to_le_bytes());
        hdr.extend_from_slice(&0x0808u16.to_le_bytes()); // data descriptor + UTF-8
        hdr.extend_from_slice(&0u16.to_le_bytes()); // store
        hdr.extend_from_slice(&dos_time.to_le_bytes());
        hdr.extend_from_slice(&dos_date.to_le_bytes());
        hdr.extend_from_slice(&0u32.to_le_bytes());
        hdr.extend_from_slice(&0u32.to_le_bytes());
        hdr.extend_from_slice(&0u32.to_le_bytes());
        hdr.extend_from_slice(&(name.len() as u16).to_le_bytes());
        // Sizes of eight bytes after the file have to be announced here.
        hdr.extend_from_slice(&(if large { 20u16 } else { 0 }).to_le_bytes());
        hdr.extend_from_slice(&name);
        if large {
            hdr.extend_from_slice(&0x0001u16.to_le_bytes());
            hdr.extend_from_slice(&16u16.to_le_bytes());
            hdr.extend_from_slice(&[0; 16]);
        }
        if !self.send(hdr) {
            return false;
        }

        let mut crc = 0u32;
        let mut size = 0u64;
        let mut buf = vec![0u8; CHUNK];
        loop {
            match file.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    crc = crc32_update(crc, &buf[..n]);
                    size += n as u64;
                    if !self.send(buf[..n].to_vec()) {
                        return false;
                    }
                }
                Err(err) => {
                    // Abort stream instead of emitting a silently truncated entry with a valid descriptor.
                    self.abort_with_error(err);
                    return false;
                }
            }
        }

        let mut dd = Vec::with_capacity(24);
        dd.extend_from_slice(&0x0807_4b50u32.to_le_bytes());
        dd.extend_from_slice(&crc.to_le_bytes());
        if large || size >= 0xFFFF_FFFF {
            dd.extend_from_slice(&size.to_le_bytes());
            dd.extend_from_slice(&size.to_le_bytes());
        } else {
            dd.extend_from_slice(&(size as u32).to_le_bytes());
            dd.extend_from_slice(&(size as u32).to_le_bytes());
        }
        if !self.send(dd) {
            return false;
        }

        self.entries.push(CdEntry {
            name,
            crc,
            size,
            large: large || size >= 0xFFFF_FFFF,
            offset,
            dos_time,
            dos_date,
            external_attr: (0o100000 | (mode & 0o7777)) << 16,
            is_dir: false,
        });
        true
    }

    fn finish(mut self) {
        if self.is_cancelled() {
            return;
        }
        let cd_start = self.offset;
        let mut cd = Vec::new();
        let mut need_zip64 = self.entries.len() >= 0xFFFF || cd_start >= 0xFFFF_FFFF;

        for e in &self.entries {
            let needs_64_entry = e.large || e.offset >= 0xFFFF_FFFF;
            if needs_64_entry {
                need_zip64 = true;
            }
            let mut extra = Vec::new();
            if needs_64_entry {
                let mut fields = Vec::new();
                if e.large {
                    fields.extend_from_slice(&e.size.to_le_bytes());
                    fields.extend_from_slice(&e.size.to_le_bytes());
                }
                if e.offset >= 0xFFFF_FFFF {
                    fields.extend_from_slice(&e.offset.to_le_bytes());
                }
                extra.extend_from_slice(&0x0001u16.to_le_bytes());
                extra.extend_from_slice(&(fields.len() as u16).to_le_bytes());
                extra.extend_from_slice(&fields);
            }
            let flags: u16 = if e.is_dir { 0x0800 } else { 0x0808 };
            let version_needed: u16 = if needs_64_entry { 45 } else { 20 };
            let short = if e.large { u32::MAX } else { e.size as u32 };

            cd.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
            cd.extend_from_slice(&((3u16 << 8) | version_needed).to_le_bytes());
            cd.extend_from_slice(&version_needed.to_le_bytes());
            cd.extend_from_slice(&flags.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&e.dos_time.to_le_bytes());
            cd.extend_from_slice(&e.dos_date.to_le_bytes());
            cd.extend_from_slice(&e.crc.to_le_bytes());
            cd.extend_from_slice(&short.to_le_bytes());
            cd.extend_from_slice(&short.to_le_bytes());
            cd.extend_from_slice(&(e.name.len() as u16).to_le_bytes());
            cd.extend_from_slice(&(extra.len() as u16).to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&e.external_attr.to_le_bytes());
            cd.extend_from_slice(&(e.offset.min(0xFFFF_FFFF) as u32).to_le_bytes());
            cd.extend_from_slice(&e.name);
            cd.extend_from_slice(&extra);
        }

        let cd_size = cd.len() as u64;
        if cd_size >= 0xFFFF_FFFF {
            need_zip64 = true;
        }
        let count = self.entries.len() as u64;

        if need_zip64 {
            let z64_offset = cd_start + cd_size;
            cd.extend_from_slice(&0x0606_4b50u32.to_le_bytes());
            cd.extend_from_slice(&44u64.to_le_bytes());
            cd.extend_from_slice(&45u16.to_le_bytes());
            cd.extend_from_slice(&45u16.to_le_bytes());
            cd.extend_from_slice(&0u32.to_le_bytes());
            cd.extend_from_slice(&0u32.to_le_bytes());
            cd.extend_from_slice(&count.to_le_bytes());
            cd.extend_from_slice(&count.to_le_bytes());
            cd.extend_from_slice(&cd_size.to_le_bytes());
            cd.extend_from_slice(&cd_start.to_le_bytes());
            cd.extend_from_slice(&0x0706_4b50u32.to_le_bytes());
            cd.extend_from_slice(&0u32.to_le_bytes());
            cd.extend_from_slice(&z64_offset.to_le_bytes());
            cd.extend_from_slice(&1u32.to_le_bytes());
        }

        cd.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&(count.min(0xFFFF) as u16).to_le_bytes());
        cd.extend_from_slice(&(count.min(0xFFFF) as u16).to_le_bytes());
        cd.extend_from_slice(&(cd_size.min(0xFFFF_FFFF) as u32).to_le_bytes());
        cd.extend_from_slice(&(cd_start.min(0xFFFF_FFFF) as u32).to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());

        let _ = self.send(cd);
    }
}

/// The names in an archive. Two that are not UTF-8 can read the same, and unpacking would keep
/// only the last of them.
#[derive(Default)]
struct Names(HashSet<String>);

impl Names {
    fn own(&mut self, name: String) -> String {
        let mut own = name.clone();
        let mut n = 1;
        while !self.0.insert(own.clone()) {
            n += 1;
            let dot = name.rfind('.').filter(|at| *at > name.rfind('/').map_or(0, |slash| slash + 1)).unwrap_or(name.len());
            own = format!("{} ({n}){}", &name[..dot], &name[dot..]);
        }
        own
    }
}

const UNREADABLE: &str = "읽을 수 없음";
const LINK: &str = "다른 곳을 가리키는 링크";

fn stream_zip(paths: Vec<PathBuf>, tx: mpsc::Sender<Result<Vec<u8>, std::io::Error>>) {
    let mut writer = ZipStreamer { tx, offset: 0, entries: Vec::new(), left: Vec::new(), aborted: false };
    let mut visited_dirs: HashSet<(u64, u64)> = HashSet::new();
    let mut emitted = 0usize;
    let roots = paths.clone();
    let mut names = Names::default();

    for root in paths {
        if writer.is_cancelled() || emitted >= MAX_ZIP_ENTRIES {
            break;
        }
        let base_name = root
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "root".to_string());
        let Ok(meta) = std::fs::symlink_metadata(&root) else {
            writer.leave(&base_name, UNREADABLE);
            continue;
        };
        if meta.file_type().is_symlink() {
            writer.leave(&base_name, LINK); // Never follow top-level symlinks when archiving.
            continue;
        }
        let base_name = names.own(base_name);
        if meta.is_file() {
            emitted += 1;
            writer.write_file(&root, &base_name, meta.mtime(), meta.mode());
        } else if meta.is_dir() {
            let mut stack = vec![(root, base_name)];
            while let Some((dir, prefix)) = stack.pop() {
                if writer.is_cancelled() || emitted >= MAX_ZIP_ENTRIES {
                    break;
                }
                let Ok(dmeta) = std::fs::symlink_metadata(&dir) else { continue };
                if dmeta.file_type().is_symlink() {
                    continue;
                }
                if !visited_dirs.insert((dmeta.dev(), dmeta.ino())) {
                    continue;
                }
                emitted += 1;
                if !writer.write_dir(&prefix, dmeta.mtime(), dmeta.mode()) {
                    break;
                }
                let Ok(rd) = std::fs::read_dir(&dir) else {
                    writer.leave(&format!("{prefix}/"), UNREADABLE);
                    continue;
                };
                let budget = MAX_ZIP_ENTRIES.saturating_sub(emitted).saturating_add(1);
                let mut children: Vec<PathBuf> = rd.flatten().take(budget).map(|e| e.path()).collect();
                children.sort();
                for child in children.into_iter().rev() {
                    if writer.is_cancelled() {
                        break;
                    }
                    let cname = child.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    let Ok(cmeta) = std::fs::symlink_metadata(&child) else {
                        writer.leave(&format!("{prefix}/{cname}"), UNREADABLE);
                        continue;
                    };
                    if cmeta.file_type().is_symlink() {
                        writer.leave(&format!("{prefix}/{cname}"), LINK); // Never follow symlinks when archiving directories.
                        continue;
                    }
                    let rel = names.own(format!("{prefix}/{cname}"));
                    if cmeta.is_dir() {
                        if stack.len() < MAX_ZIP_ENTRIES {
                            stack.push((child, rel));
                        }
                    } else if cmeta.is_file() {
                        emitted += 1;
                        if emitted > MAX_ZIP_ENTRIES {
                            break;
                        }
                        if !writer.write_file(&child, &rel, cmeta.mtime(), cmeta.mode()) {
                            break;
                        }
                    }
                }
            }
        }
    }
    if emitted >= MAX_ZIP_ENTRIES && !writer.is_cancelled() && entries(&roots) > MAX_ZIP_ENTRIES {
        // It grew since the ticket was given: a broken download, not an archive that looks whole.
        writer.abort_with_error(std::io::Error::other("too many files for one archive"));
    }
    if !writer.left.is_empty() && !writer.is_cancelled() {
        let text = format!("이 ZIP에 들어가지 못한 것\n\n{}\n", writer.left.join("\n"));
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_secs() as i64);
        writer.write_from(&mut text.as_bytes(), false, &names.own("빠진 파일.txt".into()), now, 0o644);
    }
    writer.finish();
}
