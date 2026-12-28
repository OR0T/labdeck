//! What a transcript says about the work itself: what the owner asked for, what is being done now,
//! what runs in the background.
//!
//! A transcript is read once from some way before its end, and from then on only what was added.

use std::collections::HashMap;
use std::fs::File;
use std::io::{self, BufRead, BufReader, Seek, SeekFrom};
use std::path::Path;

use serde::Serialize;
use serde_json::Value;

use super::transcript::{between, mentions_conversation_type, unwrapped};
use crate::usage::iso;

/// How far before the end the first look at a session begins, and how far it goes back when the
/// owner's last request is not found there.
const FIRST: u64 = 16 * 1024 * 1024;
const FURTHEST: u64 = 64 * 1024 * 1024;
/// The same for a subagent, of which only the latest work is wanted.
const FIRST_OF_AGENT: u64 = 1024 * 1024;
const REQUEST_CHARS: usize = 300;
const NOW_CHARS: usize = 160;

/// What a session or a subagent does now.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Now {
    /// In the words it gave its tool call.
    Said { text: String },
    /// The tool, and the name of the file or whatever else it works on.
    Tool { name: String, target: String },
    /// No tool runs: it thinks or writes.
    Thinking,
    /// Its turn is over and it goes on when something in the background ends; what that is, in the
    /// words it was begun with, when they are known.
    Waiting { text: String },
}

/// What the owner said, and when.
#[derive(Debug, Clone, PartialEq)]
pub struct Said {
    pub text: String,
    pub at: i64,
}

/// Something begun in the background and not heard to have ended.
#[derive(Debug, Clone, PartialEq)]
struct Background {
    call: String,
    task: String,
    text: String,
    at: i64,
}

#[derive(Debug, Default)]
pub struct Reading {
    pub(super) codex: Option<Box<super::overview::Rollout>>,
    /// Whose transcript it is: every line of a subagent's is marked as not of the main talk.
    of_agent: bool,
    /// Just after the last complete line read.
    at: u64,
    pub request: Option<Said>,
    /// The request under which a task was last added to the list.
    pub planned: Option<Said>,
    /// What `/goal` was last given.
    pub goal: Option<String>,
    /// When the turn began that goes on, or was the last.
    pub turn: i64,
    /// Its turn is over.
    pub ended: bool,
    /// The owner stopped it.
    pub interrupted: bool,
    /// When the talk last went on.
    pub last: i64,
    /// The last tool call of this turn.
    pub(super) tool: Option<Now>,
    /// The calls without a result: the tool, and what it said it does.
    calls: HashMap<String, (String, String)>,
    background: Vec<Background>,
    /// What was last heard of each background task: whether it waits on work of its own, and when.
    heard: HashMap<String, (bool, i64)>,
}

fn clip(text: &str, max: usize) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match line.char_indices().nth(max) {
        Some((index, _)) => format!("{}…", &line[..index]),
        None => line,
    }
}

/// `text` without every piece from `open` to the end of the tag that closes it.
fn without(text: &str, open: &str, close: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find(open) {
        out.push_str(&rest[..start]);
        rest = match rest[start..].find(close).map(|at| start + at) {
            Some(end) => rest[end..].find('>').map_or("", |at| &rest[end + at + 1..]),
            None => "",
        };
    }
    out + rest
}

/// `text` without the marks Claude Code puts in it for pictures and long pastes, `[Image #1]`.
fn without_marks(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = ["[Image #", "[Pasted text #"].iter().filter_map(|mark| rest.find(mark)).min() {
        let Some(end) = rest[start..].find(']') else { break };
        out.push_str(&rest[..start]);
        rest = &rest[start + end + 1..];
    }
    out + rest
}

/// A tag at the start such as `[cc-restart]`: the text was typed into the terminal by a tool.
fn tagged(text: &str) -> bool {
    let tag = text.strip_prefix('[').and_then(|rest| rest.split_once(']')).map_or("", |(tag, _)| tag);
    tag.starts_with(|c: char| c.is_ascii_lowercase()) && tag.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// What the owner asks for in a text of theirs, on one line. Not a command that only sets
/// something, and nothing that a program wrote. `known` is that the record says a person sent it.
fn asked(text: &str, known: bool) -> Option<String> {
    let text = without(text, "<system-reminder", "</system-reminder");
    let trimmed = text.trim();
    if trimmed.starts_with("<command-name>") {
        return None;
    }
    if trimmed.starts_with("<command-message>") {
        let name = between(trimmed, "<command-name>", "</command-name>")?.trim();
        let words = between(trimmed, "<command-args>", "</command-args>").unwrap_or("").trim();
        // A command with nothing but options says nothing of the work.
        return words.split_whitespace().any(|word| !word.starts_with('-')).then(|| clip(&format!("{name} {words}"), REQUEST_CHARS));
    }
    let inner = unwrapped(&text);
    let inner = without_marks(&inner);
    let inner = inner.trim();
    let program = !known && inner.strip_prefix('<').is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_alphabetic()));
    if inner.is_empty() || program || tagged(inner) || inner.starts_with("[Request interrupted by user") {
        return None;
    }
    Some(clip(inner, REQUEST_CHARS))
}

/// What a tool call says of itself: its description, or the tool and what it works on.
fn doing(name: &str, input: &Value) -> Now {
    let field = |key: &str| input[key].as_str().unwrap_or("").trim();
    // The description of a task is the task's, not the call's.
    let said = if name.starts_with("Task") && name != "Task" { "" } else { field("description") };
    if !said.is_empty() {
        return Now::Said { text: clip(said, NOW_CHARS) };
    }
    let path = ["file_path", "notebook_path"].iter().map(|key| field(key)).find(|path| !path.is_empty()).unwrap_or("");
    let target = if name == "Skill" { field("skill") } else { path.rsplit('/').next().unwrap_or("") };
    Now::Tool { name: clip(name, NOW_CHARS), target: clip(target, NOW_CHARS) }
}

fn text_of(content: &Value) -> String {
    match content {
        Value::String(text) => text.clone(),
        Value::Array(blocks) => blocks.iter().filter_map(|block| block["text"].as_str()).collect::<Vec<_>>().join("\n"),
        _ => String::new(),
    }
}

/// Opens a regular file for reading, never through a link at its last step.
pub fn open(path: &Path) -> io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt;
    let file = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    Ok(file)
}

impl Reading {
    pub fn new(of_agent: bool) -> Reading {
        Reading { of_agent, ..Reading::default() }
    }

    /// Reads what was added to the transcript since the last time.
    pub fn follow(&mut self, path: &Path) -> io::Result<()> {
        let mut file = open(path)?;
        let len = file.metadata()?.len();
        if self.at > 0 && len >= self.at && len - self.at <= FURTHEST {
            return if len == self.at { Ok(()) } else { self.read(&mut file, self.at) };
        }
        let mut back = if self.of_agent { FIRST_OF_AGENT } else { FIRST };
        loop {
            *self = Reading::new(self.of_agent);
            if super::is_codex(path) {
                self.codex = Some(Box::default());
            }
            self.read(&mut file, len.saturating_sub(back))?;
            if self.of_agent || self.request.is_some() || back >= len || back >= FURTHEST {
                return Ok(());
            }
            back = FURTHEST;
        }
    }

    /// Takes in the complete lines from `from` on, or from the first that begins after it.
    fn read(&mut self, file: &mut File, from: u64) -> io::Result<()> {
        // The byte before tells whether a line begins there.
        let start = from.saturating_sub(1);
        file.seek(SeekFrom::Start(start))?;
        let mut lines = BufReader::with_capacity(256 * 1024, file);
        let mut line = Vec::new();
        self.at = start;
        if from > 0 {
            self.at += lines.skip_until(b'\n')? as u64;
        }
        loop {
            line.clear();
            // An embedded image or a model request can be much larger than the dashboard.
            // Skip oversized records without keeping an attachment-sized buffer per session.
            const SUMMARY_LINE: u64 = 4 * 1024 * 1024; // Same boundary for image-bearing requests as chat.
            let read = if self.codex.is_some() {
                std::io::Read::take(&mut lines, SUMMARY_LINE).read_until(b'\n', &mut line)?
            } else {
                lines.read_until(b'\n', &mut line)?
            };
            // A last line without its end is still being written.
            if line.last() != Some(&b'\n') {
                if self.codex.is_some() && read as u64 == SUMMARY_LINE {
                    self.at += (read + lines.skip_until(b'\n')?) as u64;
                    continue;
                }
                return Ok(());
            }
            self.at += read as u64;
            if let Some(mut codex) = self.codex.take() {
                codex.take(self, &line);
                self.codex = Some(codex);
            } else {
                self.take(&line);
            }
        }
    }

    fn take(&mut self, line: &[u8]) {
        let marked = |mark: &[u8]| memchr::memmem::find(line, mark).is_some();
        if !mentions_conversation_type(line) && !marked(b"\"turn_duration\"") && !marked(b"\"goal_status\"") {
            return;
        }
        let Ok(record) = serde_json::from_slice::<Value>(line) else { return };
        if !self.of_agent && record["isSidechain"] == true {
            return;
        }
        let at = record["timestamp"].as_str().and_then(iso).unwrap_or(self.last);
        match record["type"].as_str() {
            Some("user") => self.user(&record, at),
            Some("assistant") => self.assistant(&record, at),
            Some("attachment") => self.attachment(&record["attachment"], at),
            Some("system") if record["subtype"] == "turn_duration" => self.ended = true,
            _ => {}
        }
    }

    fn user(&mut self, record: &Value, at: i64) {
        let content = &record["message"]["content"];
        let results = content.as_array().into_iter().flatten().filter(|block| block["type"] == "tool_result");
        let mut any = false;
        for block in results {
            any = true;
            self.result(block["tool_use_id"].as_str().unwrap_or(""), &record["toolUseResult"], at);
        }
        if any {
            self.last = at;
            return;
        }
        if record["isCompactSummary"] == true {
            return;
        }
        let text = text_of(content);
        let trimmed = text.trim_start();
        if trimmed.starts_with("[Request interrupted by user") {
            (self.ended, self.interrupted, self.last) = (true, true, at);
            return;
        }
        let origin = record["origin"]["kind"].as_str();
        if record["isMeta"] == true {
            // A note to the model, unless something such as a timer or another agent woke it.
            if origin.is_none() && record["promptSource"].is_null() {
                return;
            }
        } else if matches!(origin, None | Some("human")) {
            self.goal_command(trimmed);
            if let Some(text) = asked(&text, origin.is_some()) {
                self.request = Some(Said { text, at });
            } else if trimmed.starts_with("<local-command") || trimmed.starts_with("<command-name>") || trimmed.starts_with("<bash-") {
                // It ran in Claude Code itself: no turn begins.
                return;
            }
        }
        if origin == Some("task-notification") {
            self.notices(&text, at);
        }
        (self.turn, self.last, self.ended, self.interrupted, self.tool) = (at, at, false, false, None);
    }

    fn attachment(&mut self, sent: &Value, at: i64) {
        match sent["type"].as_str() {
            Some("queued_command") => {}
            // Seen in the names Claude Code 2.1.358 uses, never yet in a transcript.
            Some("goal_status") => {
                if sent["met"] == true {
                    self.goal = None;
                }
                return;
            }
            _ => return,
        }
        let text = text_of(&sent["prompt"]);
        match sent["origin"]["kind"].as_str() {
            Some("human") if sent["isMeta"] != true => {
                if let Some(text) = asked(&text, true) {
                    self.request = Some(Said { text, at });
                }
            }
            Some("task-notification") => self.notices(&text, at),
            _ => {}
        }
    }

    fn assistant(&mut self, record: &Value, at: i64) {
        self.last = at;
        self.interrupted = false;
        for block in record["message"]["content"].as_array().into_iter().flatten() {
            if block["type"] != "tool_use" {
                continue;
            }
            let (name, input) = (block["name"].as_str().unwrap_or(""), &block["input"]);
            if name == "TaskCreate" {
                self.planned = self.request.clone();
            }
            if let Some(stopped) = (name == "TaskStop").then(|| input["task_id"].as_str()).flatten() {
                self.background.retain(|one| one.task != stopped);
            }
            let now = doing(name, input);
            let said = match &now {
                Now::Said { text } => text.clone(),
                _ => String::new(),
            };
            self.calls.insert(block["id"].as_str().unwrap_or("").to_string(), (name.to_string(), said));
            self.tool = Some(now);
        }
        // What was said so far of a message still being written has no reason to stop yet.
        self.ended = matches!(record["message"]["stop_reason"].as_str(), Some("end_turn" | "stop_sequence" | "max_tokens" | "refusal"));
    }

    fn result(&mut self, call: &str, result: &Value, at: i64) {
        let Some((name, text)) = self.calls.remove(call) else { return };
        let task = result["backgroundTaskId"].as_str().or_else(|| result["taskId"].as_str().filter(|_| name == "Monitor"));
        if let Some(task) = task {
            self.background.push(Background { call: call.to_string(), task: task.to_string(), text, at });
        }
    }

    /// What Claude Code tells of background work: something ended, or an agent stopped that will
    /// go on by itself.
    fn notices(&mut self, text: &str, at: i64) {
        for notice in text.split("<task-notification>").skip(1) {
            let field = |open: &str, close: &str| between(notice, open, close).map(str::trim);
            // An event of a monitor that goes on has no status.
            let (Some(task), Some(_)) = (field("<task-id>", "</task-id>"), field("<status>", "</status>")) else { continue };
            let call = field("<tool-use-id>", "</tool-use-id>").unwrap_or("");
            self.background.retain(|one| one.task != task && one.call != call);
            let waits = field("<summary>", "</summary>").is_some_and(|said| said.ends_with("is waiting on its own background work"));
            self.heard.insert(task.to_string(), (waits, at));
        }
    }

    fn goal_command(&mut self, text: &str) {
        if !text.starts_with("<command-") || between(text, "<command-name>", "</command-name>").map(str::trim) != Some("/goal") {
            return;
        }
        match between(text, "<command-args>", "</command-args>").map_or("", str::trim) {
            "" => {}
            "clear" | "stop" | "off" | "reset" | "none" | "cancel" => self.goal = None,
            goal => self.goal = Some(clip(goal, REQUEST_CHARS)),
        }
    }

    /// Whether the agent, by the last word of it, stopped only until its own background work ends.
    /// Nothing from before `started` counts: the process that ran it is gone.
    pub fn waits(&self, agent: &str, started: i64) -> bool {
        self.heard.get(agent).is_some_and(|(waits, at)| *waits && *at >= started)
    }

    /// The agents of which that holds.
    pub fn waiting(&self, started: i64) -> impl Iterator<Item = &str> {
        self.heard.iter().filter(move |(_, (waits, at))| *waits && *at >= started).map(|(agent, _)| agent.as_str())
    }

    /// What is done now. `resting` is that its turn is known to be over from elsewhere.
    pub fn now(&self, started: i64, resting: bool) -> Now {
        if !self.ended && !resting {
            return self.tool.clone().unwrap_or(Now::Thinking);
        }
        let last = self.background.iter().rev().find(|one| one.at >= started);
        Now::Waiting { text: last.map_or(String::new(), |one| one.text.clone()) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::Write;

    const T0: i64 = 1_700_000_000;

    /// The time of a made-up line, `n` seconds after T0 (2023-11-14T22:13:20Z).
    fn time(n: i64) -> String {
        format!("2023-11-14T22:{:02}:{:02}.000Z", 13 + (20 + n) / 60, (20 + n) % 60)
    }

    fn typed(n: i64, text: &str) -> Value {
        json!({"type": "user", "timestamp": time(n), "origin": {"kind": "human"}, "promptSource": "typed", "message": {"role": "user", "content": text}})
    }

    fn told(n: i64, notice: &str) -> Value {
        json!({"type": "user", "timestamp": time(n), "origin": {"kind": "task-notification"}, "message": {"role": "user", "content": notice}})
    }

    fn call(n: i64, id: &str, name: &str, input: Value) -> Value {
        json!({"type": "assistant", "timestamp": time(n), "message": {"role": "assistant", "stop_reason": "tool_use", "content": [{"type": "tool_use", "id": id, "name": name, "input": input}]}})
    }

    fn result(n: i64, id: &str, extra: Value) -> Value {
        json!({"type": "user", "timestamp": time(n), "toolUseResult": extra, "message": {"role": "user", "content": [{"type": "tool_result", "tool_use_id": id, "content": "ok"}]}})
    }

    fn answer(n: i64, text: &str) -> Value {
        json!({"type": "assistant", "timestamp": time(n), "message": {"role": "assistant", "stop_reason": "end_turn", "content": [{"type": "text", "text": text}]}})
    }

    fn read(lines: &[Value]) -> Reading {
        let mut reading = Reading::new(false);
        lines.iter().for_each(|line| reading.take(line.to_string().as_bytes()));
        reading
    }

    fn request(reading: &Reading) -> Option<&str> {
        reading.request.as_ref().map(|said| said.text.as_str())
    }

    fn said(text: &str) -> Now {
        Now::Said { text: text.into() }
    }

    #[test]
    fn the_last_request_is_what_the_owner_typed_and_nothing_else() {
        let mut lines = vec![typed(0, "먼저 이것부터"), typed(1, "표를\n  다시 만들어줘")];
        let other = |extra: Value, text: &str| {
            let mut line = json!({"type": "user", "timestamp": time(5), "message": {"role": "user", "content": text}});
            line.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            line
        };
        lines.extend([
            told(2, "<task-notification>\n<task-id>b1</task-id>\n<status>completed</status>\n</task-notification>"),
            other(json!({"isMeta": true, "origin": {"kind": "peer"}}), "Another session says: do that"),
            other(json!({"isMeta": true}), "<system-reminder>note</system-reminder>"),
            other(json!({"isMeta": true, "promptSource": "system"}), "a timer went off"),
            other(json!({"isCompactSummary": true}), "This session is being continued"),
            other(json!({"isSidechain": true}), "work of a subagent"),
            other(json!({}), "<local-command-stdout>Set model</local-command-stdout>"),
            other(json!({}), "<command-name>/model</command-name>\n<command-args>opus</command-args>"),
            other(json!({}), "<agent-message from=\"a1\">done</agent-message>"),
            other(json!({"origin": {"kind": "human"}}), "<command-message>restart</command-message>\n<command-name>/restart</command-name>\n<command-args>--revive</command-args>"),
            other(json!({"origin": {"kind": "human"}}), "[tool-restart] The program was started again."),
            other(json!({"origin": {"kind": "human"}}), "[Image #1]"),
            result(6, "t1", json!({})),
            other(json!({}), "[Request interrupted by user]"),
        ]);
        let reading = read(&lines);
        assert_eq!(reading.request, Some(Said { text: "표를 다시 만들어줘".into(), at: T0 + 1 }));
        assert!(reading.interrupted && reading.ended);
    }

    #[test]
    fn a_request_loses_what_was_put_round_it() {
        let ask = |text: &str| asked(text, true);
        assert_eq!(ask("<system-reminder id=\"1\">secret</system-reminder id=\"1\">\n고쳐줘").as_deref(), Some("고쳐줘"));
        assert_eq!(ask("고쳐줘 <system-reminder>never closed").as_deref(), Some("고쳐줘"));
        assert_eq!(ask("[Image #1] 이 그림처럼 [Image #2]").as_deref(), Some("이 그림처럼"));
        assert_eq!(ask("보고\n\n<pasted_content id=\"1a\">\nlog\n</pasted_content id=\"1a\">\n왜?").as_deref(), Some("보고 log 왜?"));
        assert_eq!(ask("<command-message>loop</command-message>\n<command-name>/loop</command-name>\n<command-args>30m 상태 확인</command-args>").as_deref(), Some("/loop 30m 상태 확인"));
        assert_eq!(ask(&"가".repeat(400)).unwrap().chars().count(), REQUEST_CHARS + 1);
        assert_eq!(ask("[1] 번으로 해줘").as_deref(), Some("[1] 번으로 해줘"));
    }

    #[test]
    fn what_was_sent_while_it_worked_is_a_request_too() {
        let sent = |origin: &str, prompt: Value| json!({"type": "attachment", "timestamp": time(3), "attachment": {"type": "queued_command", "commandMode": "prompt", "origin": {"kind": origin}, "prompt": prompt}});
        let reading = read(&[typed(0, "처음"), sent("human", json!([{"type": "text", "text": "하나 더"}])), sent("peer", json!("<cross-session-message>x</cross-session-message>"))]);
        assert_eq!(request(&reading), Some("하나 더"));
        assert_eq!(reading.turn, T0, "it joined the turn that went on");
    }

    #[test]
    fn now_is_the_last_call_in_its_own_words_or_the_tool_and_its_file() {
        let mut lines = vec![typed(0, "해줘")];
        assert_eq!(read(&lines).now(0, false), Now::Thinking);
        lines.push(call(1, "t1", "Bash", json!({"command": "make", "description": "Build it"})));
        assert_eq!(read(&lines).now(0, false), said("Build it"));
        lines.push(call(2, "t2", "Read", json!({"file_path": "/work/a/b.rs"})));
        assert_eq!(read(&lines).now(0, false), Now::Tool { name: "Read".into(), target: "b.rs".into() });
        lines.push(call(3, "t3", "TaskCreate", json!({"subject": "s", "description": "what the task is"})));
        assert_eq!(read(&lines).now(0, false), Now::Tool { name: "TaskCreate".into(), target: String::new() });
        lines.push(typed(4, "다음"));
        assert_eq!(read(&lines).now(0, false), Now::Thinking, "a call of the turn before says nothing");
    }

    #[test]
    fn at_rest_it_waits_for_what_it_began_in_the_background() {
        let mut lines = vec![
            typed(0, "해줘"),
            call(1, "t1", "Bash", json!({"command": "x", "description": "Long run"})),
            result(2, "t1", json!({"backgroundTaskId": "b1"})),
            call(3, "t2", "Monitor", json!({"description": "watch the log"})),
            result(4, "t2", json!({"taskId": "m1"})),
            answer(5, "기다립니다"),
        ];
        let waiting = |text: &str| Now::Waiting { text: text.into() };
        assert_eq!(read(&lines).now(T0, false), waiting("watch the log"));
        assert_eq!(read(&lines).now(T0 + 100, false), waiting(""), "begun by a process that is gone");
        // An event of the monitor does not end it; its status does.
        lines.push(told(6, "<task-notification>\n<task-id>m1</task-id>\n<summary>Monitor event</summary>\n</task-notification>"));
        lines.push(answer(7, "계속"));
        assert_eq!(read(&lines).now(T0, false), waiting("watch the log"));
        lines.push(told(8, "note\n<task-notification>\n<task-id>m1</task-id>\n<tool-use-id>t2</tool-use-id>\n<status>completed</status>\n</task-notification>"));
        lines.push(json!({"type": "system", "subtype": "turn_duration", "timestamp": time(9)}));
        assert_eq!(read(&lines).now(T0, false), waiting("Long run"));
        lines.push(call(10, "t3", "TaskStop", json!({"task_id": "b1"})));
        lines.push(answer(11, "멈췄습니다"));
        assert_eq!(read(&lines).now(T0, false), waiting(""));
    }

    #[test]
    fn the_last_word_of_an_agent_says_whether_it_goes_on() {
        let word = |n: i64, summary: &str| told(n, &format!("<task-notification>\n<task-id>a1</task-id>\n<status>completed</status>\n<summary>{summary}</summary>\n</task-notification>"));
        let mut lines = vec![word(1, "Agent \"Fit\" is waiting on its own background work")];
        assert!(read(&lines).waits("a1", T0));
        assert!(!read(&lines).waits("a1", T0 + 50), "the process that ran it is gone");
        assert!(!read(&lines).waits("a2", T0));
        lines.push(word(2, "Agent \"Fit\" completed"));
        assert!(!read(&lines).waits("a1", T0));
    }

    #[test]
    fn a_goal_is_set_and_cleared_by_its_command() {
        let goal = |n: i64, args: &str| {
            let mut line = typed(n, &format!("<command-name>/goal</command-name>\n<command-message>goal</command-message>\n<command-args>{args}</command-args>"));
            line.as_object_mut().unwrap().remove("origin");
            line
        };
        let mut lines = vec![goal(0, "all tests pass"), typed(1, "계속")];
        assert_eq!(read(&lines).goal.as_deref(), Some("all tests pass"));
        lines.push(goal(2, ""));
        assert_eq!(read(&lines).goal.as_deref(), Some("all tests pass"), "asking for it changes nothing");
        lines.push(goal(3, "clear"));
        assert_eq!(read(&lines).goal, None);
    }

    #[test]
    fn the_request_that_made_the_list_is_kept() {
        let task = |n: i64| call(n, "t1", "TaskCreate", json!({"subject": "a"}));
        let reading = read(&[typed(0, "보고서를 만들어줘"), task(1), typed(2, "고마워")]);
        assert_eq!(reading.planned.unwrap().text, "보고서를 만들어줘");
    }

    #[test]
    fn a_file_is_followed_line_by_line_and_begun_again_when_it_shrinks() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s.jsonl");
        let mut file = std::fs::File::create(&path).unwrap();
        writeln!(file, "{}", typed(0, "하나")).unwrap();
        writeln!(file, "{{\"type\":\"user\", broken").unwrap();
        let next = typed(1, "둘").to_string();
        let (head, rest) = next.split_at(40);
        write!(file, "{head}").unwrap();
        let mut reading = Reading::new(false);
        reading.follow(&path).unwrap();
        assert_eq!(request(&reading), Some("하나"), "a line still being written is left for later");
        writeln!(file, "{rest}").unwrap();
        reading.follow(&path).unwrap();
        assert_eq!(request(&reading), Some("둘"));
        std::fs::write(&path, format!("{}\n", typed(2, "셋"))).unwrap();
        reading.follow(&path).unwrap();
        assert_eq!(request(&reading), Some("셋"));
        std::fs::remove_file(&path).unwrap();
        assert!(reading.follow(&path).is_err());
    }

    #[test]
    fn a_request_further_back_than_the_first_look_is_found() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s.jsonl");
        let mut file = std::io::BufWriter::new(std::fs::File::create(&path).unwrap());
        writeln!(file, "{}", typed(0, "오래 걸리는 일")).unwrap();
        let line = "x".repeat(1024 * 1024);
        for _ in 0..FIRST / (1024 * 1024) + 1 {
            writeln!(file, "{line}").unwrap();
        }
        file.flush().unwrap();
        let mut reading = Reading::new(false);
        reading.follow(&path).unwrap();
        assert_eq!(request(&reading), Some("오래 걸리는 일"));
    }

    #[test]
    fn a_link_is_not_followed() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("real"), format!("{}\n", typed(0, "비밀"))).unwrap();
        std::os::unix::fs::symlink(dir.path().join("real"), dir.path().join("s.jsonl")).unwrap();
        assert!(Reading::new(false).follow(&dir.path().join("s.jsonl")).is_err());
    }
}
