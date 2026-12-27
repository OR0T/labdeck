//! Answers sent gzip-packed to a browser that takes them so: over a phone's network the app and
//! the long lists arrive in a fraction of the time.

use std::collections::HashMap;
use std::io::Write;
use std::sync::{LazyLock, Mutex};

use axum::body::{to_bytes, Body, Bytes, HttpBody};
use axum::extract::Request;
use axum::http::header::{ACCEPT_ENCODING, CONTENT_ENCODING, CONTENT_LENGTH, CONTENT_RANGE, CONTENT_TYPE, VARY};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use flate2::write::GzEncoder;
use flate2::Compression;

/// A shorter answer fits in a packet or two as it is.
const LEAST: u64 = 2048;

/// Whether the one who asks takes gzip.
pub fn takes(headers: &HeaderMap) -> bool {
    let named = |part: &str| {
        let mut words = part.split(';').map(str::trim);
        words.next() == Some("gzip") && !words.any(|word| word.strip_prefix("q=").is_some_and(|q| q.parse() == Ok(0.0)))
    };
    headers.get_all(ACCEPT_ENCODING).iter().filter_map(|value| value.to_str().ok()).any(|value| value.split(',').any(named))
}

fn gzip(data: &[u8], level: Compression) -> Bytes {
    let mut packer = GzEncoder::new(Vec::with_capacity(data.len() / 4), level);
    packer.write_all(data).and_then(|()| packer.finish()).expect("a vector takes every byte").into()
}

/// A part of the app, packed. It is packed once and kept: its name changes with what it holds.
pub async fn part(name: &str, data: std::borrow::Cow<'static, [u8]>) -> Bytes {
    static KEPT: LazyLock<Mutex<HashMap<String, Bytes>>> = LazyLock::new(Mutex::default);
    let kept = || KEPT.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(packed) = kept().get(name) {
        return packed.clone();
    }
    let packed = tokio::task::spawn_blocking(move || gzip(&data, Compression::default())).await.expect("packing does not panic");
    kept().insert(name.to_string(), packed.clone());
    packed
}

/// Packs the JSON the app's own addresses answer. Everything else goes as it is: streams, and
/// the files the owner opens or downloads.
pub async fn answers(request: Request, next: Next) -> Response {
    let takes = takes(request.headers());
    let response = next.run(request).await;
    let headers = response.headers();
    let json = headers.get(CONTENT_TYPE).is_some_and(|kind| kind == "application/json");
    // A stream does not say how long it is.
    let long = response.body().size_hint().exact().is_some_and(|size| size >= LEAST);
    if !takes || !json || !long || headers.contains_key(CONTENT_ENCODING) || headers.contains_key(CONTENT_RANGE) {
        return response;
    }
    let (mut parts, body) = response.into_parts();
    let Ok(data) = to_bytes(body, usize::MAX).await else { return StatusCode::INTERNAL_SERVER_ERROR.into_response() };
    // The quickest level: a list is packed anew for every answer.
    let packed = tokio::task::spawn_blocking(move || gzip(&data, Compression::fast())).await.expect("packing does not panic");
    parts.headers.remove(CONTENT_LENGTH);
    parts.headers.insert(CONTENT_ENCODING, HeaderValue::from_static("gzip"));
    parts.headers.append(VARY, HeaderValue::from_static("accept-encoding"));
    Response::from_parts(parts, Body::from(packed))
}
