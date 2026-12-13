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

const CHECK_BOXES: &str = "\
──────────────────────────────────────────
  Ask  Color ✔   Toppings   Submit
  Toppings?
  ❯ 1. [ ] Ham
           Ham
    2. [ ] Egg
           Egg
    3. [ ] Type something else
       Next
  ↑/↓ to navigate · ←/→ to switch · space to toggle · esc to cancel
";

impl World {
    /// A pane drawing `screen` with Claude Code pretended in it; returns (pane, key log).
    fn menu_pane(&self, screen: &str) -> (String, PathBuf) {
        let script = self.dir.path().join("draw.py");
        std::fs::write(&script, DRAW).unwrap();
        let shown = self.dir.path().join("screen.txt");
        std::fs::write(&shown, screen).unwrap();
        let log = self.dir.path().join("keys.log");
        let program = format!("python3 {} {} {}", script.display(), shown.display(), log.display());
        self.tmux.run(&["new-window", "-d", "-t", "base:", "-n", "m", &program]);
        let out = self.tmux.run(&["display-message", "-p", "-t", "base:m", "#{pane_id} #{pane_pid}"]);
        let (pane, pid) = out.split_once(' ').unwrap();
        let transcript = fake::running(self.app.claude_dir.path(), self.app.proc_dir.path(), pid.parse().unwrap(), 4242, "/work/proj", "sess-4242", "busy");
        append_line(&transcript, &tool_use("a1", "toolu_1", "Bash", json!({"command": "rm -rf build"})));
        self.tmux.wait_for(pane, "esc to cancel");
        (pane.to_string(), log)
    }

    fn url(&self, pane: &str) -> String {
        self.app.url(&format!("/api/panes/{}/menu", pane.replace('%', "%25")))
    }

    async fn menu(&self, pane: &str) -> Value {
        let response = self.client.get(self.url(pane)).send().await.unwrap();
        assert_eq!(response.status(), 200);
        response.json::<Value>().await.unwrap()["menu"].clone()
    }

    async fn answer(&self, pane: &str, body: Value) -> reqwest::Response {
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
async fn a_check_box_is_ticked_by_its_number_and_next_is_the_right_arrow() {
    let w = world().await;
    let (pane, log) = w.menu_pane(CHECK_BOXES);
    assert_eq!(w.menu(&pane).await["next"], true);
    assert_eq!(w.answer(&pane, json!({"number": 2, "label": "Egg"})).await.status(), 200);
    let typed = w.answer(&pane, json!({"number": 3, "label": "Type something else"})).await;
    assert_eq!(typed.status(), 409, "what is typed is answered in the terminal");
    assert_eq!(w.answer(&pane, json!({"next": true})).await.status(), 200);
    assert_eq!(keys(&log), "b'2'\nb'\\x1b[C'\n");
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
