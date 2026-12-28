//! Made-up Claude Code files. Tests never read the real ~/.claude.

use std::io::Write;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

pub fn line(kind: &str, uuid: &str, content: Value) -> String {
    json!({
        "type": kind,
        "uuid": uuid,
        "timestamp": "2026-11-25T01:02:03.000Z",
        "isSidechain": false,
        "message": {"role": kind, "content": content},
    })
    .to_string()
}

pub fn user(uuid: &str, text: &str) -> String {
    line("user", uuid, json!(text))
}

pub fn assistant(uuid: &str, text: &str) -> String {
    line("assistant", uuid, json!([{"type": "text", "text": text}]))
}

pub fn thinking(uuid: &str, text: &str) -> String {
    line("assistant", uuid, json!([{"type": "thinking", "thinking": text}]))
}

pub fn tool_use(uuid: &str, id: &str, name: &str, input: Value) -> String {
    line("assistant", uuid, json!([{"type": "tool_use", "id": id, "name": name, "input": input}]))
}

pub fn tool_result(uuid: &str, id: &str, text: &str, error: bool) -> String {
    line("user", uuid, json!([{"type": "tool_result", "tool_use_id": id, "content": text, "is_error": error}]))
}

pub fn question(uuid: &str, id: &str, text: &str) -> String {
    let input = json!({"questions": [{
        "question": text,
        "header": "선택",
        "multiSelect": false,
        "options": [{"label": "예", "description": "그대로 진행"}, {"label": "아니오", "description": "멈춤"}],
    }]});
    tool_use(uuid, id, "AskUserQuestion", input)
}

/// The answer to an AskUserQuestion, with the answers Claude Code keeps beside it.
pub fn answer(uuid: &str, id: &str, answers: Value) -> String {
    let mut record: Value = serde_json::from_str(&tool_result(uuid, id, "Your questions have been answered.", false)).unwrap();
    record["toolUseResult"] = json!({"questions": [], "answers": answers});
    record.to_string()
}

pub fn append(path: &Path, text: &str) {
    let mut file = std::fs::OpenOptions::new().create(true).append(true).open(path).unwrap();
    file.write_all(text.as_bytes()).unwrap();
}

pub fn append_line(path: &Path, line: &str) {
    append(path, &format!("{line}\n"));
}

/// Makes the file look as if nothing was written to it for `seconds`.
pub fn age(path: &Path, seconds: u64) {
    let file = std::fs::OpenOptions::new().append(true).open(path).unwrap();
    file.set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(seconds)).unwrap();
}

/// A `claude` process (in a made-up /proc) that is a child of `parent`, with its session file.
/// Returns the path of its transcript, which is created empty.
pub fn running(claude_dir: &Path, proc_dir: &Path, parent: u32, pid: u32, cwd: &str, session: &str, status: &str) -> PathBuf {
    let start = 700_000 + pid as u64;
    // Writers must see a foreground process on this test pane's actual tty.
    // Tests for sessions outside tmux can have a synthetic parent and no tty.
    let tty = std::fs::read_to_string(format!("/proc/{parent}/stat")).ok()
        .and_then(|s| s.rsplit_once(')')?.1.split_whitespace().nth(4)?.parse::<i32>().ok())
        .unwrap_or(0);
    std::fs::create_dir_all(proc_dir.join(pid.to_string())).unwrap();
    std::fs::write(
        proc_dir.join(pid.to_string()).join("stat"),
        format!("{pid} (claude) S {parent} {pid} {pid} {tty} {pid} 4194304 1 0 0 0 0 0 0 0 20 0 1 0 {start} 1000 100 0\n"),
    )
    .unwrap();
    set_status(claude_dir, pid, cwd, session, status);
    let project = claude_dir.join("projects").join(labdeck::claude::locate::slug(cwd));
    std::fs::create_dir_all(&project).unwrap();
    let transcript = project.join(format!("{session}.jsonl"));
    append(&transcript, "");
    transcript
}

/// The session's file while Claude Code waits for an answer.
pub fn set_waiting(claude_dir: &Path, pid: u32, cwd: &str, session: &str, waiting_for: &str) {
    set_status(claude_dir, pid, cwd, session, "waiting");
    let file = claude_dir.join("sessions").join(format!("{pid}.json"));
    let mut body: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    body["waitingFor"] = json!(waiting_for);
    std::fs::write(file, body.to_string()).unwrap();
}

pub fn set_status(claude_dir: &Path, pid: u32, cwd: &str, session: &str, status: &str) {
    let start = 700_000 + pid as u64;
    std::fs::create_dir_all(claude_dir.join("sessions")).unwrap();
    let body = json!({"pid": pid, "sessionId": session, "cwd": cwd, "procStart": start.to_string(), "status": status});
    std::fs::write(claude_dir.join("sessions").join(format!("{pid}.json")), body.to_string()).unwrap();
}
