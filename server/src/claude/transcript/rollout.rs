//! Codex writes the same conversation twice. Only UI events identify actual user messages:
//! the raw model messages also contain developer instructions and injected environment context.
//! For tools, only the response items give call IDs and the paired outputs in both history modes.
use super::*;
use crate::claude::status::{self, Last, LastKind};

/// Legacy event_msg and paginated item_completed share a small view. Nothing else is
/// forwarded wholesale, in particular no reasoning, session metadata, or model messages.
pub(in crate::claude) fn record(line: &[u8]) -> Option<(String, Value)> {
    // In particular skip raw model messages (often a second copy of a large image)
    // before allocating a JSON tree. Only raw tool records have call_id.
    let has = |key: &[u8]| memchr::memmem::find(line, key).is_some();
    if line.len() > MAX_LINE
        || !(has(b"\"event_msg\"") || (has(b"\"response_item\"") && (has(b"\"call_id\"") || has(b"\"web_search_call\""))))
    {
        return None;
    }
    let mut row: Value = serde_json::from_slice(line).ok()?;
    let mut p = row.get_mut("payload")?.take();
    match (row["type"].as_str()?, p["type"].as_str()?) {
        ("event_msg", "item_completed") => p = p.get_mut("item")?.take(),
        ("event_msg", _) => {}
        (
            "response_item",
            "function_call" | "custom_tool_call" | "function_call_output" | "custom_tool_call_output" | "web_search_call",
        ) => {}
        _ => return None,
    }
    Some((row["timestamp"].as_str().unwrap_or_default().to_string(), p))
}

pub(in crate::claude) fn message(p: &Value) -> Option<String> {
    let text = if let Some(text) = p["message"].as_str() {
        text.to_string()
    } else {
        p["content"]
            .as_array()?
            .iter()
            .filter(|x| matches!(x["type"].as_str(), Some("Text" | "text")))
            .filter_map(|x| x["text"].as_str())
            .collect::<Vec<_>>()
            .join("\n")
    };
    (!text.trim().is_empty()).then_some(text)
}

pub(in crate::claude) fn arguments(p: &Value) -> Value {
    p["arguments"].as_str().filter(|s| s.len() <= 128 * 1024).and_then(|s| serde_json::from_str(s).ok()).unwrap_or_default()
}

fn label(p: &Value, args: &Value) -> String {
    let name = p["name"].as_str().unwrap_or_default();
    let summary = ["cmd", "command", "path", "step", "explanation", "task_name"].iter().find_map(|key| args[*key].as_str()).unwrap_or(name);
    clip(summary.lines().next().unwrap_or_default(), SUMMARY_CHARS).0
}

/// A single tool input is a preview. Leave out credentials, environment maps and binary data.
fn preview(p: &Value, args: &Value) -> Value {
    let mut input = Map::new();
    for key in ["cmd", "command", "workdir", "path", "query", "explanation", "task_name", "justification"] {
        if let Some(value) = args[key].as_str() {
            input.insert(key.into(), shorten(&Value::String(value.into())));
        }
    }
    if p["name"] == "apply_patch" {
        if let Some(patch) = p["input"].as_str().or_else(|| args["patch"].as_str()) {
            input.insert("patch".into(), Value::String(diff_side(patch)));
        }
    }
    Value::Object(input)
}

fn picture_url(p: &Value, block: usize, part: Option<usize>) -> Option<&str> {
    let url = match (p["type"].as_str()?, part) {
        ("user_message", None) => p["images"][block].as_str()?,
        ("UserMessage", None) if p["content"][block]["type"] == "image" => {
            let image = &p["content"][block];
            image["image_url"].as_str().or_else(|| image["url"].as_str())?
        }
        ("function_call_output" | "custom_tool_call_output", Some(i)) if block == 0 && p["output"][i]["type"] == "input_image" => {
            p["output"][i]["image_url"].as_str()?
        }
        _ => return None,
    };
    url.starts_with("data:image/").then_some(url)
}

/// Images are read on request and only from the transcript itself. Never open a local
/// image path or fetch a URL named by a transcript.
pub(super) fn image(line: &[u8], block: usize, part: Option<usize>) -> Option<(String, Vec<u8>)> {
    use base64::Engine;
    let (_, p) = record(line)?;
    let (mime, data) = picture_url(&p, block, part)?.strip_prefix("data:")?.split_once(";base64,")?;
    if !matches!(mime, "image/png" | "image/jpeg" | "image/gif" | "image/webp") {
        return None;
    }
    Some((mime.into(), base64::engine::general_purpose::STANDARD.decode(data).ok()?))
}

fn result(p: &Value, at: u64) -> Value {
    let output = &p["output"];
    let mut pictures = Vec::new();
    let text = match output.as_array() {
        Some(parts) => {
            let mut lines = Vec::new();
            for (i, part) in parts.iter().enumerate() {
                if part["type"] == "input_text" {
                    lines.extend(part["text"].as_str());
                } else if pictures.len() < 16 && picture_url(p, 0, Some(i)).is_some() {
                    pictures.push(json!({"at":at, "block":0, "part":i}));
                }
            }
            lines.join("\n")
        }
        None => output.as_str().unwrap_or_default().to_string(),
    };
    let (text, truncated) = clip(&text, RESULT_CHARS);
    let failed = text
        .lines()
        .take(6)
        .any(|line| line.strip_prefix("Process exited with code ").and_then(|s| s.parse::<i32>().ok()).is_some_and(|code| code != 0));
    let mut result = json!({"text": text, "truncated": truncated, "error": failed});
    if !pictures.is_empty() {
        result["images"] = Value::Array(pictures);
    }
    if text.contains("\"answers\"") {
        if let Ok(reply) = serde_json::from_str::<Value>(&text) {
            if let Some(replies) = reply["answers"].as_object() {
                let mut answers = Map::new();
                for (id, reply) in replies {
                    if let Some(values) = reply["answers"].as_array() {
                        answers.insert(id.clone(), json!(values.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", ")));
                    }
                }
                result["answers"] = Value::Object(answers);
            }
        }
    }
    result
}

/// Adapt the hunks Codex actually recorded, never a file read from disk. Leave an
/// unsupported, deleted or overlong patch as plain input rather than inventing a diff.
fn patch_diff(patch: &str) -> Option<Value> {
    if patch.len() > RESULT_CHARS {
        return None;
    }
    let mut lines = patch.lines().peekable();
    if lines.next()? != "*** Begin Patch" {
        return None;
    }
    let mut files = Vec::new();
    while let Some(header) = lines.next() {
        if header == "*** End Patch" {
            return (!files.is_empty()).then_some(Value::Array(files));
        }
        if files.len() >= 32 {
            return None;
        }
        let path = header.strip_prefix("*** Update File: ").or_else(|| header.strip_prefix("*** Add File: "))?;
        let (mut old, mut new) = (Vec::new(), Vec::new());
        while let Some(line) = lines.next_if(|line| !line.starts_with("*** ")) {
            if let Some(removed) = line.strip_prefix('-') {
                old.push(removed);
            } else if let Some(added) = line.strip_prefix('+') {
                new.push(added);
            } else if let Some(same) = line.strip_prefix(' ') {
                old.push(same);
                new.push(same);
            } else if !line.starts_with("@@") {
                return None;
            }
        }
        files.push(json!({"path":path,"old":old.join("\n"),"new":new.join("\n")}));
    }
    None
}

fn parts(ts: &str, p: &Value, at: u64) -> Vec<Part> {
    let kind = p["type"].as_str().unwrap_or_default();
    let id = format!("codex:{at}");
    match kind {
        "user_message" | "UserMessage" | "agent_message" | "AgentMessage" | "Plan" => {
            let user = matches!(kind, "user_message" | "UserMessage");
            let mut parts = Vec::new();
            if let Some(text) = if kind == "Plan" { p["text"].as_str().map(str::to_owned) } else { message(p) } {
                let role = if user { "user" } else { "assistant" };
                parts.push(Part::Item(json!({"id":id, "ts":ts, "kind":role, "text":text})));
            }
            if user {
                let images = if kind == "UserMessage" { &p["content"] } else { &p["images"] };
                for block in 0..images.as_array().map_or(0, Vec::len).min(32) {
                    if picture_url(p, block, None).is_some() {
                        parts.push(Part::Item(
                            json!({"id":format!("{id}:{block}"), "ts":ts, "kind":"image", "image":{"at":at, "block":block}}),
                        ));
                    }
                }
            }
            parts
        }
        "web_search_call" => {
            let query = clip(p["action"]["query"].as_str().unwrap_or("web_search"), SUMMARY_CHARS).0;
            vec![Part::Item(json!({"id":id, "ts":ts, "kind":"tool", "name":"web_search","summary":query,
                "input":{"query":query},"diff":null,"result":{"text":"","error":false,"truncated":false}}))]
        }
        "function_call" | "custom_tool_call" | "function_call_output" | "custom_tool_call_output" => {
            let Some(id) = p["call_id"].as_str().filter(|id| !id.is_empty() && id.len() <= 256) else { return Vec::new() };
            if kind.ends_with("_output") {
                return vec![Part::Result { tool: id.into(), result: result(p, at) }];
            }
            let Some(name) = p["name"].as_str() else { return Vec::new() };
            let args = arguments(p);
            if name == "request_user_input" {
                let mut prompts = questions(&args);
                for (i, prompt) in prompts.as_array_mut().unwrap().iter_mut().enumerate() {
                    prompt["id"] = args["questions"][i]["id"].clone();
                }
                return vec![Part::Item(json!({"id":id, "ts":ts, "kind":"question", "prompts":prompts, "answered":false}))];
            }
            let mut input = preview(p, &args);
            let diff = input["patch"].as_str().and_then(patch_diff);
            if diff.is_some() {
                input = Value::Null;
            }
            vec![Part::Item(json!({"id":id, "ts":ts, "kind":"tool", "name":name, "summary":label(p,&args),
                "input":input, "result":null, "diff":diff}))]
        }
        _ => Vec::new(),
    }
}

pub(super) fn parse(line: &[u8], at: u64) -> Vec<Part> {
    record(line).map_or_else(Vec::new, |(ts, p)| parts(&ts, &p, at))
}

/// The newest actual event, skipping accounting. A commentary message is not a finished turn.
pub fn codex_last(path: &Path) -> io::Result<Last> {
    let mut file = open(path)?;
    let len = file.metadata()?.len();
    let end = complete_end(&mut file, len)?;
    let mut lines = Backwards::new(file, end);
    while let Some((offset, line)) = lines.next()? {
        let Some((ts, p)) = record(line) else { continue };
        let last = |kind, text: &str| Last { kind, summary: clip(text, 200).0 };
        match p["type"].as_str() {
            Some("task_complete" | "turn_complete" | "turn_aborted") => {
                return Ok(last(LastKind::Assistant, p["last_agent_message"].as_str().unwrap_or_default()))
            }
            Some("turn_started" | "task_started") => return Ok(last(LastKind::Thinking, "")),
            Some("agent_message" | "AgentMessage") if p["phase"] == "commentary" => return Ok(last(LastKind::Thinking, "")),
            Some("function_call_output" | "custom_tool_call_output") => return Ok(last(LastKind::ToolDone, "")),
            _ => {}
        }
        if let Some(Part::Item(item)) = parts(&ts, &p, offset).pop() {
            return Ok(status::last_of(&[item]));
        }
    }
    Ok(status::last_of(&[]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn line(kind: &str, payload: Value) -> String {
        format!("{}\n", json!({"type":kind,"timestamp":"2026-12-20T10:01:02Z","payload":payload}))
    }

    #[test]
    fn codex_history_and_stream_agree_without_model_context_or_duplicates() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("rollout-2026-12-20-test.jsonl");
        let mut file = File::create(&path).unwrap();
        for item in [
            line("session_meta", json!({"instructions":"secret"})),
            line("response_item", json!({"type":"message","role":"user","content":[{"type":"input_text","text":"secret"}]})),
            line("event_msg", json!({"type":"user_message","message":"확인","images":["data:image/png;base64,YQ=="]})),
            line("response_item", json!({"type":"reasoning","summary":[{"text":"secret"}]})),
            line("event_msg", json!({"type":"agent_reasoning","text":"secret"})),
            line("response_item", json!({"type":"message","role":"assistant","content":[{"type":"output_text","text":"확인 중"}]})),
            line("event_msg", json!({"type":"agent_message","phase":"commentary","message":"확인 중"})),
        ] {
            file.write_all(item.as_bytes()).unwrap();
        }
        let first = read_tail(&path, None, 10).unwrap();
        assert_eq!(first.items.len(), 3);
        assert_eq!(first.items, read_new(&path, 0).unwrap().0);
        assert_eq!(first.items[0]["text"], "확인");
        assert_eq!(first.items[2]["text"], "확인 중");
        assert!(!json!(first.items).to_string().contains("secret"));
        assert_eq!(codex_last(&path).unwrap().kind, LastKind::Thinking);
        let at = first.items[1]["image"]["at"].as_u64().unwrap();
        assert_eq!(super::super::image(&path, at, 0, None).unwrap().1, b"a");
        assert!(super::super::image(&path, at + 1, 0, None).is_none());
        let call = line(
            "response_item",
            json!({"type":"function_call","name":"exec_command","call_id":"a","arguments":r#"{"cmd":"pwd","env":{"TOKEN":"secret"}}"#}),
        );
        file.write_all(call.as_bytes()).unwrap();
        assert_eq!(codex_last(&path).unwrap().kind, LastKind::ToolPending);
        let (newer, offset) = read_new(&path, first.end).unwrap();
        assert_eq!(newer[0]["summary"], "pwd");
        assert!(!newer[0].to_string().contains("secret"));
        let result = line("response_item", json!({"type":"function_call_output","call_id":"a","output":"done"}));
        file.write_all(result.trim_end().as_bytes()).unwrap();
        assert_eq!(read_new(&path, offset).unwrap(), (Vec::new(), offset));
        writeln!(file).unwrap();
        let patch = read_new(&path, offset).unwrap().0;
        assert_eq!(patch[0]["patch"], true);
        assert_eq!(patch[0]["id"], newer[0]["id"]);
        let last = read_tail(&path, None, 1).unwrap();
        assert_eq!(last.items[0]["result"]["text"], "done");
        assert_eq!(read_tail(&path, last.before, 3).unwrap().items, first.items);
        assert_eq!(codex_last(&path).unwrap().kind, LastKind::ToolDone);
    }

    #[test]
    fn codex_paginates_the_end_of_a_large_rollout() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("rollout-2026-12-20-test.jsonl");
        let mut file = File::create(&path).unwrap();
        let prefix = 32 * 1024 * 1024;
        file.set_len(prefix).unwrap();
        file.seek(SeekFrom::End(0)).unwrap();
        writeln!(file).unwrap();
        let row =
            line("event_msg", json!({"type":"item_completed","item":{"type":"AgentMessage","content":[{"type":"Text","text":"ok"}]}}));
        for _ in 0..100 {
            file.write_all(row.as_bytes()).unwrap();
        }
        let start = std::time::Instant::now();
        let newer = read_tail(&path, None, 50).unwrap();
        let elapsed = start.elapsed();
        let older = read_tail(&path, newer.before, 50).unwrap();
        assert_eq!((newer.items.len(), older.items.len()), (50, 50));
        assert_eq!(newer.before, Some(prefix + 1 + 50 * row.len() as u64));
        assert_eq!(older.before, Some(prefix + 1));
        assert_ne!(newer.items[0]["id"], older.items[0]["id"]);
        assert!(read_new(&path, newer.end).unwrap().0.is_empty());
        eprintln!("Codex, 32 MiB prefix, newest 50 messages: {elapsed:?}");
    }

    #[test]
    fn codex_shows_hunks_and_only_inline_images() {
        let patch = "*** Begin Patch\n*** Update File: src/a\n@@\n-old\n+new\n*** Add File: b\n+added\n*** End Patch";
        let record = line("response_item", json!({"type":"custom_tool_call","name":"apply_patch","call_id":"p","input":patch}));
        let Part::Item(item) = parse(record.as_bytes(), 0).pop().unwrap() else { panic!() };
        assert_eq!(item["diff"][0], json!({"path":"src/a","old":"old","new":"new"}));
        assert_eq!(item["diff"][1], json!({"path":"b","old":"","new":"added"}));
        assert!(patch_diff("*** Begin Patch\n*** Delete File: test\n*** End Patch").is_none());
        let pictures = json!({"type":"UserMessage","content":[{"type":"image","image_url":"data:image/png;base64,YQ=="},{"type":"local_image","path":"file"},{"type":"image","url":"https://example.test"}]});
        let user = line("event_msg", json!({"type":"item_completed","item":pictures}));
        assert_eq!(image(user.as_bytes(), 0, None).unwrap().1, b"a");
        assert!(image(user.as_bytes(), 1, None).is_none());
        assert!(image(user.as_bytes(), 2, None).is_none());
        assert_eq!(parse(user.as_bytes(), 0).len(), 1);
    }

    #[test]
    fn codex_paginated_history_questions_and_completion() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("rollout-2026-12-20-test.jsonl");
        let mut file = File::create(&path).unwrap();
        let complete = |item: Value| line("event_msg", json!({"type":"item_completed","item":item}));
        let ask = json!({"questions":[{"id":"os","question":"Which OS?","options":[{"label":"Linux"}]}]});
        let asked = complete(json!({"type":"UserMessage","content":[{"type":"text","text":"Help"}]}))
            + &line("response_item", json!({"type":"function_call","name":"request_user_input","arguments":ask.to_string(),"call_id":"q"}));
        file.write_all(asked.as_bytes()).unwrap();
        assert_eq!(codex_last(&path).unwrap().kind, LastKind::QuestionOpen);
        let answer = line(
            "response_item",
            json!({"type":"function_call_output","call_id":"q","output":r#"{"answers":{"os":{"answers":["Linux"]}}}"#}),
        ) + &complete(json!({"type":"AgentMessage","content":[{"type":"Text","text":"Ready"}]}))
            + &line("event_msg", json!({"type":"task_complete","last_agent_message":"Ready"}));
        file.write_all(answer.as_bytes()).unwrap();
        let page = read_tail(&path, None, 10).unwrap();
        assert_eq!(page.items.len(), 3);
        assert_eq!(page.items[0]["text"], "Help");
        assert_eq!(page.items[1]["answered"], true);
        assert_eq!(page.items[1]["answers"]["os"], "Linux");
        assert_eq!(page.items[2]["text"], "Ready");
        assert_eq!(codex_last(&path).unwrap().kind, LastKind::Assistant);
    }
}
