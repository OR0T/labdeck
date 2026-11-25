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
    /// What Claude Code last reported about itself, such as `busy`.
    pub status: Option<String>,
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

fn safe_id(id: &str) -> bool {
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
    session_id: String,
    cwd: String,
    status: Option<String>,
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
        found.push(Running {
            pid,
            session_id: session_id.to_string(),
            cwd: value["cwd"].as_str().unwrap_or("").to_string(),
            status: value["status"].as_str().map(str::to_string),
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
    Some(Located { transcript: newest, session_id, pid: None, status: None })
}

/// The Claude Code session of each pane that has one, keyed by the pane's process id.
pub fn agents(claude_dir: &Path, proc_dir: &Path, panes: &[PaneProcess<'_>]) -> HashMap<u32, Located> {
    let mut best: HashMap<u32, (usize, Located)> = HashMap::new();
    for session in running_sessions(claude_dir, proc_dir) {
        let mut pid = session.pid;
        for depth in 0..16 {
            if panes.iter().any(|p| p.pid == pid) {
                // Claude can start another Claude; the pane shows the outer one.
                if best.get(&pid).is_none_or(|(known, _)| depth < *known) {
                    let located = Located {
                        transcript: transcript_path(claude_dir, &session.cwd, &session.session_id),
                        session_id: session.session_id.clone(),
                        pid: Some(session.pid),
                        status: session.status.clone(),
                    };
                    best.insert(pid, (depth, located));
                }
                break;
            }
            match stat(proc_dir, pid) {
                Some((parent, _)) if parent > 1 => pid = parent,
                _ => break,
            }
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
    found
}
