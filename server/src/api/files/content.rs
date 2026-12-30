//! Reading and atomically writing file contents with range support, CSP, ETag concurrency checks,
//! CP949/UTF-8/BOM/CRLF text round-tripping, full-file binary checks, and symlink-safe saves.

use std::ffi::OsString;
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use axum::body::Body;
use axum::extract::{Query, State};
use axum::http::header::{
    ACCEPT_RANGES, CACHE_CONTROL, CONTENT_DISPOSITION, CONTENT_LENGTH, CONTENT_RANGE, CONTENT_SECURITY_POLICY,
    CONTENT_TYPE, ETAG, IF_MATCH, RANGE, X_CONTENT_TYPE_OPTIONS,
};
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::Json;
use futures_util::StreamExt;
use serde::Deserialize;
use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};

use crate::app::AppState;
use crate::auth::Authed;
use crate::error::ApiError;

use super::ops::mkdir_all_safe;
use super::safety::{
    check_not_state_dir, decode_path, io_error, open_regular_nonblock, random_tag, resolve_existing,
    resolve_no_follow, with_path_locks, write_error, DirFd,
};

const CHUNK: usize = 64 * 1024;
const SNIFF: usize = 8 * 1024;
const FULL_SNIFF_LIMIT: u64 = 2 * 1024 * 1024;

static HDR_ENCODING: HeaderName = HeaderName::from_static("x-labdeck-encoding");
static HDR_BOM: HeaderName = HeaderName::from_static("x-labdeck-bom");
static HDR_EOL: HeaderName = HeaderName::from_static("x-labdeck-eol");
static HDR_SYMLINK: HeaderName = HeaderName::from_static("x-labdeck-symlink");

#[derive(Deserialize)]
pub struct Target {
    pub path: Option<String>,
    pub download: Option<String>,
    pub ticket: Option<String>,
    pub decode: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TextEnc {
    Utf8,
    Cp949,
}

/// Formats a browser may show in place. Everything readable as text goes out as plain
/// text, HTML and scripts included, so nothing a file holds can run with this app's cookie.
enum Shown {
    As(&'static str),
    Text(TextEnc),
    Download,
}

const BINARY: &[&str] = &[
    "zip", "gz", "tgz", "tar", "bz2", "xz", "zst", "7z", "rar", "pt", "pth", "ckpt", "safetensors", "bin", "npy", "npz",
    "pkl", "pickle", "h5", "hdf5", "parquet", "feather", "db", "sqlite", "so", "o", "a", "exe", "dll", "class", "jar",
    "whl", "pyc", "gds", "oas", "doc", "docx", "xls", "xlsx", "ppt", "pptx", "iso", "dmg",
];

fn has_binary_control_bytes(bytes: &[u8]) -> bool {
    if memchr::memchr(0, bytes).is_some() {
        return true;
    }
    bytes.iter().any(|&b| {
        b < 0x20 && !matches!(b, b'\t' | b'\n' | b'\r' | 0x0C | 0x1B)
    })
}

/// CP949 as UTF-8, or None if any byte is not valid in it. The C library is not asked: musl, which
/// the released program is linked with, reads CP949 but does not write it.
pub(super) fn from_cp949(bytes: &[u8], allow_trailing_incomplete: bool) -> Option<String> {
    let strict = |bytes| encoding_rs::EUC_KR.decode_without_bom_handling_and_without_replacement(bytes).map(|text| text.into_owned());
    strict(bytes).or_else(|| match bytes.split_last() {
        Some((0x81..=0xFE, before)) if allow_trailing_incomplete => strict(before),
        _ => None,
    })
}

/// The text in CP949, or None if it holds a character CP949 lacks.
pub(super) fn to_cp949(text: &str) -> Option<Vec<u8>> {
    let (bytes, _, lacking) = encoding_rs::EUC_KR.encode(text);
    (!lacking).then(|| bytes.into_owned())
}

fn detect_text_encoding(bytes: &[u8], allow_partial_tail: bool) -> Option<TextEnc> {
    if memchr::memchr(0, bytes).is_some() {
        return None;
    }
    match std::str::from_utf8(bytes) {
        Ok(_) => return Some(TextEnc::Utf8),
        Err(error) if allow_partial_tail && error.error_len().is_none() => return Some(TextEnc::Utf8),
        Err(_) => {}
    }
    // Non-UTF-8: accept strict CP949 only if it has no binary control bytes and decodes cleanly.
    if has_binary_control_bytes(bytes) {
        return None;
    }
    if from_cp949(bytes, allow_partial_tail).is_some() {
        return Some(TextEnc::Cp949);
    }
    None
}

fn detect_eol(bytes: &[u8]) -> &'static str {
    let mut crlf = 0usize;
    let mut lf_only = 0usize;
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\r' && i + 1 < bytes.len() && bytes[i + 1] == b'\n' {
            crlf += 1;
            i += 2;
            continue;
        }
        if bytes[i] == b'\n' {
            lf_only += 1;
        }
        i += 1;
    }
    if crlf > 0 && crlf >= lf_only { "crlf" } else { "lf" }
}

/// The lines of a text, each with what ends it: a browser's text box makes `\n` of all of them.
fn lines_with_ends(text: &str) -> Vec<(&str, &str)> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find(['\r', '\n']) {
        let end = if rest[at..].starts_with("\r\n") { 2 } else { 1 };
        out.push((&rest[..at], &rest[at..at + end]));
        rest = &rest[at + end..];
    }
    out.push((rest, ""));
    out
}

/// An edited text with the line ends the file had, where it had more than one kind. None where
/// one kind will do. A line that is new gets the usual one.
fn with_ends_of(old: &str, new: &str, usual: &str) -> Option<String> {
    let before = lines_with_ends(old);
    let mut kinds = before.iter().map(|(_, end)| *end).filter(|end| !end.is_empty());
    let first = kinds.next()?;
    if kinds.all(|end| end == first) && first != "\r" {
        return None;
    }
    let after = lines_with_ends(new);
    let same = |pair: &(&(&str, &str), &(&str, &str))| pair.0 .0 == pair.1 .0;
    let head = before.iter().zip(&after).take_while(same).count();
    let most = before.len().min(after.len()) - head;
    let tail = before.iter().rev().zip(after.iter().rev()).take_while(same).count().min(most);
    let mut out = String::with_capacity(new.len() + before.len());
    for (n, (line, end)) in after.iter().enumerate() {
        out.push_str(line);
        if end.is_empty() {
            break;
        }
        let from_end = after.len() - n;
        let was = if n < head || before.len() == after.len() {
            before[n].1
        } else if from_end <= tail {
            before[before.len() - from_end].1
        } else {
            ""
        };
        out.push_str(if was.is_empty() { usual } else { was });
    }
    Some(out)
}

/// Only a potential text file needs a sample. A PDF byte range, for instance,
/// can go straight to that range without reading up to 2 MiB from the front.
async fn shown(
    path: &Path,
    file: &mut (impl tokio::io::AsyncRead + Unpin),
    len: u64,
    sniff_full: bool,
) -> std::io::Result<(Shown, Vec<u8>)> {
    let extension = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let mut sample = Vec::new();
    let detected = match extension.as_str() {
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
        "flac" => Shown::As("audio/flac"),
        "mp4" | "m4v" => Shown::As("video/mp4"),
        "webm" => Shown::As("video/webm"),
        "mov" => Shown::As("video/quicktime"),
        other if BINARY.contains(&other) => Shown::Download,
        _ => {
            // Check the whole file for editable text. A NUL after the first
            // 8 KiB must still prevent a binary file from becoming editable.
            let sniff_len = if sniff_full { len } else { len.min(SNIFF as u64) };
            sample.resize(sniff_len as usize, 0);
            file.read_exact(&mut sample).await?;
            detect_text_encoding(&sample, !sniff_full).map_or(Shown::Download, Shown::Text)
        }
    };
    Ok((detected, sample))
}

/// `filename*=UTF-8''…`, which carries any name without quoting problems.
pub fn disposition(kind: &str, name: &str) -> HeaderValue {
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

pub fn file_etag(meta: &std::fs::Metadata) -> String {
    format!("\"{}-{}-{}-{}\"", meta.mtime(), meta.mtime_nsec(), meta.len(), meta.ino())
}

pub fn stat_etag(st: &libc::stat) -> String {
    format!("\"{}-{}-{}-{}\"", st.st_mtime, st.st_mtime_nsec, st.st_size, st.st_ino)
}

pub async fn content(
    State(state): State<AppState>,
    Query(target): Query<Target>,
    headers: HeaderMap,
    method: Method,
    uri: Uri,
) -> Result<Response, ApiError> {
    let signed = crate::auth::device_from_request(&state, &headers, &method, &uri).is_some();
    let raw_target = target.path.as_deref();
    let asked = raw_target.zip(target.ticket.as_deref()).filter(|_| target.download.is_some());
    if !signed
        && !asked.is_some_and(|(path_str, ticket)| {
            decode_path(path_str)
                .ok()
                .is_some_and(|p| state.tickets.spend(ticket, &p, &headers, state.clock.now()))
        })
    {
        return Err(ApiError::unauthorized());
    }
    let decoded = decode_path(raw_target.ok_or_else(|| ApiError::bad_request("bad_path", "경로가 없습니다."))?)?;
    let is_symlink = match resolve_no_follow(&decoded).await {
        Ok(unfollowed) => tokio::fs::symlink_metadata(&unfollowed)
            .await
            .is_ok_and(|m| m.file_type().is_symlink()),
        Err(_) => false,
    };
    let path = resolve_existing(&decoded).await?;
    let open_path = path.clone();
    let (std_file, st) = tokio::task::spawn_blocking(move || open_regular_nonblock(&open_path, true))
        .await
        .map_err(|_| ApiError::internal("파일을 읽지 못했습니다."))?
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::InvalidInput {
                ApiError::bad_request("not_a_file", "파일이 아닙니다.")
            } else {
                io_error(e)
            }
        })?;

    let etag = stat_etag(&st);
    let len = st.st_size.max(0) as u64;
    let download = target.download.is_some();
    let want_decode = target.decode.is_some() && !download;

    let sniff_full = !download && len <= FULL_SNIFF_LIMIT;
    let mut file = tokio::fs::File::from_std(std_file);
    let (detected, sample) = shown(&path, &mut file, len, sniff_full).await.map_err(io_error)?;
    let (kind, inline, text_enc) = match detected {
        Shown::As(kind) => (kind, true, None),
        Shown::Text(TextEnc::Utf8) => ("text/plain; charset=utf-8", true, Some(TextEnc::Utf8)),
        Shown::Text(TextEnc::Cp949) => (
            if want_decode { "text/plain; charset=utf-8" } else { "text/plain; charset=euc-kr" },
            true,
            Some(TextEnc::Cp949),
        ),
        Shown::Download => ("application/octet-stream", false, None),
    };

    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let mut response_headers = HeaderMap::new();
    response_headers.insert(CONTENT_TYPE, HeaderValue::from_static(kind));
    response_headers.insert(X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    response_headers.insert(ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    response_headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    if let Ok(val) = HeaderValue::from_str(&etag) {
        response_headers.insert(ETAG, val);
    }
    if is_symlink {
        response_headers.insert(HDR_SYMLINK.clone(), HeaderValue::from_static("1"));
    }
    if let Some(enc) = text_enc {
        response_headers.insert(
            HDR_ENCODING.clone(),
            HeaderValue::from_static(match enc {
                TextEnc::Utf8 => "utf-8",
                TextEnc::Cp949 => "cp949",
            }),
        );
        if enc == TextEnc::Utf8 && sample.starts_with(&[0xEF, 0xBB, 0xBF]) {
            response_headers.insert(HDR_BOM.clone(), HeaderValue::from_static("1"));
        }
        response_headers.insert(HDR_EOL.clone(), HeaderValue::from_static(detect_eol(&sample)));
    }
    response_headers.insert(
        CONTENT_DISPOSITION,
        disposition(if inline && !download { "inline" } else { "attachment" }, &name),
    );
    let policy = match kind {
        "application/pdf" => "frame-ancestors 'self'",
        "image/svg+xml" => "sandbox; default-src 'none'; img-src data:; style-src 'unsafe-inline'; frame-ancestors 'self'",
        _ => "sandbox; frame-ancestors 'self'",
    };
    response_headers.insert(CONTENT_SECURITY_POLICY, HeaderValue::from_static(policy));

    // When `decode=1` is requested for an editable text file (<= 2 MiB), return UTF-8 with BOM
    // stripped and CRLF normalized to LF while preserving original metadata in X-Labdeck-* headers.
    if want_decode && sniff_full {
        if let Some(enc) = text_enc {
            let mut text = match enc {
                TextEnc::Utf8 => {
                    let slice = sample.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&sample);
                    String::from_utf8(slice.to_vec()).map_err(|_| ApiError::internal("텍스트를 해석하지 못했습니다."))?
                }
                TextEnc::Cp949 => {
                    from_cp949(&sample, false).ok_or_else(|| ApiError::internal("CP949 텍스트를 해석하지 못했습니다."))?
                }
            };
            if detect_eol(&sample) == "crlf" {
                text = text.replace("\r\n", "\n");
            }
            let bytes = text.into_bytes();
            response_headers.insert(CONTENT_LENGTH, HeaderValue::from(bytes.len()));
            return Ok((StatusCode::OK, response_headers, Body::from(bytes)).into_response());
        }
    }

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
pub struct Partial {
    pub path: PathBuf,
    pub keep: bool,
}

impl Drop for Partial {
    fn drop(&mut self) {
        if !self.keep {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

/// Writes the request body to a new file at `partial`, fsyncs it, refusing more than `limit` bytes.
pub async fn receive(body: Body, partial: &Partial, limit: u64) -> Result<u64, ApiError> {
    let too_large = || ApiError::new(StatusCode::PAYLOAD_TOO_LARGE, "too_large", "파일이 너무 큽니다.");
    let mut file = tokio::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&partial.path)
        .await
        .map_err(write_error)?;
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
    file.sync_all().await.map_err(write_error)?;
    Ok(size)
}

async fn receive_to_vec(body: Body, limit: u64) -> Result<Vec<u8>, ApiError> {
    let too_large = || ApiError::new(StatusCode::PAYLOAD_TOO_LARGE, "too_large", "파일이 너무 큽니다.");
    let mut stream = body.into_data_stream();
    let mut out = Vec::new();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|_| ApiError::bad_request("broken_upload", "올리는 중에 연결이 끊겼습니다."))?;
        if (out.len() as u64).saturating_add(chunk.len() as u64) > limit {
            return Err(too_large());
        }
        out.extend_from_slice(&chunk);
    }
    Ok(out)
}

#[derive(Deserialize)]
pub struct Upload {
    pub path: String,
    pub overwrite: Option<String>,
    pub if_match: Option<String>,
    pub mkdirs: Option<String>,
    pub edit: Option<String>,
    pub encoding: Option<String>,
    pub bom: Option<String>,
    pub eol: Option<String>,
}

pub async fn upload(
    State(state): State<AppState>,
    Authed(_): Authed,
    Query(target): Query<Upload>,
    headers: HeaderMap,
    body: Body,
) -> Result<Response, ApiError> {
    let decoded = decode_path(&target.path)?;
    if decoded == Path::new("/") || decoded.file_name().is_none() {
        return Err(ApiError::bad_request("bad_name", "올릴 파일의 이름이 올바르지 않습니다."));
    }
    let state_dir = state.config.state_dir.clone();
    if target.mkdirs.is_some() {
        if let Some(parent) = decoded.parent() {
            let parent_buf = parent.to_path_buf();
            let sd = state_dir.clone();
            tokio::task::spawn_blocking(move || mkdir_all_safe(&parent_buf, &sd))
                .await
                .map_err(|_| ApiError::internal("폴더를 만들지 못했습니다."))??;
        }
    }
    let dest = resolve_no_follow(&decoded).await?;
    check_not_state_dir(&dest, &state_dir)?;
    let folder = dest
        .parent()
        .ok_or_else(|| ApiError::bad_request("bad_name", "올릴 파일의 이름이 올바르지 않습니다."))?
        .to_path_buf();
    let dest_name = dest
        .file_name()
        .ok_or_else(|| ApiError::bad_request("bad_name", "올릴 파일의 이름이 올바르지 않습니다."))?
        .to_os_string();

    let exists = || ApiError::conflict("exists", "같은 이름의 파일이 이미 있습니다.");
    let overwrite = target.overwrite.is_some();
    let is_edit = target.edit.is_some();
    let expected_etag = target
        .if_match
        .or_else(|| headers.get(IF_MATCH).and_then(|v| v.to_str().ok()).map(str::to_string));

    // Pre-check existing destination before streaming body.
    let old = tokio::fs::symlink_metadata(&dest).await.ok();
    if let Some(ref meta) = old {
        if meta.is_dir() {
            return Err(exists());
        }
        if meta.file_type().is_symlink() && (is_edit || expected_etag.is_some()) {
            return Err(ApiError::bad_request(
                "symlink",
                "심볼릭 링크는 직접 편집하여 저장할 수 없습니다. 원본 파일을 열어 편집해 주세요.",
            ));
        }
        if !overwrite {
            return Err(exists());
        }
    }
    if let Some(expected) = &expected_etag {
        match &old {
            Some(meta) if meta.is_file() && file_etag(meta) == *expected => {}
            _ => {
                return Err(ApiError::conflict(
                    "changed",
                    "파일이 디스크에서 변경되었습니다. 다시 불러온 뒤 저장해 주세요.",
                ));
            }
        }
    }

    let announced = headers
        .get(CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<u64>().ok());
    if announced.is_some_and(|size| size > state.config.upload_limit) {
        return Err(ApiError::new(StatusCode::PAYLOAD_TOO_LARGE, "too_large", "파일이 너무 큽니다."));
    }

    // What the file holds now, for an edit: its line ends are not to change with it.
    let before = match &old {
        Some(meta) if is_edit && meta.is_file() && meta.len() <= FULL_SNIFF_LIMIT => {
            let bytes = tokio::fs::read(&dest).await.unwrap_or_default();
            if target.encoding.as_deref() == Some("cp949") { from_cp949(&bytes, false) } else { String::from_utf8(bytes).ok() }
        }
        _ => None,
    };
    let has_text_transform = before.as_ref().is_some_and(|text| text.contains('\r'))
        || target.encoding.as_deref() == Some("cp949")
        || target.bom.as_deref() == Some("1")
        || target.eol.as_deref() == Some("crlf");

    let tmp_name = OsString::from(format!(".labdeck-upload-{}.part", random_tag()));
    let mut partial = Partial { path: folder.join(&tmp_name), keep: false };

    let size = if has_text_transform {
        let raw_bytes = receive_to_vec(body, FULL_SNIFF_LIMIT.min(state.config.upload_limit)).await?;
        let text = String::from_utf8(raw_bytes)
            .map_err(|_| ApiError::bad_request("bad_text", "유효한 UTF-8 텍스트가 아닙니다."))?;
        let usual = if target.eol.as_deref() == Some("crlf") { "\r\n" } else { "\n" };
        let text = if let Some(kept) =
            before.as_deref().and_then(|old| with_ends_of(old.strip_prefix('\u{feff}').unwrap_or(old), &text, usual))
        {
            kept
        } else if target.eol.as_deref() == Some("crlf") {
            text.replace("\r\n", "\n").replace('\n', "\r\n")
        } else {
            text
        };
        let encoded_bytes = if target.encoding.as_deref() == Some("cp949") {
            to_cp949(&text).ok_or_else(|| {
                ApiError::bad_request(
                    "unencodable",
                    "CP949로 저장할 수 없는 문자가 포함되어 있습니다. 문자를 수정해 주세요.",
                )
            })?
        } else {
            let mut out = Vec::with_capacity(text.len() + 3);
            if target.bom.as_deref() == Some("1") {
                out.extend_from_slice(&[0xEF, 0xBB, 0xBF]);
            }
            out.extend_from_slice(text.as_bytes());
            out
        };
        let write_path = partial.path.clone();
        let written_len = encoded_bytes.len() as u64;
        tokio::task::spawn_blocking(move || -> std::io::Result<()> {
            let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(&write_path)?;
            f.write_all(&encoded_bytes)?;
            f.sync_all()?;
            Ok(())
        })
        .await
        .map_err(|_| ApiError::internal("파일을 저장하지 못했습니다."))?
        .map_err(write_error)?;
        written_len
    } else {
        receive(body, &partial, state.config.upload_limit).await?
    };

    // Atomically verify ETag/symlink, copy permissions, and place via pinned DirFd under lock.
    let dest_for_place = dest.clone();
    let folder_for_place = folder.clone();
    let tmp_for_place = tmp_name.clone();
    let sd = state_dir.clone();
    let new_etag = tokio::task::spawn_blocking(move || -> Result<String, ApiError> {
        with_path_locks(vec![dest_for_place.clone()], || {
            let dirfd = DirFd::open_verified(&folder_for_place).map_err(write_error)?;
            check_not_state_dir(&dest_for_place, &sd)?;

            let cur_st = dirfd.lstat_at(&dest_name).ok();
            if let Some(st) = cur_st {
                let ftype = st.st_mode & libc::S_IFMT;
                if ftype == libc::S_IFDIR {
                    return Err(ApiError::conflict("exists", "같은 이름의 폴더가 이미 있습니다."));
                }
                if ftype == libc::S_IFLNK && (is_edit || expected_etag.is_some()) {
                    return Err(ApiError::bad_request(
                        "symlink",
                        "심볼릭 링크는 직접 편집하여 저장할 수 없습니다. 원본 파일을 열어 편집해 주세요.",
                    ));
                }
            }

            if let Some(ref expected) = expected_etag {
                let matches = cur_st.is_some_and(|st| {
                    (st.st_mode & libc::S_IFMT) == libc::S_IFREG && stat_etag(&st) == *expected
                });
                if !matches {
                    return Err(ApiError::conflict(
                        "changed",
                        "파일이 디스크에서 변경되었습니다. 다시 불러온 뒤 저장해 주세요.",
                    ));
                }
            }

            if overwrite {
                if let Some(st) = cur_st {
                    if (st.st_mode & libc::S_IFMT) == libc::S_IFREG {
                        // A file shared with a group stays shared with it, where the account may say so.
                        dirfd.chgrp_nofollow(&tmp_for_place, st.st_gid);
                        dirfd.chmod_nofollow(&tmp_for_place, st.st_mode & 0o7777).map_err(write_error)?;
                    }
                }
                dirfd.rename_at(&tmp_for_place, &dirfd, &dest_name, false).map_err(write_error)?;
            } else {
                dirfd.rename_at(&tmp_for_place, &dirfd, &dest_name, true).map_err(|e| {
                    if e.kind() == std::io::ErrorKind::AlreadyExists {
                        ApiError::conflict("exists", "같은 이름의 파일이 이미 있습니다.")
                    } else {
                        write_error(e)
                    }
                })?;
            }
            dirfd.sync();
            let final_st = dirfd.lstat_at(&dest_name).map_err(io_error)?;
            Ok(stat_etag(&final_st))
        })
    })
    .await
    .map_err(|_| ApiError::internal("파일을 저장하지 못했습니다."))??;

    partial.keep = true;
    Ok((
        StatusCode::CREATED,
        Json(json!({"path": dest.to_string_lossy(), "size": size, "etag": new_etag})),
    )
        .into_response())
}

#[allow(dead_code)]
fn _unused_io(_: &dyn Read, _: &dyn Seek, _: &dyn AsRawFd) {}

#[cfg(test)]
mod tests {
    #[test]
    fn an_edit_keeps_the_line_ends_of_the_other_lines() {
        let ends = |old, new| super::with_ends_of(old, new, "\n");
        assert_eq!(ends("a\nb\n", "a\nc\n"), None);
        assert_eq!(ends("a\r\nb\r\n", "a\nc\n"), None);
        // One line changed, one put between, one taken out, one added at the end.
        assert_eq!(ends("a\r\nb\nc\r\nd", "a\nB\nc\nd").unwrap(), "a\r\nB\nc\r\nd");
        assert_eq!(ends("a\r\nb\nc\r\nd", "a\nx\nb\nc\nd").unwrap(), "a\r\nx\nb\nc\r\nd");
        assert_eq!(ends("a\r\nb\nc\r\nd", "a\nc\nd").unwrap(), "a\r\nc\r\nd");
        assert_eq!(ends("a\r\nb\nc", "a\nb\nc\nd").unwrap(), "a\r\nb\nc\nd");
        // Two places at once, and a progress line written with bare returns.
        assert_eq!(ends("a\r\nb\nc\r\nd\n", "A\nb\nC\nd\n").unwrap(), "A\r\nb\nC\r\nd\n");
        assert_eq!(ends("1%\r2%\rdone\nend\n", "1%\n2%\ndone\nEnd\n").unwrap(), "1%\r2%\rdone\nEnd\n");
        assert_eq!(ends("a\r\na\na\r\n", "a\n").unwrap(), "a\r\n");
        assert_eq!(ends("a\r\nb\n", "").unwrap(), "");
    }

    use super::*;

    #[tokio::test]
    async fn fixed_types_need_no_sample_even_for_a_two_mib_file() {
        for name in ["paper.PDF", "image.png", "figure.svg", "audio.wav", "movie.mp4", "weights.pt", "archive.zip"] {
            // The file length is known from stat. Any attempt to read a sample would hit EOF.
            let mut empty = tokio::io::empty();
            let (detected, sample) = shown(Path::new(name), &mut empty, FULL_SNIFF_LIMIT, true).await.unwrap();
            assert!(matches!(detected, Shown::As(_) | Shown::Download), "{name}");
            assert_eq!(sample.capacity(), 0, "{name}");
        }
    }

    #[tokio::test]
    async fn unknown_types_still_check_the_whole_editable_file_or_a_bounded_prefix() {
        let mut data = vec![b'a'; SNIFF + 1];
        data.push(0);
        let len = data.len() as u64;
        let path = Path::new("run.log");
        let (detected, sample) = shown(path, &mut data.as_slice(), len, true).await.unwrap();
        assert!(matches!(detected, Shown::Download));
        assert_eq!(sample.len(), data.len());
        let (detected, sample) = shown(path, &mut data.as_slice(), len, false).await.unwrap();
        assert!(matches!(detected, Shown::Text(TextEnc::Utf8)));
        assert_eq!(sample.len(), SNIFF);
    }

    #[test]
    fn cp949_is_written_as_it_was_read() {
        let mut read = 0;
        for lead in 0x81..=0xFEu8 {
            for trail in 0x41..=0xFEu8 {
                if let Some(text) = from_cp949(&[lead, trail], false) {
                    assert_eq!(to_cp949(&text).as_deref(), Some(&[lead, trail][..]), "{text}");
                    read += 1;
                }
            }
        }
        assert!(read > 17_000, "{read}");
    }

    #[test]
    fn cp949_is_refused_where_it_does_not_hold() {
        assert_eq!(to_cp949("가 😀"), None);
        assert_eq!(from_cp949(&[0xB0, 0xA1, 0xB0], false), None);
        // The end of a piece may cut a character.
        assert_eq!(from_cp949(&[0xB0, 0xA1, 0xB0], true).as_deref(), Some("가"));
        assert_eq!(from_cp949(&[0xB0, 0xA1, 0xFF], true), None);
        assert_eq!(from_cp949(&[0xB0, 0x0A, 0xB0, 0xA1], true), None);
    }
}
