//! One user, one password. A setup code printed on the server sets or resets it.

use std::collections::VecDeque;
use std::sync::Mutex;

use argon2::password_hash::rand_core::OsRng;
use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::Argon2;
use axum::extract::FromRequestParts;
use axum::http::header::{COOKIE, USER_AGENT};
use axum::http::request::Parts;
use axum::http::{HeaderMap, Method, Uri};
use base64::Engine;
use rand::Rng;
use sha2::{Digest, Sha256};

use crate::app::AppState;
use crate::error::ApiError;
use crate::store::Store;

pub const COOKIE_NAME: &str = "labdeck_session";
/// The header the page sends its device key in. A browser sends a `localhost` cookie to every
/// port of `localhost`, so a program on another port is handed the cookie; the key is kept in
/// the page's storage, which is its origin's alone, port and all. A device is the two together.
pub const KEY_HEADER: &str = "x-labdeck-key";
pub const SETUP_CODE_SECONDS: i64 = 10 * 60;
pub const REMEMBER_SECONDS: i64 = 365 * 24 * 3600;
pub const SESSION_SECONDS: i64 = 12 * 3600;
pub const MIN_PASSWORD_CHARS: usize = 10;
const FAILURES_PER_MINUTE: usize = 8;
// No 0/O or 1/I, so the code can be typed on a phone from a terminal.
const CODE_ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";

pub trait Clock: Send + Sync {
    /// Seconds since the Unix epoch.
    fn now(&self) -> i64;
}

pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> i64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0)
    }
}

pub fn sha256_hex(text: &str) -> String {
    hex::encode(Sha256::digest(text.as_bytes()))
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Stores a new setup code (replacing any earlier one) and returns it for printing.
pub fn create_setup_code(store: &Store, now: i64) -> crate::store::Result<String> {
    let mut rng = rand::thread_rng();
    let code: String = (0..12).map(|_| CODE_ALPHABET[rng.gen_range(0..CODE_ALPHABET.len())] as char).collect();
    store.set_meta("setup_code_hash", &sha256_hex(&code))?;
    store.set_meta("setup_code_expires", &(now + SETUP_CODE_SECONDS).to_string())?;
    Ok(code)
}

/// People type the code with dashes, spaces or lower case.
pub fn normalize_code(typed: &str) -> String {
    typed.chars().filter(|c| c.is_ascii_alphanumeric()).map(|c| c.to_ascii_uppercase()).collect()
}

pub fn setup_code_matches(store: &Store, typed: &str, now: i64) -> crate::store::Result<bool> {
    let (Some(hash), Some(expires)) = (store.meta("setup_code_hash")?, store.meta("setup_code_expires")?) else {
        return Ok(false);
    };
    let live = expires.parse::<i64>().is_ok_and(|e| now < e);
    Ok(constant_time_eq(sha256_hex(&normalize_code(typed)).as_bytes(), hash.as_bytes()) && live)
}

pub fn hash_password(password: &str) -> String {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default().hash_password(password.as_bytes(), &salt).expect("argon2 with default parameters").to_string()
}

pub fn verify_password(password: &str, stored: &str) -> bool {
    PasswordHash::new(stored).is_ok_and(|hash| Argon2::default().verify_password(password.as_bytes(), &hash).is_ok())
}

/// What a device is found by: its cookie and its key. The dot is in neither, so no two other
/// halves make the same text. The mark in front tells it from a hash of a cookie alone, which
/// the store does not keep (see `Store::open`).
pub fn session_hash(token: &str, key: &str) -> String {
    format!("{}{}", crate::store::KEYED, sha256_hex(&format!("{token}.{key}")))
}

pub fn new_token() -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(rand::random::<[u8; 32]>())
}

/// The six digits an authenticator app shows for this key in this half minute (RFC 6238).
pub fn totp_code(secret: &[u8], step: i64) -> String {
    use hmac::{Hmac, Mac};
    let mut mac = Hmac::<sha1::Sha1>::new_from_slice(secret).expect("a key of any length");
    mac.update(&(step as u64).to_be_bytes());
    let hash = mac.finalize().into_bytes();
    let at = (hash[19] & 0x0f) as usize;
    let number = u32::from_be_bytes([hash[at], hash[at + 1], hash[at + 2], hash[at + 3]]) & 0x7fff_ffff;
    format!("{:06}", number % 1_000_000)
}

/// The half minute this code belongs to: now or one to either side, for a clock that is a
/// little off, and later than `after`, so a code works once.
pub fn totp_step(secret: &[u8], code: &str, now: i64, after: i64) -> Option<i64> {
    let code: String = code.chars().filter(|c| !c.is_whitespace()).collect();
    let same = |right: String| right.len() == code.len() && right.bytes().zip(code.bytes()).fold(0, |all, (a, b)| all | (a ^ b)) == 0;
    (now / 30 - 1..=now / 30 + 1).find(|step| *step > after && same(totp_code(secret, *step)))
}

/// The key the way authenticator apps take it: base32 without padding.
pub fn base32(bytes: &[u8]) -> String {
    const LETTERS: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
    let (mut text, mut bits, mut held) = (String::new(), 0u32, 0u32);
    for byte in bytes {
        bits = (bits << 8) | u32::from(*byte);
        held += 8;
        while held >= 5 {
            held -= 5;
            text.push(LETTERS[((bits >> held) & 31) as usize] as char);
        }
    }
    if held > 0 {
        text.push(LETTERS[((bits << (5 - held)) & 31) as usize] as char);
    }
    text
}

/// Counts failed password and setup-code attempts so guessing is slow.
pub struct Limiter {
    /// So many failures within so many seconds; every rule holds.
    rules: &'static [(usize, i64)],
    attempts: Mutex<VecDeque<i64>>,
}

/// On the machine itself.
const LOCAL: &[(usize, i64)] = &[(FAILURES_PER_MINUTE, 60)];
/// Under the outside name anyone can try, and all of them come in through the one tunnel.
const OUTSIDE: &[(usize, i64)] = &[(5, 60), (20, 3600)];

impl Default for Limiter {
    fn default() -> Self {
        Limiter { rules: LOCAL, attempts: Mutex::default() }
    }
}

impl Limiter {
    pub fn outside() -> Self {
        Limiter { rules: OUTSIDE, attempts: Mutex::default() }
    }

    /// Counts an attempt before it is checked, so requests sent side by side cannot all
    /// get through. Returns false when an allowance is already spent.
    pub fn attempt(&self, now: i64) -> bool {
        let mut attempts = self.attempts.lock().unwrap_or_else(|p| p.into_inner());
        let longest = self.rules.iter().map(|(_, seconds)| *seconds).max().unwrap_or(0);
        while attempts.front().is_some_and(|t| *t <= now - longest) {
            attempts.pop_front();
        }
        if self.rules.iter().any(|(most, seconds)| attempts.iter().filter(|t| **t > now - seconds).count() >= *most) {
            return false;
        }
        attempts.push_back(now);
        true
    }

    /// Takes back the attempt counted at `now`: it turned out to be right.
    pub fn succeeded(&self, now: i64) {
        let mut attempts = self.attempts.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(at) = attempts.iter().rposition(|t| *t == now) {
            attempts.remove(at);
        }
    }
}

/// A short name for the device list, such as "iPhone · Safari".
pub fn device_label(headers: &HeaderMap) -> String {
    let ua = headers.get(USER_AGENT).and_then(|v| v.to_str().ok()).unwrap_or("");
    let device = [("iPhone", "iPhone"), ("iPad", "iPad"), ("Android", "Android"), ("Macintosh", "Mac"), ("Windows", "Windows"), ("Linux", "Linux")]
        .iter()
        .find(|(needle, _)| ua.contains(needle))
        .map(|(_, name)| *name);
    let browser = [("Edg", "Edge"), ("CriOS", "Chrome"), ("FxiOS", "Firefox"), ("Firefox", "Firefox"), ("Chrome", "Chrome"), ("Safari", "Safari")]
        .iter()
        .find(|(needle, _)| ua.contains(needle))
        .map(|(_, name)| *name);
    match (device, browser) {
        (Some(d), Some(b)) => format!("{d} · {b}"),
        (Some(d), None) => d.to_string(),
        (None, Some(b)) => b.to_string(),
        (None, None) => "알 수 없는 기기".to_string(),
    }
}

/// Every cookie of the name. A page on a sibling host can plant one of the same name, which
/// the browser may send first, so the first one is not always ours.
pub fn cookies_named<'a>(headers: &'a HeaderMap, wanted: &'a str) -> impl Iterator<Item = &'a str> {
    headers.get_all(COOKIE).iter().filter_map(|v| v.to_str().ok()).flat_map(|v| v.split(';')).filter_map(move |pair| {
        let (name, value) = pair.trim().split_once('=')?;
        (name == wanted).then_some(value)
    })
}

#[derive(Debug, Clone)]
pub struct Device {
    pub id: i64,
    pub label: String,
}

/// Whether the browser asks for this address itself, where no header can be added: a
/// WebSocket, a picture, a video, a file's content shown in the app. Only asked for, never
/// changed. A download is a page of its own, whose address the browser keeps: it goes by a
/// ticket instead (see `api::files`).
fn asked_by_address(method: &Method, uri: &Uri) -> bool {
    let path = uri.path();
    let image = path.strip_prefix("/api/panes/").is_some_and(|rest| rest.ends_with("/conversation/image"));
    let download = uri.query().is_some_and(|query| query.split('&').any(|pair| pair == "download" || pair.starts_with("download=")));
    *method == Method::GET && (matches!(path, "/ws/term" | "/ws/events" | "/api/wallpaper" | "/api/files/office/media") || image || (path == "/api/files/content" && !download))
}

/// The key the request carries: in its header, or in the address where a header cannot be added.
fn key_of<'a>(headers: &'a HeaderMap, method: &Method, uri: &'a Uri) -> Option<&'a str> {
    let header = headers.get(KEY_HEADER).and_then(|v| v.to_str().ok());
    let query = || uri.query().filter(|_| asked_by_address(method, uri))?.split('&').find_map(|pair| pair.strip_prefix("key="));
    header.or_else(query).filter(|key| !key.is_empty())
}

pub fn device_from_request(state: &AppState, headers: &HeaderMap, method: &Method, uri: &Uri) -> Option<Device> {
    let now = state.clock.now();
    let key = key_of(headers, method, uri)?;
    let row = cookies_named(headers, COOKIE_NAME).find_map(|token| state.store.device_by_token(&session_hash(token, key), now).ok().flatten())?;
    // Writing on every request would be wasteful; a minute is fine for "last seen".
    if now - row.seen >= 60 {
        let _ = state.store.touch_device(row.id, now);
    }
    Some(Device { id: row.id, label: row.label })
}

/// Whether the device's session is still good. Asked by open sockets, so it counts as use.
pub fn device_signed_in(state: &AppState, id: i64) -> bool {
    let now = state.clock.now();
    match state.store.device_seen(id, now) {
        Ok(Some(seen)) => {
            if now - seen >= 60 {
                let _ = state.store.touch_device(id, now);
            }
            true
        }
        _ => false,
    }
}

/// Handlers that take this run only for a signed-in device.
pub struct Authed(pub Device);

impl FromRequestParts<AppState> for Authed {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Self::Rejection> {
        device_from_request(state, &parts.headers, &parts.method, &parts.uri).map(Authed).ok_or_else(ApiError::unauthorized)
    }
}
