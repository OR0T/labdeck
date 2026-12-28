//! Claude Code and Codex transcripts: one JSON object per line, appended as the session goes.
//!
//! The files grow to hundreds of megabytes, so nothing here reads one from the
//! start. A page is found by walking backwards from the end, line by line.

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

use serde_json::{json, Map, Value};

pub(super) mod rollout;
pub use rollout::codex_last;

fn parser(path: &Path) -> fn(&[u8], u64) -> Vec<Part> {
    if super::is_codex(path) { rollout::parse } else { parse_line }
}

fn open(path: &Path) -> io::Result<File> {
    if super::is_codex(path) { super::reading::open(path) } else { File::open(path) }
}

/// How far back one page may look before giving up on finding more items.
const SCAN_LIMIT: u64 = 8 * 1024 * 1024;
/// A single line longer than this is skipped. Real conversation lines are far shorter;
/// the long ones are request dumps and attachments.
const MAX_LINE: usize = 4 * 1024 * 1024;
const RESULT_CHARS: usize = 20_000;
const INPUT_STRING_CHARS: usize = 2_000;
const SUMMARY_CHARS: usize = 80;
/// How much appended data one `read_new` call takes.
const NEW_LIMIT: u64 = 4 * 1024 * 1024;

pub struct Page {
    /// Oldest first.
    pub items: Vec<Value>,
    /// Pass this as `before` to get the page of older items; `None` at the start of the file.
    pub before: Option<u64>,
    /// The position just after the last complete line, where `read_new` continues.
    pub end: u64,
}

enum Part {
    Item(Value),
    Result { tool: String, result: Value },
}

fn clip(text: &str, max: usize) -> (String, bool) {
    match text.char_indices().nth(max) {
        Some((index, _)) => (text[..index].to_string(), true),
        None => (text.to_string(), false),
    }
}

/// Shortens long strings inside a tool's input so a whole file is not sent as "input".
fn shorten(value: &Value) -> Value {
    match value {
        Value::String(text) => {
            let (short, cut) = clip(text, INPUT_STRING_CHARS);
            Value::String(if cut { short + "…" } else { short })
        }
        Value::Array(list) => Value::Array(list.iter().map(shorten).collect()),
        Value::Object(map) => Value::Object(map.iter().map(|(k, v)| (k.clone(), shorten(v))).collect()),
        other => other.clone(),
    }
}

fn text_of(input: &Value, key: &str) -> String {
    input.get(key).and_then(Value::as_str).unwrap_or("").to_string()
}

fn diff_side(text: &str) -> String {
    let (short, cut) = clip(text, RESULT_CHARS);
    if cut { short + "…" } else { short }
}

fn diff(name: &str, input: &Value) -> Value {
    let path = text_of(input, "file_path");
    match name {
        "Edit" => json!([{"path": path, "old": diff_side(&text_of(input, "old_string")), "new": diff_side(&text_of(input, "new_string"))}]),
        "Write" => json!([{"path": path, "old": "", "new": diff_side(&text_of(input, "content"))}]),
        "MultiEdit" => {
            let edits = input.get("edits").and_then(Value::as_array).cloned().unwrap_or_default();
            Value::Array(
                edits
                    .iter()
                    .map(|e| json!({"path": path, "old": diff_side(&text_of(e, "old_string")), "new": diff_side(&text_of(e, "new_string"))}))
                    .collect(),
            )
        }
        _ => Value::Null,
    }
}

fn summary(name: &str, input: &Value) -> String {
    let field = match name {
        "Bash" => "command",
        "Read" | "Edit" | "Write" | "MultiEdit" | "NotebookEdit" => "file_path",
        "Grep" | "Glob" => "pattern",
        _ => "",
    };
    let text = text_of(input, field);
    let first = text.lines().next().unwrap_or("").trim();
    if first.is_empty() {
        return name.to_string();
    }
    clip(first, SUMMARY_CHARS).0
}

fn result_value(block: &Map<String, Value>, at: u64, index: usize) -> Value {
    // A picture stays in the file; the item says where it is and it is fetched by itself.
    let images: Vec<Value> = match block.get("content") {
        Some(Value::Array(parts)) => parts
            .iter()
            .enumerate()
            .filter(|(_, part)| part.get("type").and_then(Value::as_str) == Some("image"))
            .map(|(part, _)| json!({"at": at, "block": index, "part": part}))
            .collect(),
        _ => Vec::new(),
    };
    let text = match block.get("content") {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Array(parts)) => parts
            .iter()
            .filter_map(|part| match part.get("type").and_then(Value::as_str) {
                Some("text") => part.get("text").and_then(Value::as_str).map(str::to_string),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    };
    let (text, truncated) = clip(&text, RESULT_CHARS);
    let mut result = json!({"text": text, "truncated": truncated, "error": block.get("is_error").and_then(Value::as_bool).unwrap_or(false)});
    if !images.is_empty() {
        result["images"] = Value::Array(images);
    }
    result
}

/// What the person typed, or `None` for text the program wrote into a user turn.
fn user_text(text: &str) -> Option<String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(name) = between(trimmed, "<command-name>", "</command-name>") {
        let args = between(trimmed, "<command-args>", "</command-args>").unwrap_or("").trim();
        return Some(if args.is_empty() { name.trim().to_string() } else { format!("{} {args}", name.trim()) });
    }
    // Typed after `!`, which runs it in a shell.
    if let Some(command) = trimmed.strip_prefix("<bash-input>").and_then(|rest| rest.strip_suffix("</bash-input>")) {
        return Some(format!("!{command}"));
    }
    const HARNESS: [&str; 8] = [
        "<system-reminder>", "<local-command-stdout>", "<local-command-stderr>", "<local-command-caveat>",
        "<task-notification>", "<command-message>", "<bash-stdout>", "<bash-stderr>",
    ];
    if HARNESS.iter().any(|tag| trimmed.starts_with(tag)) {
        return None;
    }
    Some(unwrapped(text))
}

/// The text without the tags Claude Code puts round a long paste:
/// `\n\n<pasted_content id="x">\n…\n</pasted_content id="x">\n`. Only a pair with one id counts.
pub(super) fn unwrapped(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find("<pasted_content id=\"") {
        let Some(open) = rest[start..].find(">\n").map(|at| start + at + 2) else { break };
        let close = format!("\n</pasted_content{}", &rest[start + "<pasted_content".len()..open - 1]);
        let Some(end) = rest[open..].find(&close).map(|at| open + at) else { break };
        let before = &rest[..start];
        let before = before.strip_suffix("\n\n").unwrap_or(before);
        out.push_str(before);
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(&rest[open..end]);
        rest = &rest[end + close.len()..];
        rest = rest.strip_prefix('\n').unwrap_or(rest);
        if !rest.is_empty() {
            out.push('\n');
        }
    }
    out.push_str(rest);
    out
}

pub(super) fn between<'a>(text: &'a str, open: &str, close: &str) -> Option<&'a str> {
    let start = text.find(open)? + open.len();
    let end = text[start..].find(close)? + start;
    Some(&text[start..end])
}

fn questions(input: &Value) -> Value {
    let list = input.get("questions").and_then(Value::as_array).cloned().unwrap_or_default();
    Value::Array(
        list.iter()
            .map(|q| {
                let options = q.get("options").and_then(Value::as_array).cloned().unwrap_or_default();
                json!({
                    "question": text_of(q, "question"),
                    "options": options.iter().map(|o| json!({"label": text_of(o, "label"), "description": text_of(o, "description")})).collect::<Vec<_>>(),
                })
            })
            .collect(),
    )
}

/// A quick look for `"type":"user"`, `"type":"assistant"` or `"type":"queued_command"` anywhere
/// in the line, with or without spaces around the colon. Lines without it cannot be
/// conversation lines.
pub(super) fn mentions_conversation_type(line: &[u8]) -> bool {
    memchr::memmem::find_iter(line, b"\"type\"").any(|at| {
        let rest = &line[at + 6..];
        let skip = |bytes: &[u8]| bytes.iter().position(|b| !b.is_ascii_whitespace()).unwrap_or(bytes.len());
        let rest = &rest[skip(rest)..];
        let Some(rest) = rest.strip_prefix(b":") else { return false };
        let rest = &rest[skip(rest)..];
        rest.starts_with(b"\"user\"") || rest.starts_with(b"\"assistant\"") || rest.starts_with(b"\"queued_command\"")
    })
}

/// The visible parts of one transcript line. Lines that are not conversation give nothing.
/// What the person sent while Claude was working. Claude Code keeps it as an attachment
/// of the turn it joined, not as a user line.
fn queued(record: &Map<String, Value>) -> Vec<Part> {
    let Some(sent) = record.get("attachment").and_then(Value::as_object) else { return Vec::new() };
    let field = |name: &str| sent.get(name).and_then(Value::as_str).unwrap_or("");
    let human = sent.get("origin").and_then(|origin| origin.get("kind")).and_then(Value::as_str) == Some("human");
    let meta = sent.get("isMeta").and_then(Value::as_bool).unwrap_or(false);
    if field("type") != "queued_command" || field("commandMode") != "prompt" || !human || meta {
        return Vec::new();
    }
    // With a picture in it the prompt is in blocks.
    let prompt = match sent.get("prompt") {
        Some(Value::Array(blocks)) => blocks.iter().filter_map(|block| block["text"].as_str()).collect::<Vec<_>>().join("\n"),
        _ => field("prompt").to_string(),
    };
    let Some(text) = user_text(&prompt) else { return Vec::new() };
    let uuid = record.get("uuid").and_then(Value::as_str).unwrap_or("");
    let ts = record.get("timestamp").cloned().unwrap_or(Value::Null);
    vec![Part::Item(json!({"id": format!("{uuid}:0"), "ts": ts, "kind": "user", "text": text}))]
}

/// `at` is where the line begins in the file.
fn parse_line(line: &[u8], at: u64) -> Vec<Part> {
    // Most lines are bookkeeping, some of them megabytes long. Skip those without parsing.
    if !mentions_conversation_type(line) {
        return Vec::new();
    }
    let Ok(Value::Object(record)) = serde_json::from_slice::<Value>(line) else { return Vec::new() };
    let kind = match record.get("type").and_then(Value::as_str) {
        Some("user") => "user",
        Some("assistant") => "assistant",
        Some("attachment") => return queued(&record),
        _ => return Vec::new(),
    };
    let flag = |name: &str| record.get(name).and_then(Value::as_bool).unwrap_or(false);
    if flag("isSidechain") || flag("isMeta") || flag("isCompactSummary") {
        return Vec::new();
    }
    let uuid = record.get("uuid").and_then(Value::as_str).unwrap_or("");
    let ts = record.get("timestamp").cloned().unwrap_or(Value::Null);
    let Some(content) = record.get("message").and_then(|m| m.get("content")) else { return Vec::new() };

    let mut parts = Vec::new();
    let text_item = |index: usize, kind: &str, text: String| {
        Part::Item(json!({"id": format!("{uuid}:{index}"), "ts": ts, "kind": kind, "text": text}))
    };
    match content {
        Value::String(text) if kind == "user" => {
            if let Some(text) = user_text(text) {
                parts.push(text_item(0, "user", text));
            }
        }
        Value::Array(blocks) => {
            for (index, block) in blocks.iter().enumerate() {
                let Some(block) = block.as_object() else { continue };
                let field = |name: &str| block.get(name).and_then(Value::as_str).unwrap_or("");
                match (kind, field("type")) {
                    ("user", "text") => {
                        if let Some(text) = user_text(field("text")) {
                            parts.push(text_item(index, "user", text));
                        }
                    }
                    ("user", "image") => {
                        parts.push(Part::Item(json!({"id": format!("{uuid}:{index}"), "ts": ts, "kind": "image", "image": {"at": at, "block": index}})));
                    }
                    ("user", "tool_result") => {
                        let mut result = result_value(block, at, index);
                        // What was picked on a question, by question: Claude Code keeps it beside the result.
                        if let Some(answers) = record.get("toolUseResult").and_then(|r| r.get("answers")).filter(|a| a.is_object()) {
                            result["answers"] = answers.clone();
                        }
                        parts.push(Part::Result { tool: field("tool_use_id").to_string(), result });
                    }
                    ("assistant", "text") if !field("text").trim().is_empty() => {
                        parts.push(text_item(index, "assistant", field("text").to_string()));
                    }
                    ("assistant", "thinking") if !field("thinking").trim().is_empty() => {
                        parts.push(text_item(index, "thinking", field("thinking").to_string()));
                    }
                    ("assistant", "tool_use") => {
                        let name = field("name");
                        let input = block.get("input").cloned().unwrap_or(Value::Null);
                        let id = field("id");
                        parts.push(Part::Item(if name == "AskUserQuestion" {
                            json!({"id": id, "ts": ts, "kind": "question", "prompts": questions(&input), "answered": false})
                        } else {
                            json!({
                                "id": id, "ts": ts, "kind": "tool", "name": name, "summary": summary(name, &input),
                                "input": shorten(&input), "result": Value::Null, "diff": diff(name, &input),
                            })
                        }));
                    }
                    _ => {}
                }
            }
        }
        _ => {}
    }
    parts
}

fn attach(item: &mut Value, result: Value) {
    if item["kind"] == "question" {
        item["answered"] = json!(true);
        if let Some(answers) = result.get("answers") {
            item["answers"] = answers.clone();
        }
    } else {
        item["result"] = result;
    }
}

/// Walks a file backwards one line at a time, yielding zero-copy slices into a reusable buffer.
struct Backwards {
    file: File,
    /// Start of the part of the file currently held in `buffer[..valid]`.
    pos: u64,
    /// Reusable backing storage; bytes from `pos` up to `pos + valid` are active.
    buffer: Vec<u8>,
    valid: usize,
    chunk: usize,
    scanned: u64,
}

impl Backwards {
    /// `end` must sit just after a newline, or be zero.
    fn new(file: File, end: u64) -> Backwards {
        Backwards { file, pos: end, buffer: Vec::new(), valid: 0, chunk: 64 * 1024, scanned: 0 }
    }

    /// The next line going backwards, with its position, or `None` at the start of the
    /// file or once the scan limit is spent. A line longer than `MAX_LINE` is passed over.
    fn next(&mut self) -> io::Result<Option<(u64, &[u8])>> {
        loop {
            // Every page starts with a fresh budget larger than MAX_LINE, so a page always
            // gets past at least one line before this stops it.
            if self.scanned >= SCAN_LIMIT {
                return Ok(None);
            }
            // The newline that ends the line before the one we want.
            let body_end = if self.valid > 0 && self.buffer[self.valid - 1] == b'\n' {
                self.valid - 1
            } else {
                self.valid
            };
            if let Some(newline) = memchr::memrchr(b'\n', &self.buffer[..body_end]) {
                let offset = self.pos + newline as u64 + 1;
                self.valid = newline + 1;
                return Ok(Some((offset, &self.buffer[newline + 1..body_end])));
            }
            if self.pos == 0 {
                if self.valid == 0 {
                    return Ok(None);
                }
                self.valid = 0;
                return Ok(Some((0, &self.buffer[..body_end])));
            }
            if body_end > MAX_LINE {
                self.skip_line()?;
                continue;
            }
            let take = (self.chunk as u64).min(self.pos);
            self.pos -= take;
            self.scanned += take;
            let take_usize = take as usize;
            let kept = self.valid;
            // Shift the unread prefix right in place so we reuse the same allocation.
            self.buffer.resize(kept + take_usize, 0);
            self.buffer.copy_within(0..kept, take_usize);
            self.file.seek(SeekFrom::Start(self.pos))?;
            self.file.read_exact(&mut self.buffer[..take_usize])?;
            self.valid = kept + take_usize;
            // A long line would otherwise be re-copied once per small chunk.
            self.chunk = (self.chunk * 2).min(1024 * 1024);
        }
    }

    /// Moves to the start of the line the buffer is in the middle of, keeping none of it.
    fn skip_line(&mut self) -> io::Result<()> {
        let mut block = vec![0u8; 1024 * 1024];
        self.buffer.clear();
        self.valid = 0;
        while self.pos > 0 {
            let take = (block.len() as u64).min(self.pos);
            self.pos -= take;
            self.scanned += take;
            self.file.seek(SeekFrom::Start(self.pos))?;
            self.file.read_exact(&mut block[..take as usize])?;
            if let Some(newline) = memchr::memrchr(b'\n', &block[..take as usize]) {
                self.buffer.extend_from_slice(&block[..=newline]);
                self.valid = newline + 1;
                break;
            }
        }
        Ok(())
    }

    /// Where the unreturned part of the file ends: the cursor for the next page.
    fn cursor(&self) -> u64 {
        self.pos + self.valid as u64
    }
}

/// The position just after the last newline of the file.
fn complete_end(file: &mut File, len: u64) -> io::Result<u64> {
    let mut end = len;
    let mut block = [0u8; 64 * 1024];
    while end > 0 {
        let take = (block.len() as u64).min(end);
        file.seek(SeekFrom::Start(end - take))?;
        file.read_exact(&mut block[..take as usize])?;
        if let Some(index) = memchr::memrchr(b'\n', &block[..take as usize]) {
            return Ok(end - take + index as u64 + 1);
        }
        end -= take;
        if len - end > SCAN_LIMIT {
            break;
        }
    }
    Ok(0)
}

/// The last `limit` visible items that end before `before` (or before the end of the file).
pub fn read_tail(path: &Path, before: Option<u64>, limit: usize) -> io::Result<Page> {
    let parse = parser(path);
    let mut file = match open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok(Page { items: Vec::new(), before: None, end: 0 })
        }
        Err(error) => return Err(error),
    };
    let len = file.metadata()?.len();
    // A last line without its newline is still being written; leave it for later.
    let end = complete_end(&mut file, len)?;
    let start_at = before.map_or(end, |cursor| cursor.min(end));
    let mut lines = Backwards::new(file, start_at);

    let mut newest_first: Vec<Vec<Part>> = Vec::new();
    let mut visible = 0;
    let mut waiting: HashSet<String> = HashSet::new();
    let mut extra = 0;
    let mut reached_start = false;
    loop {
        if visible >= limit && (waiting.is_empty() || extra >= 200) {
            break;
        }
        let Some((offset, line)) = lines.next()? else {
            reached_start = lines.cursor() == 0;
            break;
        };
        if visible >= limit {
            extra += 1; // only still reading to find the tool a result belongs to
        }
        let parts = parse(line, offset);
        for part in &parts {
            match part {
                Part::Item(item) => {
                    visible += 1;
                    if let Some(id) = item["id"].as_str() {
                        waiting.remove(id);
                    }
                }
                Part::Result { tool, .. } => {
                    waiting.insert(tool.clone());
                }
            }
        }
        if !parts.is_empty() {
            newest_first.push(parts);
        }
        if offset == 0 {
            reached_start = true;
            break;
        }
    }

    let mut items: Vec<Value> = Vec::with_capacity(visible);
    let mut by_tool: HashMap<String, usize> = HashMap::new();
    for part in newest_first.into_iter().rev().flatten() {
        match part {
            Part::Item(item) => {
                if matches!(item["kind"].as_str(), Some("tool") | Some("question")) {
                    by_tool.insert(item["id"].as_str().unwrap_or("").to_string(), items.len());
                }
                items.push(item);
            }
            Part::Result { tool, result } => {
                if let Some(index) = by_tool.get(&tool) {
                    attach(&mut items[*index], result);
                }
            }
        }
    }
    Ok(Page { items, before: if reached_start { None } else { Some(lines.cursor()) }, end })
}

/// Whether the file still has a line end where reading stopped: one that was cut short or written
/// anew does not go on from there. One that cannot be read says nothing.
pub fn goes_on(path: &Path, offset: u64) -> bool {
    let Ok(mut file) = open(path) else { return true };
    let mut last = [0u8; 1];
    offset == 0 || (file.seek(SeekFrom::Start(offset - 1)).and_then(|_| file.read_exact(&mut last)).is_ok() && last[0] == b'\n')
}

/// Items in complete lines appended after `offset`, and the offset to continue from.
///
/// A tool's result arrives on a later line than the tool call. It is reported as
/// `{"id": <tool id>, "patch": true, "result": …, "answered": true}` for the
/// receiver to merge into the item it already has.
pub fn read_new(path: &Path, offset: u64) -> io::Result<(Vec<Value>, u64)> {
    let parse = parser(path);
    let mut file = open(path)?;
    let len = file.metadata()?.len();
    if len < offset {
        // Replaced by a shorter file. What it holds was never promised to this reader.
        return Ok((Vec::new(), complete_end(&mut file, len)?));
    }
    let take = (len - offset).min(NEW_LIMIT);
    let mut data = vec![0u8; take as usize];
    file.seek(SeekFrom::Start(offset))?;
    file.read_exact(&mut data)?;
    let Some(last_newline) = memchr::memrchr(b'\n', &data) else {
        if take < NEW_LIMIT {
            return Ok((Vec::new(), offset));
        }
        // One line fills the whole window. It is too long to show, so pass over it once
        // it has ended; waiting here would hold back everything written after it.
        let mut at = offset + take;
        let mut chunk = vec![0u8; 64 * 1024];
        loop {
            let got = file.read(&mut chunk)?;
            if got == 0 {
                return Ok((Vec::new(), offset));
            }
            if let Some(found) = memchr::memchr(b'\n', &chunk[..got]) {
                return Ok((Vec::new(), at + found as u64 + 1));
            }
            at += got as u64;
        }
    };
    let mut items = Vec::new();
    let mut at = offset;
    for line in data[..last_newline].split(|b| *b == b'\n') {
        let begins = at;
        at += line.len() as u64 + 1;
        for part in parse(line, begins) {
            items.push(match part {
                Part::Item(item) => item,
                Part::Result { tool, result } => json!({"id": tool, "patch": true, "result": result, "answered": true}),
            });
        }
    }
    Ok((items, offset + last_newline as u64 + 1))
}

/// A picture may be much longer than a line of conversation.
const MAX_IMAGE_LINE: u64 = 24 * 1024 * 1024;

/// The picture an item pointed at: its kind and its bytes. `at` is the start of the line,
/// `block` the place in the message, and `part` the place inside a tool's result.
pub fn image(path: &Path, at: u64, block: usize, part: Option<usize>) -> Option<(String, Vec<u8>)> {
    use base64::Engine;
    let mut file = open(path).ok()?;
    if at > 0 {
        let mut before = [0u8; 1];
        file.seek(SeekFrom::Start(at - 1)).ok()?;
        file.read_exact(&mut before).ok()?;
        if before[0] != b'\n' {
            return None;
        }
    }
    file.seek(SeekFrom::Start(at)).ok()?;
    let mut line = Vec::new();
    let limit = if super::is_codex(path) { MAX_LINE as u64 + 1 } else { MAX_IMAGE_LINE };
    io::BufRead::read_until(&mut io::BufReader::new(file.take(limit)), b'\n', &mut line).ok()?;
    if super::is_codex(path) {
        return rollout::image(&line, block, part);
    }
    let record: Value = serde_json::from_slice(&line).ok()?;
    if record["type"] != "user" {
        return None;
    }
    let mut found = &record["message"]["content"][block];
    if let Some(part) = part {
        if found["type"] != "tool_result" {
            return None;
        }
        found = &found["content"][part];
    }
    let source = &found["source"];
    if found["type"] != "image" || source["type"] != "base64" {
        return None;
    }
    let kind = source["media_type"].as_str().filter(|kind| ["image/png", "image/jpeg", "image/gif", "image/webp"].contains(kind))?;
    let bytes = base64::engine::general_purpose::STANDARD.decode(source["data"].as_str()?).ok()?;
    Some((kind.to_string(), bytes))
}

#[cfg(test)]
mod tests {
    use super::user_text;

    #[test]
    fn the_wrapper_claude_code_puts_round_a_long_paste_is_not_part_of_the_text() {
        let whole = "\n\n<pasted_content id=\"e718\">\nline one\nline two\n</pasted_content id=\"e718\">\n";
        assert_eq!(user_text(whole).as_deref(), Some("line one\nline two"));
        let between = "look\n\n<pasted_content id=\"1a\">\nlog\n</pasted_content id=\"1a\">\nwhy?";
        assert_eq!(user_text(between).as_deref(), Some("look\nlog\nwhy?"));
        // Text that only talks about the tag is left alone.
        let talk = "what is <pasted_content id=\"1a\"> for?";
        assert_eq!(user_text(talk).as_deref(), Some(talk));
    }
}
