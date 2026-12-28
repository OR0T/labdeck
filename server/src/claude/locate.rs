//! Finds the transcript of the Claude Code session running in a tmux pane.
//!
//! Claude Code keeps one small file per running process in `~/.claude/sessions`,
//! named after the process id and holding the session id. A pane's session is the
//! one whose process is a descendant of the pane's process.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use serde_json::Value;

#[derive(Debug, Clone, PartialEq)]
pub struct Located {
    pub transcript: PathBuf,
    pub session_id: String,
    pub pid: Option<u32>,
    /// Kernel start ticks, stable across /clear and distinct after PID reuse.
    pub proc_start: Option<u64>,
    /// Stable through creation of the first Codex rollout, even if a PID is reused.
    pub process_id: Option<String>,
    /// What Claude Code last reported about itself, such as `busy`.
    pub status: Option<String>,
    /// What it waits for while its status is `waiting`.
    pub waiting_for: Option<String>,
    /// How many commands it left running in the background when its turn ended.
    pub background: usize,
    /// What the session is called; empty when nothing says.
    pub name: String,
    pub cwd: String,
    /// When its process began, and when it last reported another status, in seconds since the epoch.
    pub started: i64,
    pub status_since: i64,
}

/// What is known about a pane from tmux.
pub struct PaneProcess<'a> {
    pub pid: u32,
    pub command: &'a str,
    pub path: &'a str,
}

/// The folder name Claude Code uses for a project: every character that is not an
/// ASCII letter or digit becomes a dash.
pub fn slug(cwd: &str) -> String {
    cwd.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect()
}

/// (parent pid, start time in clock ticks) from `/proc/<pid>/stat`.
fn stat(proc_dir: &Path, pid: u32) -> Option<(u32, String)> {
    let text = std::fs::read_to_string(proc_dir.join(pid.to_string()).join("stat")).ok()?;
    // The command name is in parentheses and may itself contain spaces and parentheses.
    let rest = &text[text.rfind(')')? + 1..];
    let fields: Vec<&str> = rest.split_whitespace().collect();
    Some((fields.get(1)?.parse().ok()?, fields.get(19)?.to_string()))
}

/// How many shells the session has running in the background. Claude Code calls itself `shell` when
/// its turn is over and any does. The monitors of its plugins, whose scripts are in a plugin's
/// `monitors` folder, run for as long as the session does and are no work of its own.
fn background(proc_dir: &Path, pid: u32) -> usize {
    let children = std::fs::read_to_string(proc_dir.join(format!("{pid}/task/{pid}/children"))).unwrap_or_default();
    let own = |child: &&str| {
        let shell = std::fs::read_to_string(proc_dir.join(child).join("comm")).is_ok_and(|name| matches!(name.trim(), "bash" | "zsh" | "sh" | "dash"));
        shell && !std::fs::read(proc_dir.join(child).join("cmdline")).is_ok_and(|line| String::from_utf8_lossy(&line).contains("/monitors/"))
    };
    children.split_whitespace().filter(own).count()
}

pub(super) fn safe_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 128 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn transcript_path(claude_dir: &Path, cwd: &str, session_id: &str) -> PathBuf {
    let file = format!("{session_id}.jsonl");
    let expected = claude_dir.join("projects").join(slug(cwd)).join(&file);
    if expected.exists() {
        return expected;
    }
    // The session may have been started in another folder than the one it reports now.
    if let Ok(projects) = std::fs::read_dir(claude_dir.join("projects")) {
        for project in projects.flatten() {
            let candidate = project.path().join(&file);
            if candidate.exists() {
                return candidate;
            }
        }
    }
    expected
}

struct Running {
    pid: u32,
    proc_start: u64,
    session_id: String,
    cwd: String,
    status: Option<String>,
    waiting_for: Option<String>,
    background: usize,
    name: String,
    started: i64,
    status_since: i64,
}

impl Running {
    fn located(self, claude_dir: &Path) -> Located {
        Located {
            transcript: transcript_path(claude_dir, &self.cwd, &self.session_id),
            session_id: self.session_id,
            pid: Some(self.pid),
            proc_start: Some(self.proc_start),
            process_id: None,
            status: self.status,
            waiting_for: self.waiting_for,
            background: self.background,
            name: self.name,
            cwd: self.cwd,
            started: self.started,
            status_since: self.status_since,
        }
    }
}

fn running_sessions(claude_dir: &Path, proc_dir: &Path) -> Vec<Running> {
    let Ok(entries) = std::fs::read_dir(claude_dir.join("sessions")) else { return Vec::new() };
    let mut found = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(pid) = name.to_str().and_then(|n| n.strip_suffix(".json")).and_then(|n| n.parse::<u32>().ok()) else {
            continue;
        };
        let Ok(text) = std::fs::read_to_string(entry.path()) else { continue };
        let Ok(value) = serde_json::from_str::<Value>(&text) else { continue };
        let Some(session_id) = value["sessionId"].as_str().filter(|id| safe_id(id)) else { continue };
        let started = match &value["procStart"] {
            Value::String(text) => text.clone(),
            Value::Number(number) => number.to_string(),
            _ => continue,
        };
        // Process ids are reused; the start time tells this process from an earlier one.
        if stat(proc_dir, pid).is_none_or(|(_, actual)| actual != started) {
            continue;
        }
        let Ok(proc_start) = started.parse() else { continue };
        let mut status = value["status"].as_str().map(str::to_string);
        let mut left = 0;
        if status.as_deref() == Some("shell") {
            left = background(proc_dir, pid);
            status = Some("idle".into());
        }
        let seconds = |field: &str| value[field].as_i64().unwrap_or(0) / 1000;
        found.push(Running {
            pid,
            proc_start,
            session_id: session_id.to_string(),
            cwd: value["cwd"].as_str().unwrap_or("").to_string(),
            status,
            waiting_for: value["waitingFor"].as_str().map(str::to_string),
            background: left,
            name: value["name"].as_str().unwrap_or("").to_string(),
            started: seconds("startedAt"),
            status_since: seconds("statusUpdatedAt"),
        });
    }
    found
}

fn newest_in_project(claude_dir: &Path, cwd: &str) -> Option<Located> {
    let entries = std::fs::read_dir(claude_dir.join("projects").join(slug(cwd))).ok()?;
    let mut files: Vec<(SystemTime, PathBuf)> = entries
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "jsonl"))
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    files.sort();
    let (newest_time, newest) = files.pop()?;
    let recent = |time: SystemTime| time.elapsed().map_or(true, |age| age < Duration::from_secs(60));
    if recent(newest_time) && files.last().is_some_and(|(time, _)| recent(*time)) {
        return None; // two sessions active in this folder; guessing could show the wrong one
    }
    let session_id = newest.file_stem()?.to_str()?.to_string();
    Some(Located {
        transcript: newest,
        session_id,
        pid: None,
        proc_start: None,
        process_id: None,
        status: None,
        waiting_for: None,
        background: 0,
        name: String::new(),
        cwd: cwd.to_string(),
        started: 0,
        status_since: 0,
    })
}

/// Which of the panes a process runs in, and how far up from it the pane's process is.
pub(super) fn pane_of(proc_dir: &Path, mut pid: u32, panes: &[PaneProcess<'_>]) -> Option<(u32, usize)> {
    for depth in 0..16 {
        if panes.iter().any(|p| p.pid == pid) {
            return Some((pid, depth));
        }
        match stat(proc_dir, pid) {
            Some((parent, _)) if parent > 1 => pid = parent,
            _ => return None,
        }
    }
    None
}

/// The Claude Code session of each pane that has one, keyed by the pane's process id.
pub fn agents(claude_dir: &Path, proc_dir: &Path, panes: &[PaneProcess<'_>]) -> HashMap<u32, Located> {
    all(claude_dir, proc_dir, panes).0
}

/// The same, and the sessions that run in none of the panes.
pub fn all(claude_dir: &Path, proc_dir: &Path, panes: &[PaneProcess<'_>]) -> (HashMap<u32, Located>, Vec<Located>) {
    let mut best: HashMap<u32, (usize, Located)> = HashMap::new();
    let mut outside = Vec::new();
    for session in running_sessions(claude_dir, proc_dir) {
        match pane_of(proc_dir, session.pid, panes) {
            // Claude can start another Claude; the pane shows the outer one.
            Some((pane, depth)) if best.get(&pane).is_none_or(|(known, _)| depth < *known) => {
                best.insert(pane, (depth, session.located(claude_dir)));
            }
            Some(_) => {}
            None => outside.push(session.located(claude_dir)),
        }
    }
    let mut found: HashMap<u32, Located> = best.into_iter().map(|(pid, (_, located))| (pid, located)).collect();
    for pane in panes {
        if pane.command == "claude" && !found.contains_key(&pane.pid) {
            if let Some(located) = newest_in_project(claude_dir, pane.path) {
                found.insert(pane.pid, located);
            }
        }
    }
    (found, outside)
}
