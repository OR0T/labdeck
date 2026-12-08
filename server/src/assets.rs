//! Serves the built web app that is compiled into the binary.

use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE};
use axum::http::{StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use rust_embed::RustEmbed;

use crate::error::ApiError;

#[derive(RustEmbed)]
#[folder = "../web/dist"]
struct Dist;

/// A file of the app as it is.
pub fn data(path: &str) -> Option<std::borrow::Cow<'static, [u8]>> {
    Dist::get(path).map(|file| file.data)
}

/// One file of the web app, if there is one of that name.
pub fn file(path: &str) -> Option<Response> {
    let file = Dist::get(path)?;
    let mime = mime_guess::from_path(path).first_or_octet_stream();
    // Vite puts a content hash in every name under assets/, so those never change.
    let cache = if path.starts_with("assets/") { "public, max-age=31536000, immutable" } else { "no-cache" };
    Some(([(CONTENT_TYPE, mime.as_ref().to_string()), (CACHE_CONTROL, cache.to_string())], file.data).into_response())
}

pub async fn serve(uri: Uri) -> Response {
    let path = uri.path().trim_start_matches('/');
    if path == "api" || path == "ws" || path.starts_with("api/") || path.starts_with("ws/") {
        return ApiError::not_found("없는 주소입니다.").into_response();
    }
    if let Some(found) = file(path) {
        return found;
    }
    // Any other path is a screen inside the app; the app reads the address itself.
    match Dist::get("index.html") {
        Some(file) => ([(CONTENT_TYPE, "text/html; charset=utf-8"), (CACHE_CONTROL, "no-cache")], file.data)
            .into_response(),
        None => (StatusCode::SERVICE_UNAVAILABLE, "The web app has not been built. Run scripts/build.sh.")
            .into_response(),
    }
}
