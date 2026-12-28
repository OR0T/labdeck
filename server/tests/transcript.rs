mod common;
use std::io::{Seek, SeekFrom, Write};
use std::time::Instant;

use common::claude::*;
use labdeck::claude::transcript::{read_new, read_tail};
use serde_json::{json, Value};

fn file() -> (tempfile::TempDir, std::path::PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("t.jsonl");
    (dir, path)
}

fn texts(items: &[Value]) -> Vec<String> {
    items.iter().map(|i| i["text"].as_str().unwrap_or("").to_string()).collect()
}

#[test]
fn tail_returns_last_n_visible_items_in_order() {
    let (_dir, path) = file();
    for n in 0..10 {
        append_line(&path, &user(&format!("u{n}"), &format!("질문 {n}")));
        append_line(&path, &assistant(&format!("a{n}"), &format!("답 {n}")));
    }
    let page = read_tail(&path, None, 4).unwrap();
    assert_eq!(texts(&page.items), ["질문 8", "답 8", "질문 9", "답 9"]);
    assert_eq!(page.items[0]["kind"], "user");
    assert_eq!(page.items[1]["kind"], "assistant");
    assert_eq!(page.items[1]["ts"], "2026-11-25T01:02:03.000Z");
    assert!(page.before.is_some());
    assert_eq!(page.end, std::fs::metadata(&path).unwrap().len());
}

#[test]
fn paging_with_before_returns_older_items_without_overlap_or_gap() {
    let (_dir, path) = file();
    for n in 0..500 {
        append_line(&path, &assistant(&format!("a{n}"), &format!("m{n}")));
        if n % 7 == 0 {
            append_line(&path, &json!({"type": "system", "uuid": format!("s{n}"), "content": "x".repeat(300)}).to_string());
        }
    }
    let mut collected: Vec<String> = Vec::new();
    let mut before = None;
    let mut pages = 0;
    loop {
        let page = read_tail(&path, before, 50).unwrap();
        assert_eq!(page.items.len(), 50);
        let mut chunk = texts(&page.items);
        chunk.extend(collected);
        collected = chunk;
        pages += 1;
        match page.before {
            Some(cursor) => before = Some(cursor),
            None => break,
        }
    }
    assert_eq!(pages, 10);
    let expected: Vec<String> = (0..500).map(|n| format!("m{n}")).collect();
    assert_eq!(collected, expected);
}

#[test]
fn item_ids_are_unique_and_stable() {
    let (_dir, path) = file();
    append_line(&path, &line("assistant", "a1", json!([{"type": "text", "text": "one"}, {"type": "text", "text": "two"}])));
    let first = read_tail(&path, None, 10).unwrap();
    let again = read_tail(&path, None, 10).unwrap();
    assert_eq!(first.items.len(), 2);
    assert_ne!(first.items[0]["id"], first.items[1]["id"]);
    assert_eq!(first.items[0]["id"], again.items[0]["id"]);
}

#[test]
fn truncated_last_line_is_skipped_and_picked_up_when_completed() {
    let (_dir, path) = file();
    append_line(&path, &user("u1", "처음"));
    let whole = assistant("a1", "쓰는 중이던 답");
    let (head, rest) = whole.split_at(whole.len() / 2);
    append(&path, head);
    let page = read_tail(&path, None, 10).unwrap();
    assert_eq!(texts(&page.items), ["처음"]);
    let (none, offset) = read_new(&path, page.end).unwrap();
    assert!(none.is_empty());
    assert_eq!(offset, page.end);
    append(&path, &format!("{rest}\n"));
    let (items, offset) = read_new(&path, offset).unwrap();
    assert_eq!(texts(&items), ["쓰는 중이던 답"]);
    let (nothing, _) = read_new(&path, offset).unwrap();
    assert!(nothing.is_empty(), "the item is reported once");
}

#[test]
fn garbage_and_unknown_types_are_skipped() {
    let (_dir, path) = file();
    append_line(&path, "not json at all");
    append_line(&path, "{\"type\":\"user\",\"message\":");
    append_line(&path, &json!({"type": "file-history-snapshot", "snapshot": {"type": "user"}}).to_string());
    append_line(&path, &json!({"type": "attachment", "text": "\"type\":\"user\""}).to_string());
    append_line(&path, "");
    append_line(&path, &user("u1", "살아남은 줄"));
    append_line(&path, &json!({"type": "user", "uuid": "u2"}).to_string());
    append_line(&path, &json!([1, 2, 3]).to_string());
    assert_eq!(texts(&read_tail(&path, None, 10).unwrap().items), ["살아남은 줄"]);
}

#[test]
fn sidechain_meta_and_harness_lines_are_hidden() {
    let (_dir, path) = file();
    let mut side: Value = serde_json::from_str(&assistant("a1", "보조 작업")).unwrap();
    side["isSidechain"] = json!(true);
    append_line(&path, &side.to_string());
    let mut meta: Value = serde_json::from_str(&user("u1", "내부 안내")).unwrap();
    meta["isMeta"] = json!(true);
    append_line(&path, &meta.to_string());
    let mut summary: Value = serde_json::from_str(&user("u2", "요약")).unwrap();
    summary["isCompactSummary"] = json!(true);
    append_line(&path, &summary.to_string());
    append_line(&path, &user("u3", "<system-reminder>기억하세요</system-reminder>"));
    append_line(&path, &user("u4", "<local-command-stdout>출력</local-command-stdout>"));
    append_line(&path, &thinking("a2", ""));
    append_line(&path, &user("u5", "보이는 글"));
    assert_eq!(texts(&read_tail(&path, None, 10).unwrap().items), ["보이는 글"]);
}

#[test]
fn slash_command_is_shown_as_typed() {
    let (_dir, path) = file();
    append_line(&path, &user("u1", "<command-message>review</command-message>\n<command-name>/review</command-name>\n<command-args>main 브랜치</command-args>"));
    assert_eq!(texts(&read_tail(&path, None, 10).unwrap().items), ["/review main 브랜치"]);
}

#[test]
fn tool_use_is_joined_with_its_result() {
    let (_dir, path) = file();
    append_line(&path, &tool_use("a1", "toolu_1", "Bash", json!({"command": "ls -la\necho second", "description": "List"})));
    let pending = read_tail(&path, None, 10).unwrap();
    assert_eq!(pending.items.len(), 1);
    assert_eq!(pending.items[0]["kind"], "tool");
    assert_eq!(pending.items[0]["id"], "toolu_1");
    assert_eq!(pending.items[0]["result"], Value::Null);
    append_line(&path, &tool_result("u1", "toolu_1", "file-a\nfile-b", false));
    let done = read_tail(&path, None, 10).unwrap();
    assert_eq!(done.items.len(), 1, "the result is part of the tool item");
    assert_eq!(done.items[0]["result"], json!({"text": "file-a\nfile-b", "truncated": false, "error": false}));
}

#[test]
fn result_given_as_blocks_is_joined_and_errors_are_marked() {
    let (_dir, path) = file();
    append_line(&path, &tool_use("a1", "toolu_1", "Read", json!({"file_path": "/x"})));
    let content = json!([{"type": "text", "text": "첫 줄"}, {"type": "image", "source": {}}, {"type": "text", "text": "둘째 줄"}]);
    append_line(&path, &line("user", "u1", json!([{"type": "tool_result", "tool_use_id": "toolu_1", "content": content, "is_error": true}])));
    let page = read_tail(&path, None, 10).unwrap();
    assert_eq!(page.items[0]["result"]["text"], "첫 줄\n둘째 줄");
    assert_eq!(page.items[0]["result"]["error"], true);
}

#[test]
fn a_page_boundary_does_not_separate_a_tool_from_its_result() {
    let (_dir, path) = file();
    append_line(&path, &assistant("a0", "먼저"));
    // Two tools running side by side; their results come after both calls.
    append_line(&path, &tool_use("a1", "toolu_1", "Bash", json!({"command": "make"})));
    append_line(&path, &tool_use("a2", "toolu_2", "Bash", json!({"command": "test"})));
    append_line(&path, &tool_result("u1", "toolu_2", "second ok", false));
    append_line(&path, &tool_result("u2", "toolu_1", "first ok", false));
    append_line(&path, &assistant("a3", "끝"));
    // Two items would end at toolu_2, leaving toolu_1's result without its tool.
    let page = read_tail(&path, None, 2).unwrap();
    let ids: Vec<&str> = page.items.iter().map(|i| i["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["toolu_1", "toolu_2", "a3:0"]);
    assert_eq!(page.items[0]["result"]["text"], "first ok");
    assert_eq!(page.items[1]["result"]["text"], "second ok");
    let older = read_tail(&path, page.before, 10).unwrap();
    assert_eq!(texts(&older.items), ["먼저"]);
    assert_eq!(older.before, None);
}

#[test]
fn edit_tools_produce_a_diff() {
    let (_dir, path) = file();
    append_line(&path, &tool_use("a1", "t1", "Edit", json!({"file_path": "/p/a.rs", "old_string": "let a = 1;", "new_string": "let a = 2;"})));
    append_line(&path, &tool_use("a2", "t2", "MultiEdit", json!({"file_path": "/p/b.rs", "edits": [{"old_string": "x", "new_string": "y"}, {"old_string": "p", "new_string": "q"}]})));
    append_line(&path, &tool_use("a3", "t3", "Write", json!({"file_path": "/p/c.rs", "content": "fn main() {}"})));
    append_line(&path, &tool_use("a4", "t4", "Bash", json!({"command": "true"})));
    let items = read_tail(&path, None, 10).unwrap().items;
    assert_eq!(items[0]["diff"], json!([{"path": "/p/a.rs", "old": "let a = 1;", "new": "let a = 2;"}]));
    assert_eq!(items[1]["diff"].as_array().unwrap().len(), 2);
    assert_eq!(items[1]["diff"][1], json!({"path": "/p/b.rs", "old": "p", "new": "q"}));
    assert_eq!(items[2]["diff"], json!([{"path": "/p/c.rs", "old": "", "new": "fn main() {}"}]));
    assert_eq!(items[3]["diff"], Value::Null);
}

#[test]
fn tool_summary_is_short() {
    let (_dir, path) = file();
    let long = format!("echo {}\nsecond line", "x".repeat(300));
    append_line(&path, &tool_use("a1", "t1", "Bash", json!({"command": long})));
    append_line(&path, &tool_use("a2", "t2", "Read", json!({"file_path": "/home/u/proj/src/main.rs"})));
    append_line(&path, &tool_use("a3", "t3", "WebSearch", json!({"query": "tmux control mode"})));
    append_line(&path, &tool_use("a4", "t4", "Grep", json!({"pattern": "fn main"})));
    let items = read_tail(&path, None, 10).unwrap().items;
    let bash = items[0]["summary"].as_str().unwrap();
    assert!(bash.starts_with("echo xxx") && bash.chars().count() <= 80 && !bash.contains('\n'));
    assert_eq!(items[1]["summary"], "/home/u/proj/src/main.rs");
    assert_eq!(items[2]["summary"], "WebSearch");
    assert_eq!(items[3]["summary"], "fn main");
}

#[test]
fn ask_user_question_becomes_question_item() {
    let (_dir, path) = file();
    append_line(&path, &question("a1", "toolu_q", "같은 시드로 다시 돌릴까요?"));
    let open = read_tail(&path, None, 10).unwrap();
    assert_eq!(open.items[0]["kind"], "question");
    assert_eq!(open.items[0]["answered"], false);
    assert_eq!(open.items[0]["prompts"][0]["question"], "같은 시드로 다시 돌릴까요?");
    assert_eq!(open.items[0]["prompts"][0]["options"][1], json!({"label": "아니오", "description": "멈춤"}));
    append_line(&path, &tool_result("u1", "toolu_q", "예", false));
    let answered = read_tail(&path, None, 10).unwrap();
    assert_eq!(answered.items[0]["answered"], true);
}

#[test]
fn an_answered_question_carries_the_answers() {
    let (_dir, path) = file();
    append_line(&path, &question("a1", "toolu_q", "같은 시드로 다시 돌릴까요?"));
    let end = read_tail(&path, None, 10).unwrap().end;
    append_line(&path, &answer("u1", "toolu_q", json!({"같은 시드로 다시 돌릴까요?": "아니오"})));
    let answered = read_tail(&path, None, 10).unwrap();
    assert_eq!(answered.items[0]["answers"], json!({"같은 시드로 다시 돌릴까요?": "아니오"}));
    let (patches, _) = read_new(&path, end).unwrap();
    assert_eq!(patches[0]["result"]["answers"], json!({"같은 시드로 다시 돌릴까요?": "아니오"}));
}

#[test]
fn long_tool_results_and_inputs_are_truncated() {
    let (_dir, path) = file();
    append_line(&path, &tool_use("a1", "t1", "Write", json!({"file_path": "/big", "content": "가".repeat(50_000)})));
    append_line(&path, &tool_result("u1", "t1", &"나".repeat(30_000), false));
    let item = &read_tail(&path, None, 10).unwrap().items[0];
    assert_eq!(item["result"]["text"].as_str().unwrap().chars().count(), 20_000);
    assert_eq!(item["result"]["truncated"], true);
    assert!(item["input"]["content"].as_str().unwrap().chars().count() <= 2_001);
    assert!(item["diff"][0]["new"].as_str().unwrap().chars().count() <= 20_001);
}

#[test]
fn new_lines_report_results_as_patches() {
    let (_dir, path) = file();
    append_line(&path, &tool_use("a1", "toolu_1", "Bash", json!({"command": "sleep 5"})));
    append_line(&path, &question("a2", "toolu_q", "계속할까요?"));
    let end = read_tail(&path, None, 10).unwrap().end;
    append_line(&path, &tool_result("u1", "toolu_1", "done", false));
    append_line(&path, &tool_result("u2", "toolu_q", "예", false));
    append_line(&path, &assistant("a3", "다음"));
    let (items, _) = read_new(&path, end).unwrap();
    assert_eq!(items.len(), 3);
    assert_eq!(items[0], json!({"id": "toolu_1", "patch": true, "result": {"text": "done", "truncated": false, "error": false}, "answered": true}));
    assert_eq!(items[1]["id"], "toolu_q");
    assert_eq!(items[2]["text"], "다음");
}

#[test]
fn reading_new_lines_from_a_replaced_shorter_file_starts_at_its_end() {
    let (_dir, path) = file();
    for n in 0..5 {
        append_line(&path, &user(&format!("u{n}"), "긴 파일"));
    }
    let end = read_tail(&path, None, 10).unwrap().end;
    std::fs::write(&path, format!("{}\n", user("n1", "새 파일"))).unwrap();
    let (items, offset) = read_new(&path, end).unwrap();
    assert!(items.is_empty());
    assert_eq!(offset, std::fs::metadata(&path).unwrap().len());
}

#[test]
fn missing_file_is_an_empty_page() {
    let (_dir, path) = file();
    let page = read_tail(&path, None, 10).unwrap();
    assert!(page.items.is_empty());
    assert_eq!(page.before, None);
}

#[test]
fn a_line_larger_than_the_scan_limit_does_not_hang_or_blow_up() {
    let (_dir, path) = file();
    append_line(&path, &user("u0", "아주 오래된 글"));
    append_line(&path, &json!({"type": "api-request-blob", "blob": "z".repeat(12_000_000)}).to_string());
    append_line(&path, &user("u1", "최근 글"));
    let page = read_tail(&path, None, 5).unwrap();
    assert_eq!(texts(&page.items), ["최근 글"], "it stops instead of scanning without bound");
    let older = read_tail(&path, page.before, 5).unwrap();
    assert_eq!(texts(&older.items), ["아주 오래된 글"], "the next page gets past the long line");
}

#[test]
fn reading_tail_of_a_400mb_file_touches_only_the_end() {
    let (_dir, path) = file();
    let mut f = std::fs::File::create(&path).unwrap();
    f.seek(SeekFrom::Start(400 * 1024 * 1024)).unwrap(); // a hole; nothing is written before this point
    f.write_all(b"\n").unwrap();
    drop(f);
    for n in 0..100 {
        append_line(&path, &assistant(&format!("a{n}"), &format!("m{n}")));
    }
    let started = Instant::now();
    let page = read_tail(&path, None, 50).unwrap();
    let took = started.elapsed();
    assert_eq!(page.items.len(), 50);
    assert_eq!(page.items[49]["text"], "m99");
    assert!(took.as_millis() < 100, "took {took:?}");
}

#[test]
fn lines_written_with_spaces_after_colons_are_read_too() {
    let (_dir, path) = file();
    append_line(&path, r#"{"type": "user", "uuid": "u1", "timestamp": "t", "message": {"role": "user", "content": "띄어 쓴 JSON"}}"#);
    append_line(&path, r#"{ "uuid": "a1", "message": {"content": [{"type": "text", "text": "답"}]}, "type" : "assistant" }"#);
    assert_eq!(texts(&read_tail(&path, None, 10).unwrap().items), ["띄어 쓴 JSON", "답"]);
}

#[test]
fn new_lines_after_an_oversized_line_still_arrive() {
    let (_dir, path) = file();
    append_line(&path, &assistant("a1", "앞"));
    let end = read_tail(&path, None, 10).unwrap().end;
    append_line(&path, &assistant("a2", &"x".repeat(5 * 1024 * 1024)));
    append_line(&path, &assistant("a3", "뒤"));
    let mut offset = end;
    let mut seen = Vec::new();
    for _ in 0..3 {
        let (items, next) = read_new(&path, offset).unwrap();
        seen.extend(texts(&items));
        offset = next;
    }
    assert_eq!(seen, ["뒤"]);
    assert_eq!(offset, std::fs::metadata(&path).unwrap().len());
}

/// A message sent while Claude was working, as Claude Code records it.
fn queued(uuid: &str, prompt: &str, origin: Value, meta: bool) -> String {
    json!({
        "type": "attachment", "uuid": uuid, "timestamp": "2026-11-25T01:02:03.000Z",
        "attachment": {"type": "queued_command", "commandMode": "prompt", "prompt": prompt, "origin": origin, "isMeta": meta},
    })
    .to_string()
}

#[test]
fn a_message_sent_while_claude_worked_is_a_user_item() {
    let (_dir, path) = file();
    append_line(&path, &user("u0", "처음 질문"));
    append_line(&path, &assistant("a0", "답하는 중"));
    append_line(&path, &queued("q1", "중간에 보낸 말", json!({"kind": "human"}), false));
    // What the program queued for itself is not something the person said.
    append_line(&path, &queued("q2", "<task-notification>끝</task-notification>", json!({"kind": "task-notification"}), false));
    append_line(&path, &queued("q3", "다른 세션이 보낸 말", json!({"kind": "peer"}), true));
    append_line(&path, &json!({"type": "attachment", "uuid": "x", "attachment": {"type": "file", "prompt": "파일"}}).to_string());

    let page = read_tail(&path, None, 10).unwrap();
    assert_eq!(texts(&page.items), ["처음 질문", "답하는 중", "중간에 보낸 말"]);
    assert_eq!(page.items[2]["kind"], "user");
    assert_eq!(page.items[2]["id"], "q1:0");

    let start = std::fs::metadata(&path).unwrap().len();
    append_line(&path, &queued("q4", "또 보낸 말", json!({"kind": "human"}), false));
    let (items, _) = read_new(&path, start).unwrap();
    assert_eq!(texts(&items), ["또 보낸 말"]);
}

/// A tool result with a picture in it, the way a screenshot or a read image comes back.
fn picture_result(uuid: &str, tool: &str) -> String {
    json!({
        "type": "user", "uuid": uuid, "timestamp": "2026-11-25T01:02:03.000Z",
        "message": {"role": "user", "content": [{"type": "tool_result", "tool_use_id": tool, "content": [
            {"type": "text", "text": "그림입니다"},
            {"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": "aGVsbG8="}},
        ]}]},
    })
    .to_string()
}

#[test]
fn pictures_in_a_result_and_in_a_message_say_where_they_are() {
    let (_dir, path) = file();
    append_line(&path, &tool_use("a1", "toolu_1", "Read", json!({"file_path": "/made/up.png"})));
    let at = std::fs::metadata(&path).unwrap().len();
    append_line(&path, &picture_result("u1", "toolu_1"));
    let sent = std::fs::metadata(&path).unwrap().len();
    append_line(
        &path,
        &json!({"type": "user", "uuid": "u2", "message": {"role": "user", "content": [
            {"type": "image", "source": {"type": "base64", "media_type": "image/jpeg", "data": "aGVsbG8="}},
            {"type": "text", "text": "이 그림 봐줘"},
        ]}})
        .to_string(),
    );

    let page = read_tail(&path, None, 10).unwrap();
    assert_eq!(page.items[0]["result"]["text"], "그림입니다");
    assert_eq!(page.items[0]["result"]["images"], json!([{"at": at, "block": 0, "part": 1}]));
    assert_eq!(page.items[1]["kind"], "image");
    assert_eq!(page.items[1]["image"], json!({"at": sent, "block": 0}));
    assert_eq!(page.items[2]["text"], "이 그림 봐줘");
    // The picture itself never travels with the items.
    assert!(!serde_json::to_string(&page.items).unwrap().contains("aGVsbG8"));

    let (items, _) = read_new(&path, at).unwrap();
    assert_eq!(items[0]["result"]["images"], json!([{"at": at, "block": 0, "part": 1}]));
    assert_eq!(items[1]["image"], json!({"at": sent, "block": 0}));

    let (kind, bytes) = labdeck::claude::transcript::image(&path, at, 0, Some(1)).unwrap();
    assert_eq!((kind.as_str(), bytes.as_slice()), ("image/png", b"hello".as_slice()));
    let (kind, _) = labdeck::claude::transcript::image(&path, sent, 0, None).unwrap();
    assert_eq!(kind, "image/jpeg");
    // Anything that is not a picture at that place is nothing.
    assert!(labdeck::claude::transcript::image(&path, at, 0, Some(0)).is_none());
    assert!(labdeck::claude::transcript::image(&path, 0, 0, None).is_none());
    assert!(labdeck::claude::transcript::image(&path, at + 3, 0, Some(1)).is_none());
}

/// With a picture in it, Claude Code keeps what was sent meanwhile in blocks, as it does in a user line.
#[test]
fn a_message_with_a_picture_sent_while_claude_worked_is_a_user_item() {
    let (_dir, path) = file();
    let mut line: Value = serde_json::from_str(&queued("q1", "", json!({"kind": "human"}), false)).unwrap();
    line["attachment"]["prompt"] = json!([{"type": "text", "text": "[Image #1] 이것도 봐줘"}, {"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": "aGVsbG8="}}]);
    append_line(&path, &line.to_string());
    assert_eq!(texts(&read_tail(&path, None, 10).unwrap().items), ["[Image #1] 이것도 봐줘"]);
}

#[test]
fn a_shell_command_typed_to_claude_code_is_shown_as_typed_and_its_output_is_not_the_persons() {
    let (_dir, path) = file();
    append_line(&path, &user("u0", "<bash-input>git status</bash-input>"));
    append_line(&path, &user("u1", "<bash-stdout>clean</bash-stdout><bash-stderr></bash-stderr>"));
    assert_eq!(texts(&read_tail(&path, None, 10).unwrap().items), ["!git status"]);
}
