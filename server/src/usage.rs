//! How much of the user's AI subscriptions is used, read from where the tools leave it:
//! Claude Code's limits as its status line command was told them, Codex's from its newest
//! conversation, Antigravity's from `agy /usage`. Only the numbers are taken: no account
//! names, no session names, nothing that was said.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::app::AppState;

/// How long an answer of Antigravity counts as new. Asking takes seconds of CPU.
const AGY_EVERY: i64 = 300;
const AGY_WAIT: Duration = Duration::from_secs(60);
/// A conversation file grows to tens of megabytes; the last limits are near its end.
const TAIL: u64 = 256 * 1024;
const NEWEST: usize = 5;

#[derive(Debug, Clone, Serialize)]
pub struct Window {
    /// `5h`, `7d`, or however long the tool says its window is.
    pub window: String,
    /// In percent.
    pub used: f64,
    pub resets_at: Option<i64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Tool {
    pub name: String,
    pub plan: String,
    /// When these numbers were told.
    pub at: i64,
    /// Asking again has failed since; the numbers are the last ones known.
    pub failed: bool,
    pub windows: Vec<Window>,
}

/// A window whose reset has passed has nothing used yet.
fn window(tag: &str, used: f64, resets_at: Option<i64>, now: i64) -> Window {
    match resets_at {
        Some(reset) if now >= reset => Window { window: tag.to_string(), used: 0.0, resets_at: None },
        _ => Window { window: tag.to_string(), used, resets_at },
    }
}

fn json(file: &Path) -> Option<Value> {
    serde_json::from_slice(&std::fs::read(file).ok()?).ok()
}

/// A time in seconds, whether the tool wrote it whole or with a fraction.
fn whole(value: &Value) -> Option<i64> {
    value.as_f64().map(|seconds| seconds as i64)
}

/// Seconds since 1970 of `2027-01-15T08:00:00…`, taken as UTC.
pub(crate) fn iso(text: &str) -> Option<i64> {
    let part = |from: usize, to: usize| text.get(from..to)?.parse::<i64>().ok();
    let (year, month, day) = (part(0, 4)?, part(5, 7)?, part(8, 10)?);
    let (hour, minute, second) = (part(11, 13)?, part(14, 16)?, part(17, 19)?);
    // Days from the civil date (Howard Hinnant's algorithm).
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let days = era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468;
    Some(days * 86_400 + hour * 3600 + minute * 60 + second)
}

/// Where labdeck's own status line command keeps what Claude Code told it.
fn claude_file(state_dir: &Path) -> PathBuf {
    state_dir.join("claude-usage.json")
}

/// Keeps the limits out of what Claude Code hands a status line command, and nothing else of
/// it. False when it told none, as with an API key: what was kept before stays.
pub fn record_claude(state_dir: &Path, input: &Value, now: i64) -> bool {
    let limits = &input["rate_limits"];
    let mut kept = serde_json::Map::new();
    for key in ["five_hour", "seven_day"] {
        if let Some(used) = limits[key]["used_percentage"].as_f64() {
            kept.insert(key.into(), serde_json::json!({"used": used, "resets_at": whole(&limits[key]["resets_at"])}));
        }
    }
    if kept.is_empty() {
        return false;
    }
    kept.insert("at".into(), now.into());
    let file = claude_file(state_dir);
    let partial = file.with_extension("json.part");
    std::fs::write(&partial, Value::Object(kept).to_string()).and_then(|()| std::fs::rename(&partial, &file)).is_ok()
}

/// The line labdeck's status line command shows when no other command is given: `5h 42% · 7d 12%`.
pub fn claude_line(input: &Value) -> String {
    let model = input["model"]["display_name"].as_str().map(str::to_string);
    let windows = [("5h", "five_hour"), ("7d", "seven_day")].into_iter().filter_map(|(tag, key)| Some(format!("{tag} {:.0}%", input["rate_limits"][key]["used_percentage"].as_f64()?)));
    model.into_iter().chain(windows).collect::<Vec<_>>().join(" · ")
}

fn claude_own(state_dir: &Path, now: i64) -> Option<Tool> {
    let kept = json(&claude_file(state_dir))?;
    let windows: Vec<Window> = [("5h", "five_hour"), ("7d", "seven_day")]
        .into_iter()
        .filter_map(|(tag, key)| Some(window(tag, kept[key]["used"].as_f64()?, whole(&kept[key]["resets_at"]), now)))
        .collect();
    (!windows.is_empty()).then(|| Tool { name: "Claude Code".into(), plan: String::new(), at: kept["at"].as_i64().unwrap_or(0), failed: false, windows })
}

/// Claude Code's limits: what labdeck's own status line command kept, or what another
/// recorder (`~/.cache/xu/claude-usage.json`) kept, whichever is newer.
pub fn claude(state_dir: &Path, home: &Path, now: i64) -> Option<Tool> {
    let (own, other) = (claude_own(state_dir, now), claude_other(home, now));
    match (own, other) {
        (Some(own), Some(other)) => Some(if own.at >= other.at { own } else { other }),
        (own, other) => own.or(other),
    }
}

fn claude_other(home: &Path, now: i64) -> Option<Tool> {
    let state = json(&home.join(".cache/xu/claude-usage.json"))?;
    let account = &state["accounts"][state["current"].as_str()?];
    let windows: Vec<Window> = [("5h", "five_hour"), ("7d", "seven_day")]
        .into_iter()
        .filter_map(|(tag, key)| Some(window(tag, account[key]["pct"].as_f64()?, whole(&account[key]["resets_at"]), now)))
        .collect();
    let at = ["five_hour", "seven_day"].into_iter().filter_map(|key| account[key]["t"].as_f64()).fold(0.0, f64::max) as i64;
    (!windows.is_empty()).then(|| Tool { name: "Claude Code".into(), plan: account["plan"].as_str().unwrap_or_default().into(), at, failed: false, windows })
}

/// `5h`, `7d`, `90m`.
fn tag(minutes: u64) -> String {
    match minutes {
        0 => "?".into(),
        m if m % 1440 == 0 => format!("{}d", m / 1440),
        m if m % 60 == 0 => format!("{}h", m / 60),
        m => format!("{m}m"),
    }
}

/// Keep the directory open until the candidate is read. Each lookup is relative to
/// a pinned directory, even if a folder is renamed during the scan.
struct Rollout {
    modified: SystemTime,
    day: Arc<File>,
    name: std::ffi::OsString,
}

fn directory(path: &Path) -> Option<File> {
    File::options().read(true).custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW).open(path).ok()
}

fn pinned(dir: &File) -> PathBuf {
    PathBuf::from(format!("/proc/self/fd/{}", dir.as_raw_fd()))
}

/// A resumed session can be in any day's folder. Keep only the newest five across all days.
fn newest(dir: File, depth: usize, files: &mut Vec<Rollout>) {
    let dir = Arc::new(dir);
    let Ok(entries) = std::fs::read_dir(pinned(&dir)) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(text) = name.to_str() else { continue };
        if depth > 0 {
            let width = if depth == 3 { 4 } else { 2 };
            if text.len() == width && text.bytes().all(|b| b.is_ascii_digit()) {
                if let Some(child) = directory(&entry.path()) {
                    newest(child, depth - 1, files);
                }
            }
        } else if text.starts_with("rollout-") && text.ends_with(".jsonl") {
            let Ok(meta) = entry.metadata() else { continue };
            if !meta.is_file() { continue; }
            let Ok(modified) = meta.modified() else { continue };
            let index = files.partition_point(|file| file.modified >= modified);
            if index < NEWEST {
                files.insert(index, Rollout { modified, day: dir.clone(), name });
                files.truncate(NEWEST);
            }
        }
    }
}

/// Ignore message text and other fields while parsing current and older limit events.
#[derive(Deserialize)]
struct Limits {
    rate_limits: Option<Value>,
}

#[derive(Deserialize)]
struct UsageEvent {
    timestamp: Option<String>,
    payload: Option<Limits>,
    msg: Option<Limits>,
    rate_limits: Option<Value>,
}

fn last_limits(file: &Rollout) -> Option<(i64, Value)> {
    let mut open = crate::claude::reading::open(&pinned(&file.day).join(&file.name)).ok()?;
    let size = open.metadata().ok()?.len();
    open.seek(SeekFrom::Start(size.saturating_sub(TAIL))).ok()?;
    let mut tail = Vec::with_capacity(size.min(TAIL) as usize);
    open.take(TAIL).read_to_end(&mut tail).ok()?;
    tail.rsplit(|b| *b == b'\n').find_map(|line| {
        if memchr::memmem::find(line, b"\"rate_limits\"").is_none() { return None; }
        let told: UsageEvent = serde_json::from_slice(line).ok()?;
        let limits = [told.payload.and_then(|p| p.rate_limits), told.msg.and_then(|m| m.rate_limits), told.rate_limits]
            .into_iter().flatten().find(Value::is_object)?;
        let at = told.timestamp.as_deref().and_then(iso).or_else(|| Some(file.modified.duration_since(UNIX_EPOCH).ok()?.as_secs() as i64))?;
        Some((at, limits))
    })
}

pub fn codex(home: &Path, now: i64) -> Option<Tool> {
    // The account may keep its folder on another disk, by a link. Below it none is followed.
    let sessions = directory(&home.join(".codex/sessions").canonicalize().ok()?)?;
    let mut files = Vec::with_capacity(NEWEST + 1);
    newest(sessions, 3, &mut files);
    let (at, limits) = files.iter().filter_map(last_limits).max_by_key(|(at, _)| *at)?;
    let windows: Vec<Window> = ["primary", "secondary"]
        .into_iter()
        .filter_map(|key| {
            let one = &limits[key];
            // An older form tells the seconds left when it was written.
            let reset = whole(&one["resets_at"]).or_else(|| at.checked_add(one["resets_in_seconds"].as_i64()?));
            Some(window(&tag(one["window_minutes"].as_u64().unwrap_or(0)), one["used_percent"].as_f64()?, reset, now))
        })
        .collect();
    let plan = limits["plan_type"].as_str().unwrap_or_default();
    let plan = plan.chars().take(1).flat_map(char::to_uppercase).chain(plan.chars().skip(1)).collect();
    (!windows.is_empty()).then(|| Tool { name: "Codex".into(), plan, at, failed: false, windows })
}

/// One group of models in Antigravity, with what is used of its two windows.
#[derive(Debug, Clone)]
struct Group {
    name: String,
    five: Option<(f64, Option<i64>)>,
    seven: Option<(f64, Option<i64>)>,
}

/// What Antigravity said when it was last asked from here.
#[derive(Default)]
pub struct Agy(Mutex<Asked>);

#[derive(Default)]
struct Asked {
    running: bool,
    tried: Option<i64>,
    failed: bool,
    got: Option<(i64, Vec<Group>)>,
}

/// The answer xu keeps, when it runs: `{ok, groups: [{name, five: {used, reset}, seven}]}`.
fn kept(home: &Path) -> Option<(i64, Vec<Group>)> {
    let state = json(&home.join(".cache/xu/agy-usage.json"))?;
    let at = state["ok"].as_f64().or_else(|| state["error"].is_null().then(|| state["t"].as_f64()).flatten())? as i64;
    let one = |window: &Value| Some((window["used"].as_f64()?, whole(&window["reset"])));
    let groups = state["groups"].as_array()?.iter().map(|group| Group { name: group["name"].as_str().unwrap_or_default().into(), five: one(&group["five"]), seven: one(&group["seven"]) });
    Some((at, groups.collect()))
}

/// The answer of `agy -p /usage --output-format json`.
fn parse_agy(text: &str) -> Option<Vec<Group>> {
    let answer: Value = serde_json::from_str(text).ok()?;
    if answer["status"] != "SUCCESS" {
        return None;
    }
    let groups = answer["command"]["data"]["groups"].as_array()?.iter().map(|group| {
        let bucket = |name: &str| {
            let bucket = group["buckets"].as_array()?.iter().find(|bucket| bucket["window"] == name)?;
            Some((100.0 * (1.0 - bucket["remaining_fraction"].as_f64()?), bucket["reset_time"].as_str().and_then(iso)))
        };
        Group { name: group["name"].as_str().unwrap_or_default().into(), five: bucket("5h"), seven: bucket("weekly") }
    });
    Some(groups.collect())
}

/// Asks the program. It calls no model, so it uses nothing of the quota; it sometimes
/// hangs, and is then ended together with what it started.
fn ask(program: &Path) -> Option<Vec<Group>> {
    use std::os::unix::process::CommandExt;
    let mut child = Command::new(program)
        .args(["-p", "/usage", "--output-format", "json", "--log-file", "/dev/null"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .ok()?;
    let until = Instant::now() + AGY_WAIT;
    // The answer is a few lines, well within what the pipe holds, so waiting first is safe.
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() < until => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                // SAFETY: the child leads a process group of its own, made above; the
                // signal goes to that group and to nothing else.
                unsafe { libc::killpg(child.id() as libc::pid_t, libc::SIGKILL) };
                let _ = child.wait();
                return None;
            }
        }
    }
    let mut text = String::new();
    child.stdout.take()?.read_to_string(&mut text).ok()?;
    parse_agy(&text)
}

fn short(name: &str) -> &str {
    match name {
        "Gemini Models" => "Gemini",
        "Claude and GPT models" => "Claude·GPT",
        other => other,
    }
}

/// Antigravity's groups, from the newer of xu's answer and our own. When neither is new
/// the program is asked in the background and the answer shows the next time.
pub fn antigravity(state: &AppState, now: i64) -> Vec<Tool> {
    let kept = kept(&state.config.account);
    let mut asked = state.usage.0.lock().unwrap();
    let best = match (kept, asked.got.clone()) {
        (Some(theirs), Some(ours)) => Some(if theirs.0 >= ours.0 { theirs } else { ours }),
        (theirs, ours) => theirs.or(ours),
    };
    let at = best.as_ref().map(|(at, _)| *at);
    let old = at.is_none_or(|at| now - at >= AGY_EVERY);
    if let Some(program) = state.config.agy.clone().filter(|_| old && !asked.running && asked.tried.is_none_or(|tried| now - tried >= AGY_EVERY)) {
        asked.running = true;
        asked.tried = Some(now);
        let usage = state.usage.clone();
        tokio::task::spawn_blocking(move || {
            let answer = ask(&program);
            let mut asked = usage.0.lock().unwrap();
            asked.running = false;
            asked.failed = answer.is_none();
            if let Some(groups) = answer {
                asked.got = Some((now, groups));
            }
        });
    }
    let failed = asked.failed && asked.tried.is_some_and(|tried| at.is_none_or(|at| at < tried));
    let (at, groups) = best.unwrap_or_default();
    groups
        .iter()
        .map(|group| {
            let windows = [("5h", group.five), ("7d", group.seven)].into_iter().filter_map(|(tag, one)| one.map(|(used, reset)| window(tag, used, reset, now)));
            Tool { name: short(&group.name).into(), plan: "Antigravity".into(), at, failed, windows: windows.collect() }
        })
        .collect()
}
