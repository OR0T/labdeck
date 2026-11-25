//! One user, one password. A setup code printed on the server sets or resets it.

use std::collections::VecDeque;
use std::sync::Mutex;

use argon2::password_hash::rand_core::OsRng;
use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::Argon2;
use axum::extract::FromRequestParts;
use axum::http::header::{COOKIE, USER_AGENT};
use axum::http::request::Parts;
use axum::http::HeaderMap;
use base64::Engine;
use rand::Rng;
use sha2::{Digest, Sha256};

use crate::app::AppState;
use crate::error::ApiError;
use crate::store::Store;

pub const COOKIE_NAME: &str = "labdeck_session";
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

pub fn new_token() -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(rand::random::<[u8; 32]>())
}

/// Counts failed password and setup-code attempts so guessing is slow.
#[derive(Default)]
pub struct Limiter(Mutex<VecDeque<i64>>);

impl Limiter {
    /// Counts an attempt before it is checked, so requests sent side by side cannot all
    /// get through. Returns false when the minute's allowance is already spent.
    pub fn attempt(&self, now: i64) -> bool {
        let mut attempts = self.0.lock().unwrap_or_else(|p| p.into_inner());
        while attempts.front().is_some_and(|t| *t <= now - 60) {
            attempts.pop_front();
        }
        if attempts.len() >= FAILURES_PER_MINUTE {
            return false;
        }
        attempts.push_back(now);
        true
    }

    /// Takes back the attempt counted at `now`: it turned out to be right.
    pub fn succeeded(&self, now: i64) {
        let mut attempts = self.0.lock().unwrap_or_else(|p| p.into_inner());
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

pub fn device_from_headers(state: &AppState, headers: &HeaderMap) -> Option<Device> {
    let now = state.clock.now();
    let row = cookies_named(headers, COOKIE_NAME).find_map(|token| state.store.device_by_token(&sha256_hex(token), now).ok().flatten())?;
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
        device_from_headers(state, &parts.headers).map(Authed).ok_or_else(ApiError::unauthorized)
    }
}
