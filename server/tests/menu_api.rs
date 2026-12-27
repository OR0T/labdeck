mod common;
use std::path::{Path, PathBuf};
use std::time::Duration;

use common::claude::{self as fake, *};
use common::tmux::TestTmux;
use common::{spawn_app_with, TestApp};
use serde_json::{json, Value};

struct World {
    tmux: TestTmux,
    app: TestApp,
    client: reqwest::Client,
    dir: tempfile::TempDir,
}

async fn world() -> World {
    let tmux = TestTmux::start();
    let socket = tmux.socket.clone();
    let app = spawn_app_with(|config| config.tmux_socket = Some(socket)).await;
    let client = app.login().await;
    World { tmux, app, client, dir: tempfile::tempdir().unwrap() }
}

/// Draws `screen`, then writes each key it is sent to the log, one per line; after a 1 it
/// clears the screen, as Claude Code does once a choice is taken.
const DRAW: &str = r#"
import os, sys, tty
screen, log = open(sys.argv[1]).read(), sys.argv[2]
sys.stdout.write(screen.replace("\n", "\r\n")); sys.stdout.flush()
tty.setraw(0)
while True:
    key = os.read(0, 8)
    with open(log, "a") as out: out.write(repr(key) + "\n")
    if key == b"1":
        sys.stdout.write("\x1b[2J\x1b[Htaken\r\n"); sys.stdout.flush()
"#;

const PERMISSION: &str = "\
──────────────────────────────────────────
 Bash command
 Remove the build folder
 rm -rf build
 Do you want to proceed?
 ❯ 1. Yes
   2. Yes, and don't ask again for: rm *
   3. No
 tab to amend · esc to cancel
";

impl World {
    /// A pane drawing `screen` with Claude Code pretended in it; returns (pane, key log).
    fn menu_pane(&self, screen: &str) -> (String, PathBuf) {
        let script = self.dir.path().join("draw.py");
        std::fs::write(&script, DRAW).unwrap();
        let shown = self.dir.path().join("screen.txt");
        std::fs::write(&shown, screen).unwrap();
        let log = self.dir.path().join("keys.log");
        self.claude_pane(&script, &shown, log)
    }

    /// A pane with a question that answers to keys as Claude Code's does; the log gets the answer.
    fn question_pane(&self, title: &str, options: &[&str], under: Option<&str>) -> (String, PathBuf) {
        let shown = self.dir.path().join("question.json");
        std::fs::write(&shown, json!({"head": "Ask · 방향", "title": title, "options": options, "under": under}).to_string()).unwrap();
        let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/common/form.py");
        self.claude_pane(&script, &shown, self.dir.path().join("answer.log"))
    }

    /// A form of two questions, the second with check boxes, as form.py draws it.
    fn form_pane(&self) -> (String, PathBuf) {
        let shown = self.dir.path().join("question.json");
        let questions = json!([{"tab": "점심", "title": "점심은?", "options": ["밥", "면"]}, {"tab": "곁들임", "title": "곁들일 것은?", "options": ["차", "과일"], "under": "Next"}]);
        std::fs::write(&shown, json!({ "questions": questions }).to_string()).unwrap();
        let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/common/form.py");
        self.claude_pane(&script, &shown, self.dir.path().join("answer.log"))
    }

    fn claude_pane(&self, script: &Path, shown: &Path, log: PathBuf) -> (String, PathBuf) {
        let program = format!("python3 {} {} {}", script.display(), shown.display(), log.display());
        self.tmux.run(&["new-window", "-d", "-t", "base:", "-n", "m", &program]);
        let out = self.tmux.run(&["display-message", "-p", "-t", "base:m", "#{pane_id} #{pane_pid}"]);
        let (pane, pid) = out.split_once(' ').unwrap();
        let transcript = fake::running(self.app.claude_dir.path(), self.app.proc_dir.path(), pid.parse().unwrap(), 4242, "/work/proj", "sess-4242", "busy");
        append_line(&transcript, &tool_use("a1", "toolu_1", "Bash", json!({"command": "rm -rf build"})));
        self.tmux.wait_for(pane, "esc to cancel");
        (pane.to_string(), log)
    }

    fn pane_pid(&self, pane: &str) -> u32 {
        self.tmux.run(&["display-message", "-p", "-t", pane, "#{pane_pid}"]).trim().parse().unwrap()
    }

    fn url(&self, pane: &str) -> String {
        self.app.url(&format!("/api/panes/{}/menu", pane.replace('%', "%25")))
    }

    async fn menu(&self, pane: &str) -> Value {
        let response = self.client.get(self.url(pane)).send().await.unwrap();
        assert_eq!(response.status(), 200);
        response.json::<Value>().await.unwrap()["menu"].clone()
    }

    /// Answers as the app does: with the title and context of the menu it shows.
    async fn answer(&self, pane: &str, mut body: Value) -> reqwest::Response {
        let shown = self.menu(pane).await;
        for part in ["title", "context"] {
            if body.get(part).is_none() {
                body[part] = shown.get(part).cloned().unwrap_or(json!([]));
            }
        }
        if !body["title"].is_string() {
            body["title"] = json!("");
        }
        self.client.post(self.url(pane)).json(&body).send().await.unwrap()
    }
}

fn keys(log: &Path) -> String {
    std::fs::read_to_string(log).unwrap_or_default()
}

#[tokio::test]
async fn the_menu_on_screen_is_given_with_its_choices() {
    let w = world().await;
    let (pane, _) = w.menu_pane(PERMISSION);
    let menu = w.menu(&pane).await;
    assert_eq!(menu["title"], "Do you want to proceed?");
    assert_eq!(menu["context"], json!(["Bash command", "Remove the build folder", "rm -rf build"]));
    assert_eq!(menu["choices"][2], json!({"number": 3, "label": "No", "typed": false}));
}

#[tokio::test]
async fn a_choice_is_sent_as_its_number_and_the_next_screen_comes_back() {
    let w = world().await;
    let (pane, log) = w.menu_pane(PERMISSION);
    let response = w.answer(&pane, json!({"number": 1, "label": "Yes"})).await;
    assert_eq!(response.status(), 200);
    assert_eq!(response.json::<Value>().await.unwrap()["menu"], Value::Null, "the menu went once answered");
    assert_eq!(keys(&log), "b'1'\n");
}

#[tokio::test]
async fn a_choice_that_no_longer_carries_its_label_is_refused_and_nothing_is_sent() {
    let w = world().await;
    let (pane, log) = w.menu_pane(PERMISSION);
    // What the app showed was another menu, whose 2 meant something else.
    let response = w.answer(&pane, json!({"number": 2, "label": "No"})).await;
    assert_eq!(response.status(), 409);
    assert_eq!(response.json::<Value>().await.unwrap()["error"], "needs_terminal");
    let typed = w.answer(&pane, json!({"number": 9, "label": "Yes"})).await;
    assert_eq!(typed.status(), 409);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(keys(&log), "");
}

#[tokio::test]
async fn check_boxes_are_ticked_by_number_and_handed_in_with_the_line_under_them() {
    for under in ["Next", "Submit"] {
        let w = world().await;
        let (pane, log) = w.question_pane("토핑?", &["Ham", "Egg"], Some(under));
        let menu = w.menu(&pane).await;
        assert_eq!((&menu["next"], &menu["last"]), (&json!(true), &json!(under == "Submit")));
        let after = w.answer(&pane, json!({"number": 2, "label": "Egg"})).await.json::<Value>().await.unwrap();
        assert_eq!(after["menu"]["choices"][1]["checked"], true);
        assert_eq!(w.answer(&pane, json!({"next": true})).await.status(), 200);
        assert_eq!(keys(&log), "[\"Egg\"]\n");
    }
}

#[tokio::test]
async fn a_question_waits_before_the_transcript_has_it() {
    let w = world().await;
    let (pane, _) = w.question_pane("어느 쪽?", &["A", "B"], None);
    for (waiting_for, state, summary) in [("input needed", "question", "어느 쪽?"), ("permission prompt", "permission", "Ask · 방향"), ("something new", "permission", "Ask · 방향")] {
        let transcript = fake::running(w.app.claude_dir.path(), w.app.proc_dir.path(), w.pane_pid(&pane), 4242, "/work/proj", "sess-4242", "busy");
        std::fs::write(&transcript, "").unwrap();
        append_line(&transcript, &user("u1", "골라 줘"));
        fake::set_waiting(w.app.claude_dir.path(), 4242, "/work/proj", "sess-4242", waiting_for);
        let sessions: Value = w.client.get(w.app.url("/api/tmux")).send().await.unwrap().json().await.unwrap();
        let found = sessions["sessions"].as_array().unwrap().iter().flat_map(|s| s["windows"].as_array().unwrap()).flat_map(|w| w["panes"].as_array().unwrap()).find(|p| p["id"] == *pane).unwrap();
        assert_eq!((&found["agent"]["state"], &found["agent"]["summary"]), (&json!(state), &json!(summary)), "{waiting_for}");
    }
}

#[tokio::test]
async fn a_typed_answer_goes_into_its_field_whole() {
    let w = world().await;
    let (pane, log) = w.question_pane("어느 쪽?", &["A", "B"], None);
    let bare = w.answer(&pane, json!({"number": 3, "label": "Type something else"})).await;
    assert_eq!(bare.status(), 409, "it needs a text");
    let blank = w.answer(&pane, json!({"number": 3, "label": "Type something else", "text": " \n"})).await;
    assert_eq!(blank.status(), 409);
    let on_a = w.answer(&pane, json!({"number": 1, "label": "A", "text": "다른 답"})).await;
    assert_eq!(on_a.status(), 409, "a choice takes no text");
    let long = w.answer(&pane, json!({"number": 3, "label": "Type something else", "text": "가".repeat(10_001)})).await;
    assert_eq!(long.status(), 400);
    assert_eq!(keys(&log), "");
    let text = "둘 다 아님\n1. 먼저 C\n2. 그다음 Enter";
    let response = w.answer(&pane, json!({"number": 3, "label": "Type something else", "text": text})).await;
    assert_eq!(response.status(), 200);
    assert_eq!(response.json::<Value>().await.unwrap()["menu"], Value::Null);
    assert_eq!(keys(&log), format!("{}\n", json!(text)));
}

#[tokio::test]
async fn a_typed_answer_is_one_more_check_box_and_others_can_still_be_ticked() {
    let w = world().await;
    let (pane, log) = w.question_pane("토핑?", &["Ham", "Egg"], Some("Submit"));
    let body = json!({"number": 3, "label": "Type something else", "text": "치즈\n1. 많이"});
    let after = w.answer(&pane, body).await.json::<Value>().await.unwrap();
    assert_eq!(after["menu"]["choices"][2], json!({"number": 3, "label": "치즈", "hint": "1. 많이", "checked": true, "typed": false}));
    // The pointer is under the choices now, where a digit does nothing.
    let after = w.answer(&pane, json!({"number": 1, "label": "Ham"})).await.json::<Value>().await.unwrap();
    assert_eq!(after["menu"]["choices"][0]["checked"], true);
    assert_eq!(w.answer(&pane, json!({"next": true})).await.status(), 200);
    assert_eq!(keys(&log), "[\"Ham\", \"치즈\\n1. 많이\"]\n");
}

#[tokio::test]
async fn a_field_left_open_in_the_terminal_takes_no_digit() {
    let w = world().await;
    let (pane, log) = w.question_pane("어느 쪽?", &["A", "B"], None);
    w.tmux.run(&["send-keys", "-t", &pane, "3"]);
    w.tmux.wait_for(&pane, "ctrl+g to edit");
    w.tmux.run(&["send-keys", "-t", &pane, "-l", "쓰다 만 글"]);
    w.tmux.wait_for(&pane, "쓰다 만 글");
    assert_eq!(w.answer(&pane, json!({"number": 2, "label": "B"})).await.status(), 200);
    assert_eq!(keys(&log), "\"B\"\n");
}

#[tokio::test]
async fn without_claude_there_is_no_menu_to_answer() {
    let w = world().await;
    let (pane, log) = w.menu_pane(PERMISSION);
    std::fs::remove_dir_all(w.app.claude_dir.path().join("sessions")).unwrap();
    assert_eq!(w.menu(&pane).await, Value::Null);
    let response = w.answer(&pane, json!({"number": 1, "label": "Yes"})).await;
    assert_eq!(response.status(), 409);
    assert_eq!(response.json::<Value>().await.unwrap()["error"], "agent_gone");
    assert_eq!(keys(&log), "");
}

#[tokio::test]
async fn a_tap_meant_for_one_permission_prompt_does_not_allow_the_next() {
    let w = world().await;
    let (pane, log) = w.menu_pane(PERMISSION);
    // The app still shows a prompt that was answered in the terminal since. Every prompt has a "1. Yes".
    for seen in [
        json!({"number": 1, "label": "Yes", "title": "Do you want to proceed?", "context": ["Bash command", "List files", "ls"]}),
        json!({"number": 1, "label": "Yes", "title": "Do you want to make this edit?"}),
        json!({"number": 1, "label": "Yes", "title": "Do you want to proceed?", "context": []}),
    ] {
        let response = w.answer(&pane, seen).await;
        assert_eq!(response.status(), 409);
        assert_eq!(response.json::<Value>().await.unwrap()["error"], "needs_terminal");
    }
    // An answer that does not say what it is for is not taken.
    let bare = w.client.post(w.url(&pane)).json(&json!({"number": 1, "label": "Yes"})).send().await.unwrap();
    assert!(bare.status().is_client_error());
    assert_eq!(keys(&log), "");
}

#[tokio::test]
async fn the_questions_of_a_form_are_gone_through_and_handed_in() {
    let w = world().await;
    let (pane, log) = w.form_pane();
    let menu = w.menu(&pane).await;
    assert_eq!(menu["ask"], json!({"at": 1, "of": 2, "answered": false}));
    assert_eq!(w.answer(&pane, json!({"go": "back"})).await.status(), 409, "there is none before the first");
    let after = |response: reqwest::Response| async { response.json::<Value>().await.unwrap()["menu"].clone() };
    let second = after(w.answer(&pane, json!({"go": "forward"})).await).await;
    assert_eq!((&second["title"], &second["ask"]["at"]), (&json!("곁들일 것은?"), &json!(2)));
    let first = after(w.answer(&pane, json!({"go": "back"})).await).await;
    assert_eq!(first["ask"]["at"], 1);
    // A choice answers its question and goes on; back there it is marked, and it cannot be skipped.
    let second = after(w.answer(&pane, json!({"number": 2, "label": "면"})).await).await;
    assert_eq!(second["ask"]["at"], 2);
    let first = after(w.answer(&pane, json!({"go": "back"})).await).await;
    assert_eq!((&first["ask"]["answered"], &first["choices"][1]["label"], &first["choices"][1]["chosen"]), (&json!(true), &json!("면"), &json!(true)));
    assert_eq!(w.answer(&pane, json!({"go": "skip"})).await.status(), 409);
    let second = after(w.answer(&pane, json!({"go": "forward"})).await).await;
    // Skipping the last question goes to where the answers are handed in.
    let review = after(w.answer(&pane, json!({"go": "skip"})).await).await;
    assert_eq!(second["ask"]["at"], 2);
    assert_eq!((&review["ask"]["at"], &review["choices"][0]["label"]), (&json!(3), &json!("Submit answers")));
    assert_eq!(w.answer(&pane, json!({"go": "forward"})).await.status(), 409);
    assert_eq!(w.answer(&pane, json!({"number": 1, "label": "Submit answers"})).await.status(), 200);
    w.tmux.wait_for(&pane, "answered");
    assert_eq!(keys(&log), "{\"점심\": \"면\"}\n");
}

#[tokio::test]
async fn an_own_answer_is_the_first_tick_of_a_question_in_a_form() {
    let w = world().await;
    let (pane, log) = w.form_pane();
    assert_eq!(w.answer(&pane, json!({"go": "forward"})).await.status(), 200);
    // Its tab gets a mark as soon as the text is in, and the Enter still goes with it.
    let response = w.answer(&pane, json!({"number": 3, "label": "Type something else", "text": "견과"})).await;
    assert_eq!(response.status(), 200);
    let menu = response.json::<Value>().await.unwrap()["menu"].clone();
    assert_eq!((&menu["ask"]["answered"], &menu["choices"][2]["checked"]), (&json!(true), &json!(true)));
    // The pointer is under the choices, where the arrows do not switch.
    let first = w.answer(&pane, json!({"go": "back"})).await;
    assert_eq!(first.json::<Value>().await.unwrap()["menu"]["ask"]["at"], 1);
    assert_eq!(keys(&log), "");
}

#[tokio::test]
async fn closing_sends_escape_only_to_the_menu_that_was_shown() {
    let w = world().await;
    let (pane, log) = w.question_pane("어느 쪽?", &["A", "B"], None);
    let stale = w.answer(&pane, json!({"close": true, "title": "Do you want to proceed?"})).await;
    assert_eq!(stale.status(), 409);
    assert_eq!(keys(&log), "");
    assert_eq!(w.answer(&pane, json!({"close": true})).await.status(), 200);
    w.tmux.wait_for(&pane, "answered");
    assert_eq!(keys(&log), "\"cancelled\"\n");
}

#[tokio::test]
async fn a_single_question_has_no_other_to_go_to() {
    let w = world().await;
    let (pane, log) = w.question_pane("어느 쪽?", &["A", "B"], None);
    assert_eq!(w.menu(&pane).await["ask"], json!({"at": 1, "of": 1, "answered": false}));
    for go in ["back", "forward", "skip"] {
        assert_eq!(w.answer(&pane, json!({ "go": go })).await.status(), 409, "{go}");
    }
    assert_eq!(keys(&log), "");
}

#[tokio::test]
async fn a_form_with_an_own_answer_in_it_is_not_closed_from_here() {
    // Claude Code puts such a text into its message box when the form is closed (seen with 2.1.358).
    let w = world().await;
    let (pane, log) = w.form_pane();
    assert_eq!(w.answer(&pane, json!({"number": 3, "label": "Type something else", "text": "죽"})).await.status(), 200);
    assert_eq!(w.menu(&pane).await["ask"]["at"], 2);
    let refused = w.answer(&pane, json!({"close": true})).await;
    assert_eq!(refused.status(), 409);
    assert_eq!(refused.json::<Value>().await.unwrap()["error"], "own_answer");
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(keys(&log), "");
}

#[tokio::test]
async fn a_form_without_one_is_closed_from_any_question() {
    let w = world().await;
    let (pane, log) = w.form_pane();
    assert_eq!(w.answer(&pane, json!({"go": "forward"})).await.status(), 200);
    assert_eq!(w.answer(&pane, json!({"close": true})).await.status(), 200);
    w.tmux.wait_for(&pane, "answered");
    assert_eq!(keys(&log), "\"cancelled\"\n");
}

#[tokio::test]
async fn a_text_left_in_the_field_keeps_the_question_open() {
    let w = world().await;
    let (pane, log) = w.question_pane("어느 쪽?", &["A", "B"], None);
    w.tmux.run(&["send-keys", "-t", &pane, "3"]);
    w.tmux.wait_for(&pane, "ctrl+g to edit");
    w.tmux.run(&["send-keys", "-t", &pane, "-l", "쓰다 만 글"]);
    w.tmux.wait_for(&pane, "쓰다 만 글");
    assert_eq!(w.answer(&pane, json!({"close": true})).await.status(), 409);
    assert_eq!(keys(&log), "");
}
