mod common;
use std::path::PathBuf;
use std::time::Duration;

use common::claude::{self as fake, *};
use common::tmux::TestTmux;
use common::{spawn_app_with, TestApp};
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use tokio_tungstenite::tungstenite::Message;

struct World {
    tmux: TestTmux,
    app: TestApp,
    client: reqwest::Client,
}

async fn world() -> World {
    let tmux = TestTmux::start();
    let socket = tmux.socket.clone();
    let app = spawn_app_with(|config| config.tmux_socket = Some(socket)).await;
    let client = app.login().await;
    World { tmux, app, client }
}

impl World {
    /// A new window running `program`; returns (pane id, pane process id).
    fn pane(&self, name: &str, program: &str) -> (String, u32) {
        self.tmux.run(&["new-window", "-d", "-t", "base:", "-n", name, program]);
        let out = self.tmux.run(&["display-message", "-p", "-t", &format!("base:{name}"), "#{pane_id} #{pane_pid}"]);
        let (id, pid) = out.split_once(' ').unwrap();
        // tmux can answer before the child has taken the pane's terminal.
        let has_terminal = || std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()
            .and_then(|s| Some(s.rsplit_once(')')?.1.split_whitespace().nth(4)? != "0"));
        for _ in 0..200 {
            if has_terminal() != Some(false) { break; }
            std::thread::sleep(Duration::from_millis(5));
        }
        (id.to_string(), pid.parse().unwrap())
    }

    /// Pretends Claude Code runs in the pane; returns its transcript path.
    fn claude(&self, pane_pid: u32, pid: u32, status: &str) -> PathBuf {
        fake::running(self.app.claude_dir.path(), self.app.proc_dir.path(), pane_pid, pid, "/work/proj", &format!("sess-{pid}"), status)
    }

    fn pane_url(&self, pane: &str, rest: &str) -> String {
        self.app.url(&format!("/api/panes/{}/{rest}", pane.replace('%', "%25")))
    }

    async fn conversation(&self, pane: &str) -> Value {
        let response = self.client.get(self.pane_url(pane, "conversation")).send().await.unwrap();
        assert_eq!(response.status(), 200);
        response.json().await.unwrap()
    }

    async fn agent(&self, pane: &str) -> Value {
        let snap: Value = self.client.get(self.app.url("/api/tmux")).send().await.unwrap().json().await.unwrap();
        for session in snap["sessions"].as_array().unwrap() {
            for window in session["windows"].as_array().unwrap() {
                for p in window["panes"].as_array().unwrap() {
                    if p["id"] == pane {
                        return p["agent"].clone();
                    }
                }
            }
        }
        panic!("pane {pane} is not in the snapshot");
    }

    async fn send(&self, pane: &str, text: &str) -> reqwest::Response {
        self.client.post(self.pane_url(pane, "message")).json(&json!({"text": text})).send().await.unwrap()
    }
}

#[tokio::test]
async fn locate_follows_process_tree_to_sessions_file() {
    let w = world().await;
    let (pane, pane_pid) = w.pane("c", "cat");
    // pane shell -> wrapper (5000) -> claude (4242)
    let wrapper = w.app.proc_dir.path().join("5000");
    std::fs::create_dir_all(&wrapper).unwrap();
    std::fs::write(wrapper.join("stat"), format!("5000 (my (odd) sh) S {pane_pid} 5000 5000 0 -1 0 0 0 0 0 0 0 0 0 20 0 1 0 123 0 0\n")).unwrap();
    let transcript = w.claude(5000, 4242, "busy");
    append_line(&transcript, &user("u1", "안녕하세요"));
    let conversation = w.conversation(&pane).await;
    assert_eq!(conversation["available"], true);
    assert_eq!(conversation["items"][0]["text"], "안녕하세요");
    assert_eq!(conversation["before"], Value::Null);
}

#[tokio::test]
async fn locate_rejects_reused_pid() {
    let w = world().await;
    let (pane, pane_pid) = w.pane("c", "cat");
    let transcript = w.claude(pane_pid, 4242, "busy");
    append_line(&transcript, &user("u1", "옛 세션"));
    // The session file is left over from an earlier process that had the same number.
    let stale = json!({"pid": 4242, "sessionId": "sess-4242", "cwd": "/work/proj", "procStart": "1", "status": "busy"});
    std::fs::write(w.app.claude_dir.path().join("sessions/4242.json"), stale.to_string()).unwrap();
    assert_eq!(w.conversation(&pane).await["available"], false);
}

#[tokio::test]
async fn nearest_claude_wins_when_one_runs_inside_another() {
    let w = world().await;
    let (pane, pane_pid) = w.pane("c", "cat");
    let outer = w.claude(pane_pid, 4242, "busy");
    let inner = w.claude(4242, 4300, "busy");
    append_line(&outer, &user("u1", "바깥"));
    append_line(&inner, &user("u2", "안쪽"));
    assert_eq!(w.conversation(&pane).await["items"][0]["text"], "바깥");
}

#[tokio::test]
async fn locate_falls_back_to_newest_transcript_in_cwd_slug() {
    let w = world().await;
    let work = tempfile::tempdir().unwrap();
    let program = work.path().join("claude");
    // A multicall cat exits under an unfamiliar name. Start the named process
    // directly and read input as data, without executing it as shell commands.
    std::fs::copy("/bin/sh", &program).unwrap();
    w.tmux.run(&[
        "new-window", "-d", "-t", "base:", "-n", "f", "-c", work.path().to_str().unwrap(),
        program.to_str().unwrap(), "-c", "while IFS= read -r line; do :; done",
    ]);
    let pane = w.tmux.run(&["display-message", "-p", "-t", "base:f", "#{pane_id}"]);
    // Wait for tmux to see the program's name.
    for _ in 0..100 {
        if w.tmux.run(&["display-message", "-p", "-t", "base:f", "#{pane_current_command}"]) == "claude" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let project = w.app.claude_dir.path().join("projects").join(labdeck::claude::locate::slug(work.path().to_str().unwrap()));
    std::fs::create_dir_all(&project).unwrap();
    append_line(&project.join("old.jsonl"), &user("u1", "오래된 세션"));
    fake::age(&project.join("old.jsonl"), 3600);
    append_line(&project.join("new.jsonl"), &user("u2", "지금 세션"));
    assert_eq!(w.conversation(&pane).await["items"][0]["text"], "지금 세션");
    // A guess from the folder is enough to read, not to send to that session.
    let response = w.client.post(w.pane_url(&pane, "message")).json(&json!({
        "text":"bound message", "kind":"claude", "session_id":"new"
    })).send().await.unwrap();
    assert_eq!(response.status(), 409);
    assert_eq!(response.json::<Value>().await.unwrap()["error"], "needs_terminal");
    assert!(!w.tmux.run(&["capture-pane", "-p", "-t", &pane]).contains("bound message"));
    // Two sessions written to in the last minute: no way to tell which one this pane is.
    append_line(&project.join("old.jsonl"), &user("u3", "다시 쓰임"));
    assert_eq!(w.conversation(&pane).await["available"], false);
}

#[test]
fn slug_replaces_every_non_alphanumeric_with_dash() {
    assert_eq!(labdeck::claude::locate::slug("/home/u.x/my_proj 한"), "-home-u-x-my-proj--");
}

#[tokio::test]
async fn conversation_reports_unavailable_for_plain_shell() {
    let w = world().await;
    let (pane, _) = w.pane("s", "/bin/sh");
    let conversation = w.conversation(&pane).await;
    assert_eq!(conversation, json!({"available": false, "state": null, "items": [], "before": null}));
    assert_eq!(w.agent(&pane).await, Value::Null);
}

#[tokio::test]
async fn conversation_pages_backwards_and_caps_the_limit() {
    let w = world().await;
    let (pane, pane_pid) = w.pane("c", "cat");
    let transcript = w.claude(pane_pid, 4242, "busy");
    for n in 0..260 {
        append_line(&transcript, &assistant(&format!("a{n}"), &format!("m{n}")));
    }
    let first: Value = w.client.get(w.pane_url(&pane, "conversation?limit=10")).send().await.unwrap().json().await.unwrap();
    assert_eq!(first["items"].as_array().unwrap().len(), 10);
    assert_eq!(first["items"][9]["text"], "m259");
    let cursor = first["before"].as_u64().unwrap();
    let second: Value = w.client.get(w.pane_url(&pane, &format!("conversation?limit=10&before={cursor}"))).send().await.unwrap().json().await.unwrap();
    assert_eq!(second["items"][9]["text"], "m249");
    let capped: Value = w.client.get(w.pane_url(&pane, "conversation?limit=5000")).send().await.unwrap().json().await.unwrap();
    assert_eq!(capped["items"].as_array().unwrap().len(), 200);
}

#[tokio::test]
async fn conversation_needs_login_and_a_well_formed_pane() {
    let w = world().await;
    let anonymous = w.app.client.get(w.pane_url("%0", "conversation")).send().await.unwrap();
    assert_eq!(anonymous.status(), 401);
    let malformed = w.client.get(w.app.url("/api/panes/0;kill-server/conversation")).send().await.unwrap();
    assert_eq!(malformed.status(), 400);
    let missing = w.client.get(w.pane_url("%999", "conversation")).send().await.unwrap();
    assert_eq!(missing.json::<Value>().await.unwrap()["available"], false);
}

#[tokio::test]
async fn state_question() {
    let w = world().await;
    let (pane, pane_pid) = w.pane("c", "cat");
    let transcript = w.claude(pane_pid, 4242, "busy");
    append_line(&transcript, &question("a1", "toolu_q", "같은 시드로 다시 돌릴까요?"));
    assert_eq!(w.conversation(&pane).await["state"], "question");
    let agent = w.agent(&pane).await;
    assert_eq!(agent["kind"], "claude");
    assert_eq!(agent["state"], "question");
    assert_eq!(agent["summary"], "같은 시드로 다시 돌릴까요?");
    assert!(agent["since"].as_i64().unwrap() > 1_600_000_000);
    append_line(&transcript, &tool_result("u1", "toolu_q", "예", false));
    assert_eq!(w.conversation(&pane).await["state"], "working");
}

#[tokio::test]
async fn state_permission() {
    let w = world().await;
    let (pane, pane_pid) = w.pane("c", "cat");
    let transcript = w.claude(pane_pid, 4242, "busy");
    append_line(&transcript, &tool_use("a1", "toolu_1", "Bash", json!({"command": "rm -rf build"})));
    fake::age(&transcript, 10);
    assert_eq!(w.conversation(&pane).await["state"], "working", "no menu on screen yet");
    w.tmux.run(&["send-keys", "-t", &pane, "-l", "Do you want to proceed?"]);
    w.tmux.run(&["send-keys", "-t", &pane, "Enter"]);
    w.tmux.run(&["send-keys", "-t", &pane, "-l", "❯ 1. Yes"]);
    w.tmux.run(&["send-keys", "-t", &pane, "Enter"]);
    w.tmux.run(&["send-keys", "-t", &pane, "-l", "  2. No, and tell Claude what to do differently"]);
    w.tmux.run(&["send-keys", "-t", &pane, "Enter"]);
    w.tmux.wait_for(&pane, "2. No");
    assert_eq!(w.conversation(&pane).await["state"], "permission");
    assert_eq!(w.agent(&pane).await["summary"], "rm -rf build");
    // The same screen while the tool is still producing output is not a prompt.
    append_line(&transcript, &json!({"type": "system", "uuid": "s1"}).to_string());
    assert_eq!(w.conversation(&pane).await["state"], "working", "the transcript was written to a moment ago");
}

#[tokio::test]
async fn state_done() {
    let w = world().await;
    let (pane, pane_pid) = w.pane("c", "cat");
    let transcript = w.claude(pane_pid, 4242, "idle");
    append_line(&transcript, &user("u1", "정리해 줘"));
    append_line(&transcript, &assistant("a1", "정리를 마쳤습니다.\n세부 내용은 아래와 같습니다."));
    assert_eq!(w.conversation(&pane).await["state"], "working", "it may still be writing");
    fake::age(&transcript, 10);
    assert_eq!(w.conversation(&pane).await["state"], "done");
    assert_eq!(w.agent(&pane).await["summary"], "정리를 마쳤습니다. 세부 내용은 아래와 같습니다.");
    fake::set_status(w.app.claude_dir.path(), 4242, "/work/proj", "sess-4242", "busy");
    assert_eq!(w.conversation(&pane).await["state"], "working", "the session says it is busy");
}

#[tokio::test]
async fn state_working() {
    let w = world().await;
    let (pane, pane_pid) = w.pane("c", "cat");
    let transcript = w.claude(pane_pid, 4242, "busy");
    append_line(&transcript, &user("u1", "시작"));
    fake::age(&transcript, 60);
    assert_eq!(w.conversation(&pane).await["state"], "working");
    append_line(&transcript, &tool_use("a1", "toolu_1", "Bash", json!({"command": "make"})));
    append_line(&transcript, &tool_result("u2", "toolu_1", "ok", false));
    fake::age(&transcript, 60);
    assert_eq!(w.conversation(&pane).await["state"], "working");
}

// Private tmux and a synthetic /proc. Redraw on input and keep the actual
// bytes so a 409 after an unwanted paste or Enter cannot make the test pass.
async fn codex_pane(w: &World, before: &str, after: &str) -> (String, Value, PathBuf) {
    let dir = w.app.state_dir.path();
    let program = dir.join("codex");
    std::fs::copy("/usr/bin/python3", &program).unwrap();
    let script = dir.join("screen.py");
    std::fs::write(&script, r#"
import os, time, tty
os.chdir(os.path.dirname(__file__))
tty.setraw(0)
def draw(name):
    if name == "after" and os.path.exists("delay"):
        time.sleep(0.4)
    with open(name, "rb") as f:
        os.write(1, b"\x1b[2J\x1b[H\x1b[?2004h" + f.read().replace(b"\n", b"\r\n"))
with open("keys", "wb", buffering=0) as log:
    draw("before")
    while True:
        data = os.read(0, 65536)
        if not data: break
        log.write(data)
        if b"\r" in data: os.write(1, b"\r\nsubmitted")
        else: draw("after")
"#).unwrap();
    std::fs::write(dir.join("before"), before).unwrap();
    std::fs::write(dir.join("after"), after).unwrap();
    let (pane, pid) = w.pane("codex", &format!("exec {} -I -S {}", program.display(), script.display()));
    let proc = w.app.proc_dir.path().join(pid.to_string());
    std::fs::create_dir_all(proc.join("fd")).unwrap();
    std::fs::write(proc.join("stat"), format!("{pid} (codex) S 1 {pid} {pid} 12 {pid} 0 0 0 0 0 0 0 0 0 20 0 1 0 123 0\n")).unwrap();
    std::fs::write(proc.join("cmdline"), b"codex\0").unwrap();
    w.tmux.wait_for(&pane, "›");
    let agent = w.agent(&pane).await;
    assert_eq!(agent["kind"], "codex");
    assert!(agent["process_id"].is_string());
    let target = json!({"kind":"codex", "session_id":agent["session_id"], "process_id":agent["process_id"]});
    (pane, target, dir.join("keys"))
}

#[tokio::test]
async fn resuming_the_same_codex_thread_in_a_new_process_invalidates_old_writes() {
    let w = world().await;
    let (pane, mut target, keys) = codex_pane(&w, "› ", "› from the web").await;
    let pid = target["process_id"].as_str().unwrap().split_once('-').unwrap().0;
    let proc = w.app.proc_dir.path().join(pid);
    let sessions = w.app.state_dir.path().join(".codex/sessions");
    std::fs::create_dir_all(&sessions).unwrap();
    let file = sessions.join("rollout-2026-12-28T00-00-00-thread.jsonl");
    std::fs::write(&file, r#"{"type":"session_meta","payload":{"id":"thread","source":"cli"}}
{"type":"event_msg","payload":{"type":"user_message","message":"working"}}
"#).unwrap();
    std::os::unix::fs::symlink(file.canonicalize().unwrap(), proc.join("fd/3")).unwrap();
    let first = w.agent(&pane).await;
    assert_eq!(first["session_id"], "thread");
    // Reuse the PID too. Only the kernel start time distinguishes the two owners.
    let stat = proc.join("stat");
    let changed = std::fs::read_to_string(&stat).unwrap().replace(" 123 ", " 124 ");
    std::fs::write(stat, changed).unwrap();
    let resumed = w.agent(&pane).await;
    assert_eq!(resumed["session_id"], first["session_id"]);
    assert_ne!(resumed["process_id"], first["process_id"]);
    target["session_id"] = first["session_id"].clone();
    target["text"] = json!("from the web");
    target["key"] = json!("escape");
    for endpoint in ["message", "keys"] {
        let response = w.client.post(w.pane_url(&pane, endpoint)).json(&target).send().await.unwrap();
        assert_eq!(response.status(), 409);
        assert_eq!(response.json::<Value>().await.unwrap()["error"], "agent_gone");
    }
    target.as_object_mut().unwrap().remove("process_id");
    assert_eq!(w.client.post(w.pane_url(&pane, "message")).json(&target).send().await.unwrap().status(), 409);
    assert!(std::fs::read(keys).unwrap().is_empty());
}

#[tokio::test]
async fn a_codex_stop_cannot_cancel_a_menu_or_an_idle_prompt() {
    for before in ["› ", "Run this?\n› 1. Yes\n  2. No\nPress enter to confirm or esc to cancel"] {
        let w = world().await;
        let (pane, mut target, keys) = codex_pane(&w, before, "unexpected input").await;
        target["key"] = json!("escape");
        let response = w.client.post(w.pane_url(&pane, "keys")).json(&target).send().await.unwrap();
        assert_eq!(response.status(), 409);
        assert!(std::fs::read(keys).unwrap().is_empty());
    }
}

#[tokio::test]
async fn codex_home_before_a_draft_does_not_receive_a_paste() {
    let w = world().await;
    // The same words as a placeholder, typed in normal style by a human.
    let (pane, mut body, keys) = codex_pane(&w, "› Ask Codex to do anything\x1b[3G", "unexpected input").await;
    body["text"] = json!("from the web");
    let response = w.client.post(w.pane_url(&pane, "message")).json(&body).send().await.unwrap();
    assert_eq!(response.status(), 409);
    assert_eq!(response.json::<Value>().await.unwrap()["error"], "needs_terminal");
    assert!(std::fs::read(keys).unwrap().is_empty());
}

#[tokio::test]
async fn codex_submits_only_the_unchanged_paste() {
    for (after, status) in [
        ("› from the web", 204),
        ("› from the web + my draft", 409),
        ("Run this?\n› 1. Yes\n  2. No\nPress enter to confirm or esc to cancel", 409),
    ] {
        let w = world().await;
        let (pane, mut body, keys) = codex_pane(&w, "› \x1b[2mAsk a follow-up question\x1b[0m\x1b[3G", after).await;
        body["text"] = json!("from the web");
        let response = w.client.post(w.pane_url(&pane, "message")).json(&body).send().await.unwrap();
        assert_eq!(response.status(), status);
        if status == 204 { w.tmux.wait_for(&pane, "submitted"); }
        let sent = std::fs::read_to_string(keys).unwrap();
        assert!(sent.contains("from the web"), "{sent:?}");
        assert_eq!(sent.contains('\r'), status == 204, "{sent:?}");
    }
}

#[tokio::test]
async fn a_delayed_codex_redraw_does_not_repeat_or_blindly_submit_the_paste() {
    for (after, status) in [("› from the web", 204), ("› from the web and another draft", 409)] {
        let w = world().await;
        std::fs::write(w.app.state_dir.path().join("delay"), "").unwrap();
        let (pane, mut body, keys) = codex_pane(&w, "› \x1b[2mAsk Codex to do anything\x1b[0m\x1b[3G", after).await;
        body["text"] = json!("from the web");
        let response = w.client.post(w.pane_url(&pane, "message")).json(&body).send().await.unwrap();
        assert_eq!(response.status(), status);
        if status == 204 { w.tmux.wait_for(&pane, "submitted"); }
        let sent = std::fs::read_to_string(keys).unwrap();
        assert_eq!(sent.matches("from the web").count(), 1, "{sent:?}");
        assert_eq!(sent.matches('\r').count(), usize::from(status == 204), "{sent:?}");
    }
}

#[tokio::test]
async fn terminal_input_during_a_collapsed_paste_stops_the_automatic_enter() {
    let w = world().await;
    std::fs::write(w.app.state_dir.path().join("delay"), "").unwrap();
    let (pane, mut body, keys) = codex_pane(&w, "› ", "› [Pasted Content 1001 chars]").await;
    let mut socket = w.app.ws(&format!("/ws/term?pane={}&mode=native", pane.replace('%', "%25"))).await;
    body["text"] = json!("x".repeat(1001));
    let request = w.client.post(w.pane_url(&pane, "message")).json(&body);
    let send = tokio::spawn(async move { request.send().await.unwrap() });
    // Another page types before the repaint. The display itself looks unchanged.
    tokio::time::timeout(Duration::from_secs(5), async {
        while std::fs::metadata(&keys).unwrap().len() == 0 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }).await.unwrap();
    socket.send(Message::Binary(b"mine".to_vec().into())).await.unwrap();
    let response = send.await.unwrap();
    assert_eq!(response.status(), 409);
    let sent = std::fs::read_to_string(keys).unwrap();
    assert!(sent.contains("mine") && !sent.contains('\r'), "{sent:?}");
}

#[tokio::test]
async fn codex_requires_every_option_before_moving_and_again_before_enter() {
    let w = world().await;
    let before = "Would you like to run the following command?\n$ echo sample\n› 1. Yes\n  2. No\nPress enter to confirm or esc to cancel";
    let after = before.replace("› 1. Yes\n  2.", "  1. Yes, always\n› 2.");
    let (pane, target, keys) = codex_pane(&w, before, &after).await;
    let url = w.pane_url(&pane, "menu");
    let shown: Value = w.client.get(&url).send().await.unwrap().json().await.unwrap();
    let menu = &shown["menu"];
    let mut body = json!({"kind":"codex", "session_id":target["session_id"], "process_id":target["process_id"],
        "title":menu["title"], "context":menu["context"],
        "number":2, "label":"No"});
    // Old clients have no snapshot. A changed first option must also block a tap on the unchanged second one.
    assert_eq!(w.client.post(&url).json(&body).send().await.unwrap().status(), 409);
    body["choices"] = menu["choices"].clone();
    body["choices"][0]["label"] = json!("Yes, just once");
    assert_eq!(w.client.post(&url).json(&body).send().await.unwrap().status(), 409);
    let stale_close = json!({"kind":"codex", "session_id":target["session_id"], "process_id":target["process_id"],
        "title":menu["title"], "context":menu["context"],
        "choices":body["choices"], "close":true});
    assert_eq!(w.client.post(&url).json(&stale_close).send().await.unwrap().status(), 409);
    assert!(std::fs::read(&keys).unwrap().is_empty());

    body["choices"] = menu["choices"].clone();
    body["process_id"] = json!("previous");
    assert_eq!(w.client.post(&url).json(&body).send().await.unwrap().status(), 409);
    assert!(std::fs::read(&keys).unwrap().is_empty());
    body["process_id"] = target["process_id"].clone();
    assert_eq!(w.client.post(&url).json(&body).send().await.unwrap().status(), 409);
    assert_eq!(std::fs::read(&keys).unwrap(), b"\x1b[B", "only Down, no Enter");

    // A fresh answer to the new menu still works.
    let fresh: Value = w.client.get(&url).send().await.unwrap().json().await.unwrap();
    assert_eq!(fresh["menu"]["choices"][0]["label"], "Yes, always");
    body["choices"] = fresh["menu"]["choices"].clone();
    assert_eq!(w.client.post(&url).json(&body).send().await.unwrap().status(), 200);
    w.tmux.wait_for(&pane, "submitted");
    assert_eq!(std::fs::read(keys).unwrap(), b"\x1b[B\r");
}

#[tokio::test]
async fn a_background_or_stopped_claude_never_gets_a_paste() {
    let w = world().await;
    let (pane, pid) = w.pane("c", "cat");
    w.claude(pid, 4242, "busy");
    let stat = w.app.proc_dir.path().join("4242/stat");
    let original = std::fs::read_to_string(&stat).unwrap();
    let mut wrong_tty: Vec<_> = original.split_whitespace().collect();
    wrong_tty[6] = "1";
    for changed in [
        original.replace(" 4242 4194304 ", " 7777 4194304 "),
        original.replace(") S ", ") T "),
        wrong_tty.join(" "),
    ] {
        assert_ne!(changed, original);
        std::fs::write(&stat, changed).unwrap();
        assert_eq!(w.send(&pane, "not for the shell").await.status(), 409);
        assert!(!w.tmux.screen(&pane).contains("not for the shell"));
    }
}

#[tokio::test]
async fn claude_losing_the_terminal_or_being_replaced_after_paste_receives_no_enter() {
    for change in ["background", "restart"] {
        let w = world().await;
        let dir = w.app.state_dir.path();
        let script = dir.join("change.py");
        let log = dir.join("received");
        let stat = w.app.proc_dir.path().join("4242/stat");
        let session = w.app.claude_dir.path().join("sessions/4242.json");
        std::fs::write(&script, r#"
import os, sys, tty
from pathlib import Path
log, stat, session = map(Path, sys.argv[1:4])
tty.setraw(0)
os.write(1, b"\x1b[?2004hready\r\n")
while True:
    data = os.read(0, 65536)
    if not data: break
    with log.open("ab") as out: out.write(data)
    if b"\x1b[201~" in log.read_bytes():
        if sys.argv[4] == "background":
            stat.write_text(stat.read_text().replace(" 4242 4194304 ", " 7777 4194304 "))
        else:
            for path in (stat, session):
                path.write_text(path.read_text().replace("704242", "704243"))
        os.write(1, b"changed")
"#).unwrap();
        let command = format!("python3 {} {} {} {} {change}", script.display(), log.display(), stat.display(), session.display());
        let (pane, pid) = w.pane("c", &command);
        w.claude(pid, 4242, "busy");
        w.tmux.wait_for(&pane, "ready");
        let sent = w.send(&pane, "one paste").await;
        w.tmux.wait_for(&pane, "changed");
        assert_eq!(sent.status(), 409);
        let received = std::fs::read_to_string(log).unwrap();
        assert!(received.contains("one paste"));
        assert!(!received.contains('\r'));
    }
}

#[tokio::test]
async fn message_is_pasted_and_submitted_when_working_or_done() {
    let w = world().await;
    let (pane, pane_pid) = w.pane("c", "cat");
    let transcript = w.claude(pane_pid, 4242, "busy");
    append_line(&transcript, &assistant("a1", "네"));
    let response = w.send(&pane, "첫 줄 $HOME\n둘째 줄").await;
    assert_eq!(response.status(), 204);
    w.tmux.wait_for(&pane, "둘째 줄");
    // cat prints a line back only after Enter, so seeing it twice means it was submitted.
    let screen = w.tmux.screen(&pane);
    assert_eq!(screen.matches("둘째 줄").count(), 2, "{screen}");
    assert!(screen.contains("첫 줄 $HOME"));
}

#[tokio::test]
async fn messages_sent_at_once_arrive_one_by_one_and_in_full() {
    let w = world().await;
    let kept = tempfile::NamedTempFile::new().unwrap();
    let (pane, pane_pid) = w.pane("c", &format!("cat > {}", kept.path().display()));
    w.claude(pane_pid, 4242, "busy");
    let sent: Vec<String> = (0..6).map(|n| format!("message number {n}")).collect();
    let replies = futures_util::future::join_all(sent.iter().map(|text| w.send(&pane, text))).await;
    for reply in replies {
        assert_eq!(reply.status(), 204);
    }
    tokio::time::sleep(Duration::from_millis(300)).await;
    let mut got: Vec<String> = std::fs::read_to_string(kept.path()).unwrap().lines().map(str::to_string).collect();
    got.sort();
    assert_eq!(got, sent);
}

#[tokio::test]
async fn a_message_is_submitted_though_the_page_goes_away_meanwhile() {
    let w = world().await;
    let kept = tempfile::NamedTempFile::new().unwrap();
    let (pane, pane_pid) = w.pane("c", &format!("cat > {}", kept.path().display()));
    w.claude(pane_pid, 4242, "busy");
    // The first message holds the pane, so the second waits for its turn when its client gives up.
    let first = w.send(&pane, "first");
    let second = w.client.post(w.pane_url(&pane, "message")).json(&json!({"text": "second"})).timeout(Duration::from_millis(60)).send();
    let (first, _) = tokio::join!(first, second);
    assert_eq!(first.status(), 204);
    tokio::time::sleep(Duration::from_millis(800)).await;
    let got = std::fs::read_to_string(kept.path()).unwrap();
    assert!(got.contains("second\n"), "pasted and submitted: {got:?}");
}

#[tokio::test]
async fn message_is_409_in_question_or_permission_state() {
    let w = world().await;
    let (pane, pane_pid) = w.pane("c", "cat");
    let transcript = w.claude(pane_pid, 4242, "busy");
    append_line(&transcript, &question("a1", "toolu_q", "계속할까요?"));
    let response = w.send(&pane, "붙여 넣으면 안 되는 글").await;
    assert_eq!(response.status(), 409);
    assert_eq!(response.json::<Value>().await.unwrap()["error"], "needs_terminal");
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert!(!w.tmux.screen(&pane).contains("붙여"));
}

#[tokio::test]
async fn message_and_mode_key_are_refused_the_moment_a_menu_is_on_screen() {
    let w = world().await;
    let (pane, pane_pid) = w.pane("c", "cat");
    let transcript = w.claude(pane_pid, 4242, "busy");
    // The tool call was written just now, so the transcript alone still says "working".
    append_line(&transcript, &tool_use("a1", "toolu_1", "Bash", json!({"command": "rm -rf build"})));
    w.tmux.run(&["send-keys", "-t", &pane, "-l", "Do you want to proceed?"]);
    w.tmux.run(&["send-keys", "-t", &pane, "Enter"]);
    w.tmux.run(&["send-keys", "-t", &pane, "-l", "❯ 1. Yes"]);
    w.tmux.run(&["send-keys", "-t", &pane, "Enter"]);
    w.tmux.run(&["send-keys", "-t", &pane, "-l", "  2. No, and tell Claude what to do differently"]);
    w.tmux.run(&["send-keys", "-t", &pane, "Enter"]);
    w.tmux.wait_for(&pane, "2. No");
    let response = w.send(&pane, "메뉴에 들어가면 안 되는 글").await;
    assert_eq!(response.status(), 409);
    assert_eq!(response.json::<Value>().await.unwrap()["error"], "needs_terminal");
    let mode = w.client.post(w.pane_url(&pane, "keys")).json(&json!({"key": "shift-tab"})).send().await.unwrap();
    assert_eq!(mode.status(), 409);
    let escape = w.client.post(w.pane_url(&pane, "keys")).json(&json!({"key": "escape"})).send().await.unwrap();
    assert_eq!(escape.status(), 204, "escape only cancels, so it stays allowed");
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert!(!w.tmux.screen(&pane).contains("메뉴에"));
}

#[tokio::test]
async fn message_is_409_when_claude_is_gone() {
    let w = world().await;
    let (pane, _) = w.pane("s", "cat");
    let response = w.send(&pane, "rm -rf ~").await;
    assert_eq!(response.status(), 409);
    assert_eq!(response.json::<Value>().await.unwrap()["error"], "agent_gone");
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert!(!w.tmux.screen(&pane).contains("rm -rf"));
}

#[tokio::test]
async fn message_rejects_empty_and_over_100k() {
    let w = world().await;
    let (pane, pane_pid) = w.pane("c", "cat");
    w.claude(pane_pid, 4242, "busy");
    assert_eq!(w.send(&pane, "").await.status(), 400);
    assert_eq!(w.send(&pane, " \n ").await.status(), 400);
    assert_eq!(w.send(&pane, &"가".repeat(100_001)).await.status(), 400);
    let body_without_text = w.client.post(w.pane_url(&pane, "message")).json(&json!({})).send().await.unwrap();
    assert_eq!(body_without_text.status(), 400);
}

#[tokio::test]
async fn keys_endpoint_sends_escape_and_shift_tab() {
    let w = world().await;
    let (pane, pane_pid) = w.pane("c", "cat -v");
    w.claude(pane_pid, 4242, "busy");
    for (key, shown) in [("escape", "^["), ("shift-tab", "^[[Z")] {
        let r = w.client.post(w.pane_url(&pane, "keys")).json(&json!({"key": key})).send().await.unwrap();
        assert_eq!(r.status(), 204, "{key}");
        w.tmux.run(&["send-keys", "-t", &pane, "Enter"]);
        w.tmux.wait_for(&pane, shown);
    }
    let unknown = w.client.post(w.pane_url(&pane, "keys")).json(&json!({"key": "C-c"})).send().await.unwrap();
    assert_eq!(unknown.status(), 400);
    let (plain, _) = w.pane("s", "cat");
    let gone = w.client.post(w.pane_url(&plain, "keys")).json(&json!({"key": "escape"})).send().await.unwrap();
    assert_eq!(gone.status(), 409);
}

#[tokio::test]
async fn events_push_new_items_for_watched_panes_only() {
    let w = world().await;
    let (watched, watched_pid) = w.pane("a", "cat");
    let (other, other_pid) = w.pane("b", "cat");
    let watched_file = w.claude(watched_pid, 4242, "busy");
    let other_file = w.claude(other_pid, 4343, "busy");
    append_line(&watched_file, &user("u0", "이미 있던 글"));
    let mut ws = w.app.ws("/ws/events").await;
    ws.send(Message::Text(json!({"type": "watch", "panes": [watched]}).to_string().into())).await.unwrap();
    tokio::time::sleep(Duration::from_millis(600)).await;
    append_line(&other_file, &assistant("b1", "보지 않는 pane"));
    append_line(&watched_file, &tool_use("a1", "toolu_1", "Bash", json!({"command": "make"})));
    append_line(&watched_file, &tool_result("u1", "toolu_1", "ok", false));

    let mut frames: Vec<Value> = Vec::new();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    while let Ok(Some(Ok(message))) = tokio::time::timeout_at(deadline, ws.next()).await {
        if let Message::Text(text) = message {
            let value: Value = serde_json::from_str(&text).unwrap();
            if value["type"] == "conversation" {
                frames.push(value);
            }
        }
    }
    assert!(frames.iter().all(|f| f["pane"] == watched), "{frames:?}");
    assert!(frames.iter().all(|f| f["pane"] != other));
    let items: Vec<&Value> = frames.iter().flat_map(|f| f["items"].as_array().unwrap()).collect();
    assert_eq!(items.len(), 2, "only what was appended after watching began: {items:?}");
    assert_eq!(items[0]["id"], "toolu_1");
    assert_eq!(items[1]["patch"], true);
}

#[tokio::test]
async fn snapshot_frames_carry_the_agent_state() {
    let w = world().await;
    let (pane, pane_pid) = w.pane("c", "cat");
    let transcript = w.claude(pane_pid, 4242, "busy");
    append_line(&transcript, &user("u1", "시작"));
    let mut ws = w.app.ws("/ws/events").await;
    let agent_in = |frame: &Value| -> Value {
        frame["snapshot"]["sessions"][0]["windows"].as_array().unwrap().iter().flat_map(|w| w["panes"].as_array().unwrap().clone()).find(|p| p["id"] == pane.as_str()).unwrap()["agent"].clone()
    };
    let first: Value = match ws.next().await.unwrap().unwrap() {
        Message::Text(text) => serde_json::from_str(&text).unwrap(),
        other => panic!("{other:?}"),
    };
    assert_eq!(agent_in(&first)["state"], "working");
    append_line(&transcript, &question("a1", "toolu_q", "계속할까요?"));
    let deadline = tokio::time::Instant::now() + Duration::from_secs(4);
    loop {
        let message = tokio::time::timeout_at(deadline, ws.next()).await.expect("a frame with the new state").unwrap().unwrap();
        if let Message::Text(text) = message {
            let frame: Value = serde_json::from_str(&text).unwrap();
            if frame["type"] == "tmux" && agent_in(&frame)["state"] == "question" {
                break;
            }
        }
    }
}

#[tokio::test]
async fn commands_lists_project_user_plugin_and_builtin_entries() {
    let w = world().await;
    let project = tempfile::tempdir().unwrap();
    let write = |path: PathBuf, text: &str| {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    let claude = w.app.claude_dir.path();
    write(project.path().join(".claude/commands/deploy.md"), "---\ndescription: \"스테이징에 올린다\"\n---\n본문\n");
    write(project.path().join(".claude/commands/db/migrate.md"), "no front matter here\n");
    write(project.path().join(".claude/skills/review/SKILL.md"), "---\nname: review\ndescription: Review the diff\n---\n");
    write(claude.join("commands/cc-restart.md"), "---\ndescription: Restart\n---\n");
    write(claude.join("commands/deploy.md"), "---\ndescription: the user's own deploy, hidden by the project's\n---\n");
    write(claude.join("skills/paper-review/SKILL.md"), "---\ndescription: Review a paper\n---\n");
    write(claude.join("skills/folded/SKILL.md"), "---\nname: folded\ndescription: >-\n  Look at the logs\n  and say what broke\nmodel: m\n---\n");
    write(claude.join("skills/not-a-skill/notes.md"), "x");
    write(claude.join("plugins/cache/market/superpowers/7.0.0/skills/brainstorming/SKILL.md"), "---\ndescription: old\n---\n");
    write(claude.join("plugins/cache/market/superpowers/7.0.2/skills/brainstorming/SKILL.md"), "---\ndescription: new\n---\n");
    write(claude.join("plugins/cache/market/superpowers/7.0.2/commands/plan.md"), "---\ndescription: Plan it\n---\n");
    let older = std::time::SystemTime::now() - Duration::from_secs(3600);
    std::fs::File::open(claude.join("plugins/cache/market/superpowers/7.0.0")).unwrap().set_modified(older).unwrap();
    w.tmux.run(&["new-window", "-d", "-t", "base:", "-n", "p", "-c", project.path().to_str().unwrap(), "cat"]);
    let pane = w.tmux.run(&["display-message", "-p", "-t", "base:p", "#{pane_id}"]).trim().to_string();

    let response = w.client.get(w.pane_url(&pane, "commands")).send().await.unwrap();
    assert_eq!(response.status(), 200);
    let found: Vec<Value> = response.json().await.unwrap();
    let get = |name: &str| found.iter().find(|c| c["name"] == name).unwrap_or_else(|| panic!("no {name} in {found:?}"));
    assert_eq!(get("deploy"), &json!({"name": "deploy", "description": "스테이징에 올린다", "source": "project"}));
    assert_eq!(get("db:migrate")["description"], "");
    assert_eq!(get("review")["source"], "project");
    assert_eq!(get("cc-restart")["source"], "user");
    assert_eq!(get("paper-review")["description"], "Review a paper");
    assert_eq!(get("folded")["description"], "Look at the logs and say what broke");
    assert_eq!(get("superpowers:brainstorming"), &json!({"name": "superpowers:brainstorming", "description": "new", "source": "plugin"}));
    assert_eq!(get("superpowers:plan")["source"], "plugin");
    assert_eq!(get("clear")["source"], "builtin");
    assert!(!found.iter().any(|c| c["name"] == "not-a-skill"));
    assert_eq!(found.iter().filter(|c| c["name"] == "deploy").count(), 1);
    let names: Vec<&str> = found.iter().map(|c| c["name"].as_str().unwrap()).collect();
    let mut sorted = names.clone();
    sorted.sort();
    assert_eq!(names, sorted);

    assert_eq!(w.app.client.get(w.pane_url(&pane, "commands")).send().await.unwrap().status(), 401);
    let gone: Vec<Value> = w.client.get(w.pane_url("%999", "commands")).send().await.unwrap().json().await.unwrap();
    assert!(gone.iter().all(|c| c["source"] != "project"), "a pane that is gone still gets the user's commands");
}

#[tokio::test]
async fn the_mode_is_read_from_the_screen_of_a_claude_pane() {
    let w = &world().await;
    let (pane, pane_pid) = w.pane("c", "cat");
    w.claude(pane_pid, 4242, "idle");
    let mode = |pane: String| async move { w.client.get(w.pane_url(&pane, "mode")).send().await.unwrap().json::<Value>().await.unwrap() };
    assert_eq!(mode(pane.clone()).await, json!({"mode": "default"}));
    w.tmux.run(&["send-keys", "-t", &pane, "-l", "  ⏸ plan mode on (shift+tab to cycle)"]);
    w.tmux.run(&["send-keys", "-t", &pane, "Enter"]);
    w.tmux.wait_for(&pane, "plan mode on");
    assert_eq!(mode(pane.clone()).await, json!({"mode": "plan"}));

    // A pane without Claude Code has no mode, whatever its screen says.
    let (shell, _) = w.pane("s", "cat");
    w.tmux.run(&["send-keys", "-t", &shell, "-l", "plan mode on"]);
    w.tmux.run(&["send-keys", "-t", &shell, "Enter"]);
    w.tmux.wait_for(&shell, "plan mode on");
    assert_eq!(mode(shell).await, json!({"mode": null}));
    let anonymous = common::client().get(w.pane_url(&pane, "mode")).send().await.unwrap();
    assert_eq!(anonymous.status(), 401);
}

#[tokio::test]
async fn a_pane_whose_session_changed_tells_the_app_to_read_again() {
    let w = world().await;
    let (pane, pane_pid) = w.pane("a", "cat");
    let first = w.claude(pane_pid, 4242, "busy");
    append_line(&first, &user("u0", "첫 세션"));
    let mut ws = w.app.ws("/ws/events").await;
    ws.send(Message::Text(json!({"type": "watch", "panes": [pane]}).to_string().into())).await.unwrap();
    tokio::time::sleep(Duration::from_millis(600)).await;
    // The same process goes on with another session, as after /clear.
    let second = fake::running(w.app.claude_dir.path(), w.app.proc_dir.path(), pane_pid, 4242, "/work/proj", "sess-next", "busy");
    append_line(&second, &user("n0", "새 세션"));
    let stale = w.client.get(w.pane_url(&pane, "conversation?session_id=sess-4242")).send().await.unwrap();
    assert_eq!(stale.status(), 409);
    let stale = w.client.post(w.pane_url(&pane, "message")).json(&json!({
        "text":"old draft", "kind":"claude", "session_id":"sess-4242"
    })).send().await.unwrap();
    assert_eq!(stale.status(), 409);

    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    let mut reset = false;
    while let Ok(Some(Ok(message))) = tokio::time::timeout_at(deadline, ws.next()).await {
        if let Message::Text(text) = message {
            let value: Value = serde_json::from_str(&text).unwrap();
            if value["type"] == "conversation" && value["pane"] == pane && value["reset"] == true {
                assert_eq!(value["session_id"], "sess-next");
                reset = true;
                break;
            }
        }
    }
    assert!(reset, "the app is told to read the conversation again");
    assert_eq!(w.conversation(&pane).await["items"][0]["text"], "새 세션");
}

#[tokio::test]
async fn a_picture_of_the_conversation_is_served_to_the_signed_in_only() {
    let w = world().await;
    let (pane, pane_pid) = w.pane("a", "cat");
    let file = w.claude(pane_pid, 4242, "busy");
    append_line(&file, &tool_use("a1", "toolu_1", "Read", json!({"file_path": "/made/up.png"})));
    let at = std::fs::metadata(&file).unwrap().len();
    append_line(
        &file,
        &json!({"type": "user", "uuid": "u1", "message": {"role": "user", "content": [{"type": "tool_result", "tool_use_id": "toolu_1", "content": [
            {"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": "aGVsbG8="}},
        ]}]}})
        .to_string(),
    );
    let url = w.pane_url(&pane, &format!("conversation/image?at={at}&block=0&part=0"));
    let response = w.client.get(&url).send().await.unwrap();
    assert_eq!(response.status(), 200);
    assert_eq!(response.headers()["content-type"], "image/png");
    assert_eq!(response.headers()["x-content-type-options"], "nosniff");
    assert_eq!(response.bytes().await.unwrap().as_ref(), b"hello");
    assert_eq!(w.app.client.get(&url).send().await.unwrap().status(), 401);
    assert_eq!(w.client.get(w.pane_url(&pane, "conversation/image?at=0&block=0&part=0")).send().await.unwrap().status(), 404);
}

/// Logs what it is sent, and draws a permission prompt as soon as something is pasted.
const ASKS_MEANWHILE: &str = r#"
import os, sys, tty
tty.setraw(0)
sys.stdout.write("\x1b[?2004hready\r\n"); sys.stdout.flush()
while True:
    got = os.read(0, 65536)
    with open(sys.argv[1], "ab") as out: out.write(got)
    if b"\x1b[201~" in got:
        sys.stdout.write("Do you want to proceed?\r\n ❯ 1. Yes\r\n   2. No\r\n esc to cancel\r\n"); sys.stdout.flush()
"#;

#[tokio::test]
async fn a_prompt_that_comes_up_during_a_message_is_not_answered_by_its_enter() {
    let w = world().await;
    let dir = tempfile::tempdir().unwrap();
    let (script, log) = (dir.path().join("asks.py"), dir.path().join("keys"));
    std::fs::write(&script, ASKS_MEANWHILE).unwrap();
    let (pane, pane_pid) = w.pane("c", &format!("python3 {} {}", script.display(), log.display()));
    w.claude(pane_pid, 4242, "busy");
    w.tmux.wait_for(&pane, "ready");
    let response = w.send(&pane, "다음 일").await;
    assert_eq!(response.status(), 409);
    assert_eq!(response.json::<Value>().await.unwrap()["error"], "needs_terminal");
    tokio::time::sleep(Duration::from_millis(300)).await;
    let keys = std::fs::read(&log).unwrap();
    assert!(!keys.contains(&b'\r'), "{:?}", String::from_utf8_lossy(&keys));
}

#[tokio::test]
async fn nothing_is_typed_while_claude_waits_on_a_dialog_of_any_kind() {
    let w = world().await;
    let (pane, pane_pid) = w.pane("c", "cat");
    let transcript = w.claude(pane_pid, 4242, "idle");
    append_line(&transcript, &assistant("a1", "네"));
    fake::age(&transcript, 60);
    assert_eq!(w.conversation(&pane).await["state"], "done");
    for waiting_for in ["dialog open", "sandbox request", "something new"] {
        fake::set_waiting(w.app.claude_dir.path(), 4242, "/work/proj", "sess-4242", waiting_for);
        assert_eq!(w.conversation(&pane).await["state"], "question", "{waiting_for}");
        assert_eq!(w.send(&pane, "들어가면 안 되는 글").await.status(), 409, "{waiting_for}");
    }
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(!w.tmux.screen(&pane).contains("들어가면"));
}

#[tokio::test]
async fn nothing_is_typed_into_the_question_whether_the_folder_is_trusted() {
    let w = world().await;
    let kept = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(kept.path(), " Accessing workspace:\n /work/proj\n ❯ No, exit\n   Yes, I trust this folder\n enter to confirm · esc to cancel\n").unwrap();
    let (pane, pane_pid) = w.pane("c", &format!("cat {} -", kept.path().display()));
    let transcript = w.claude(pane_pid, 4242, "idle");
    append_line(&transcript, &assistant("a1", "지난 이야기"));
    fake::age(&transcript, 60);
    w.tmux.wait_for(&pane, "esc to cancel");
    let response = w.send(&pane, "들어가면 안 되는 글").await;
    assert_eq!(response.status(), 409);
    assert_eq!(response.json::<Value>().await.unwrap()["error"], "needs_terminal");
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(!w.tmux.screen(&pane).contains("들어가면"));
}

#[tokio::test]
async fn a_question_left_open_by_a_session_that_ended_does_not_refuse_messages_for_ever() {
    let w = world().await;
    let (pane, pane_pid) = w.pane("c", "cat");
    let transcript = w.claude(pane_pid, 4242, "idle");
    append_line(&transcript, &question("a1", "toolu_q", "계속할까요?"));
    fake::age(&transcript, 60);
    assert_eq!(w.conversation(&pane).await["state"], "done");
    assert_eq!(w.send(&pane, "이어서 하자").await.status(), 204);
}

#[tokio::test]
async fn a_message_is_submitted_though_the_terminal_is_scrolled_back() {
    let w = world().await;
    let kept = tempfile::NamedTempFile::new().unwrap();
    let (pane, pane_pid) = w.pane("c", &format!("cat > {}", kept.path().display()));
    w.claude(pane_pid, 4242, "busy");
    // As the wheel of a mouse does: keys go to tmux's copy mode then.
    w.tmux.run(&["copy-mode", "-t", &pane]);
    assert_eq!(w.send(&pane, "scrolled back").await.status(), 204);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(std::fs::read_to_string(kept.path()).unwrap(), "scrolled back\n");
}

/// Goes on with another session while a message is being pasted, as after a `/clear` sent just before it.
const CLEARED_MEANWHILE: &str = r#"
import os, sys, tty
tty.setraw(0)
sys.stdout.write("\x1b[?2004hready\r\n"); sys.stdout.flush()
while True:
    got = os.read(0, 65536)
    with open(sys.argv[1], "ab") as out: out.write(got)
    if b"\x1b[201~" in got:
        with open(sys.argv[2]) as was: text = was.read()
        with open(sys.argv[2], "w") as now: now.write(text.replace("sess-4242", "sess-next"))
"#;

#[tokio::test]
async fn a_message_is_submitted_though_claude_goes_on_with_another_session_meanwhile() {
    let w = world().await;
    let dir = tempfile::tempdir().unwrap();
    let (script, log) = (dir.path().join("cleared.py"), dir.path().join("keys"));
    std::fs::write(&script, CLEARED_MEANWHILE).unwrap();
    let session = w.app.claude_dir.path().join("sessions/4242.json");
    let (pane, pane_pid) = w.pane("c", &format!("python3 {} {} {}", script.display(), log.display(), session.display()));
    w.claude(pane_pid, 4242, "busy");
    w.tmux.wait_for(&pane, "ready");
    assert_eq!(w.send(&pane, "다음 일").await.status(), 204);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(std::fs::read_to_string(&session).unwrap().contains("sess-next"));
    assert!(std::fs::read(&log).unwrap().ends_with(b"\r"));
}

/// Draws its screen as Claude Code does: what was sent, the box with what is typed, a line under it.
const BOXED: &str = r#"
import os, sys, tty
tty.setraw(0)
said, typed = [], ""
def shown(text): return "❯ " + text.replace("\n", "\r\n  ") + "\r\n"
def draw():
    rule = "─" * 60 + "\r\n"
    out = "\x1b[2J\x1b[H\x1b[?2004h" + "".join(map(shown, said)) + "● Bash(make)\r\n" + rule + shown(typed) + rule + "  ⏵⏵ auto mode on\r\n"
    os.write(1, out.encode())
draw()
while True:
    got = os.read(0, 65536).decode().replace("\x1b[200~", "").replace("\x1b[201~", "")
    for c in got.replace("\r\n", "\n"):
        if c == "\r" and got == "\r":
            said.append(typed); typed = ""
            with open(sys.argv[1], "a") as out: out.write(said[-1] + "\0")
        else: typed += "\n" if c == "\r" else c
    draw()
"#;

#[tokio::test]
async fn a_message_that_is_a_numbered_list_is_no_menu() {
    let w = world().await;
    let dir = tempfile::tempdir().unwrap();
    let (script, log) = (dir.path().join("boxed.py"), dir.path().join("said"));
    std::fs::write(&script, BOXED).unwrap();
    let (pane, pane_pid) = w.pane("c", &format!("python3 {} {}", script.display(), log.display()));
    let transcript = w.claude(pane_pid, 4242, "busy");
    append_line(&transcript, &tool_use("a1", "toolu_1", "Bash", json!({"command": "make"})));
    fake::age(&transcript, 60);
    w.tmux.wait_for(&pane, "auto mode on");
    let list = "1. 로그를 고친다\n2. 시험을 돌린다";
    assert_eq!(w.send(&pane, list).await.status(), 204, "in the box");
    w.tmux.wait_for(&pane, "● Bash");
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(w.conversation(&pane).await["state"], "working", "in the talk above the box");
    assert_eq!(w.send(&pane, "그리고 esc to cancel 은 무슨 뜻이야?").await.status(), 204);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(std::fs::read_to_string(&log).unwrap(), format!("{list}\0그리고 esc to cancel 은 무슨 뜻이야?\0"));
}

#[tokio::test]
async fn what_is_written_between_reading_a_conversation_and_watching_it_is_pushed() {
    let tmux = TestTmux::start();
    let dir = tempfile::tempdir().unwrap();
    // A busy machine: every question to tmux takes a while.
    let slow = dir.path().join("tmux");
    std::fs::write(&slow, format!("#!/bin/sh\nsleep 0.3\nexec {} \"$@\"\n", common::tmux_bin().display())).unwrap();
    std::fs::set_permissions(&slow, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let socket = tmux.socket.clone();
    let app = spawn_app_with(|config| {
        config.tmux_socket = Some(socket);
        config.tmux = slow;
    })
    .await;
    let client = app.login().await;
    let w = World { tmux, app, client };
    let (pane, pane_pid) = w.pane("a", "cat");
    let transcript = w.claude(pane_pid, 4242, "busy");
    append_line(&transcript, &user("u0", "이미 있던 글"));
    let device = w.app.session().await;
    let mut ws = tokio_tungstenite::connect_async(w.app.ws_request("/ws/events", Some(&device))).await.unwrap().0;
    // As the page does on every connection: it asks to watch, and reads the talk at the same time.
    ws.send(Message::Text(json!({"type": "watch", "panes": [pane]}).to_string().into())).await.unwrap();
    let read = device.on(common::client().get(w.pane_url(&pane, "conversation"))).send().await.unwrap().json::<Value>().await.unwrap();
    assert_eq!(read["items"].as_array().unwrap().len(), 1);
    append_line(&transcript, &assistant("a1", "그 사이에 쓴 답"));
    let deadline = tokio::time::Instant::now() + Duration::from_secs(4);
    while let Ok(Some(Ok(message))) = tokio::time::timeout_at(deadline, ws.next()).await {
        if message.to_text().is_ok_and(|text| text.contains(r#""type":"conversation""#) && text.contains("그 사이에 쓴 답")) {
            return;
        }
    }
    panic!("the answer never came");
}

#[tokio::test]
async fn a_transcript_written_anew_is_read_again() {
    let w = world().await;
    let (pane, pane_pid) = w.pane("a", "cat");
    let transcript = w.claude(pane_pid, 4242, "busy");
    append_line(&transcript, &user("u0", "질문"));
    append_line(&transcript, &assistant("a0", "지워질 답"));
    let mut ws = w.app.ws("/ws/events").await;
    ws.send(Message::Text(json!({"type": "watch", "panes": [pane]}).to_string().into())).await.unwrap();
    tokio::time::sleep(Duration::from_millis(600)).await;
    // Without its last line, and then longer than it was, before anyone looks.
    std::fs::write(&transcript, format!("{}\n{}\n", user("u0", "질문"), assistant("a1", &"다시 쓴 답 ".repeat(40)))).unwrap();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    while let Ok(Some(Ok(message))) = tokio::time::timeout_at(deadline, ws.next()).await {
        if message.to_text().is_ok_and(|text| text.contains("\"reset\":true")) {
            return;
        }
    }
    panic!("the app goes on showing what is no longer there");
}
