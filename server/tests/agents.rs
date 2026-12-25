mod common;
use common::claude::{self as fake, *};
use common::tmux::TestTmux;
use common::{spawn_app_with, TestApp};
use serde_json::{json, Value};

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
    fn pane(&self) -> (String, u32) {
        let out = self.tmux.run(&["display-message", "-p", "-t", "base:", "#{pane_id} #{pane_pid}"]);
        let (id, pid) = out.split_once(' ').unwrap();
        (id.to_string(), pid.parse().unwrap())
    }

    fn claude(&self, parent: u32, pid: u32, status: &str) -> std::path::PathBuf {
        fake::running(self.app.claude_dir.path(), self.app.proc_dir.path(), parent, pid, "/work/proj", &format!("sess-{pid}"), status)
    }

    /// A shell that `pid` began `after` ticks after itself, the only one.
    fn shell(&self, pid: u32, after: u64) {
        let proc_dir = self.app.proc_dir.path();
        let start = 700_000 + pid as u64 + after;
        std::fs::create_dir_all(proc_dir.join(format!("{pid}/task/{pid}"))).unwrap();
        std::fs::write(proc_dir.join(format!("{pid}/task/{pid}/children")), "9001 9002 ").unwrap();
        std::fs::create_dir_all(proc_dir.join("9001")).unwrap();
        std::fs::write(proc_dir.join("9001/comm"), "bash\n").unwrap();
        std::fs::write(proc_dir.join("9001/stat"), format!("9001 (bash) S {pid} 1 1 0 -1 0 0 0 0 0 0 0 0 0 20 0 1 0 {start} 0 0\n")).unwrap();
    }

    async fn sessions(&self) -> Vec<Value> {
        let response = self.client.get(self.app.url("/api/agents")).send().await.unwrap();
        assert_eq!(response.status(), 200);
        response.json::<Value>().await.unwrap()["sessions"].as_array().unwrap().clone()
    }
}

#[tokio::test]
async fn needs_a_sign_in() {
    let w = world().await;
    let response = common::client().get(w.app.url("/api/agents")).send().await.unwrap();
    assert_eq!(response.status(), 401);
}

#[tokio::test]
async fn shows_the_sessions_in_tmux_and_those_outside_it() {
    let w = world().await;
    assert!(w.sessions().await.is_empty());
    let (pane, pid) = w.pane();
    let transcript = w.claude(pid, 4242, "idle");
    append_line(&transcript, &user("u1", "표를 만들어줘"));
    append_line(&transcript, &question("a1", "t1", "어느 열을 뺄까요?"));
    let outside = w.claude(1, 5151, "idle");
    append_line(&outside, &user("u1", "정리해줘"));
    append_line(&outside, &assistant("a1", "다 했습니다."));
    fake::age(&outside, 60);
    let mut found = w.sessions().await;
    found.sort_by_key(|session| session["id"].to_string());
    assert_eq!(found.len(), 2);
    let [inside, outside] = &found[..] else { unreachable!() };
    assert_eq!((&inside["pane"], &inside["state"]), (&json!(pane), &json!("question")));
    assert_eq!((&inside["question"], &inside["request"]), (&json!("어느 열을 뺄까요?"), &json!("표를 만들어줘")));
    assert_eq!((&outside["pane"], &outside["state"], &outside["request"]), (&Value::Null, &json!("done"), &json!("정리해줘")));
    // One begun by another is part of that one's work.
    w.claude(4242, 4343, "busy");
    assert_eq!(w.sessions().await.len(), 2);
}

#[tokio::test]
async fn a_session_with_only_the_monitors_of_its_plugins_is_at_rest() {
    let w = world().await;
    let (_, pid) = w.pane();
    let transcript = w.claude(pid, 4242, "shell");
    append_line(&transcript, &assistant("a1", "다 했습니다."));
    fake::age(&transcript, 60);
    assert_eq!(w.sessions().await[0]["state"], "working", "when its shells cannot be told apart");
    w.shell(4242, 150);
    assert_eq!(w.sessions().await[0]["state"], "done");
    // A shell it began later is work of its own.
    w.shell(4242, 60_000);
    assert_eq!(w.sessions().await[0]["state"], "working");
}

#[tokio::test]
async fn a_plan_to_approve_is_told_from_another_permission() {
    let w = world().await;
    let (_, pid) = w.pane();
    let transcript = w.claude(pid, 4242, "idle");
    fake::set_waiting(w.app.claude_dir.path(), 4242, "/work/proj", "sess-4242", "permission prompt");
    append_line(&transcript, &tool_use("a1", "t1", "ExitPlanMode", json!({"plan": "1. 표를 만든다"})));
    let session = &w.sessions().await[0];
    assert_eq!((&session["state"], &session["plan"]), (&json!("permission"), &json!(true)));
    append_line(&transcript, &tool_use("a2", "t2", "Bash", json!({"command": "make", "description": "Build it"})));
    let session = &w.sessions().await[0];
    assert_eq!((&session["state"], &session["plan"]), (&json!("permission"), &json!(false)));
}
