//! Optional integration test with a real Codex TUI and a loopback-only Responses fixture.
//! LABDECK_TEST_CODEX=/absolute/path/to/codex cargo test -p labdeck --test codex_cli -- --ignored

mod common;

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

use axum::{extract::State, http::header, routing::post, Router};
use common::{spawn_app_with, tmux::TestTmux};
use labdeck::claude::codex::empty_input;
use serde_json::{json, Value};

static TURNS: LazyLock<Vec<(String, &'static str)>> = LazyLock::new(|| vec![
    ("Check the first sample".into(), "Mocked answer one"),
    ("두 번째 표본도 확인해 줘".into(), "Mocked answer two"),
    // One over Codex's collapse boundary, counting characters instead of bytes.
    ("한글abc".repeat(200) + "끝", "Mocked answer three"),
    // Below that boundary, but too many lines for our 28-row pane.
    ((1..=55).map(|n| format!("항목 {n:02}")).collect::<Vec<_>>().join("\n"), "Mocked answer four"),
    // Exactly at the threshold, wide glyphs wrap even without line breaks.
    ("가나다라마바사아자차".repeat(100), "Mocked answer five"),
]);

// The CLI may also request a title. Count only messages that reach the conversation.
async fn responses(State(turn): State<Arc<AtomicUsize>>) -> ([(header::HeaderName, &'static str); 1], String) {
    let n = turn.load(Ordering::SeqCst);
    let id = format!("resp_local_{n}");
    let msg = json!({"id":format!("msg_local_{n}"), "type":"message", "role":"assistant",
        "content":[{"type":"output_text", "text":TURNS[n].1}]});
    let events = [
        json!({"type":"response.created","response":{"id":id}}),
        json!({"type":"response.output_item.done","output_index":0,"item":msg}),
        json!({"type":"response.completed","response":{"id":id,"output":[msg]}}),
    ];
    let mut body = String::new();
    for event in events {
        body.push_str(&format!("event: {}\ndata: {event}\n\n", event["type"].as_str().unwrap()));
    }
    ([(header::CONTENT_TYPE, "text/event-stream")], body)
}

async fn get(client: &reqwest::Client, url: &str) -> Value {
    client.get(url).send().await.unwrap().error_for_status().unwrap().json().await.unwrap()
}

#[tokio::test]
#[ignore = "requires LABDECK_TEST_CODEX pointing to an installed Linux Codex CLI"]
async fn real_cli_handles_drafts_long_pastes_and_scrolled_input_through_labdeck() {
    let cli = PathBuf::from(std::env::var_os("LABDECK_TEST_CODEX").expect("explicit LABDECK_TEST_CODEX is required"));
    assert!(cli.is_absolute() && cli.is_file());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let turn = Arc::new(AtomicUsize::new(0));
    let fixture = Router::new().route("/responses", post(responses)).with_state(turn.clone());
    tokio::spawn(async move { axum::serve(listener, fixture).await.unwrap() });

    let socket = TestTmux::unstarted();
    let app = spawn_app_with(|config| {
        config.tmux_socket = Some(socket.socket.clone());
        config.proc_dir = "/proc".into();
    }).await;
    // Drop the private tmux server before its temporary home.
    let tmux = socket;
    let home = app.state_dir.path();
    let codex_home = home.join(".codex");
    std::fs::create_dir_all(&codex_home).unwrap();
    let config = format!(r#"
model_provider = "test"
model = "gpt-5"
check_for_update_on_startup = false
[projects.{}]
trust_level = "trusted"
[model_providers.test]
name = "test"
base_url = "http://{addr}"
wire_api = "responses"
[analytics]
enabled = false
"#, json!(home));
    std::fs::write(codex_home.join("config.toml"), config).unwrap();

    // A direct exec, without the runner's login, credentials or inherited model settings.
    let pane = tmux.run(&[
        "new-session", "-d", "-P", "-F", "#{pane_id}", "-s", "fixture", "-x", "108", "-y", "28", "-c", home.to_str().unwrap(),
        "/usr/bin/env", "-i", "TERM=xterm-256color", "LANG=C.UTF-8", "NO_PROXY=127.0.0.1", "HTTPS_PROXY=http://127.0.0.1:1",
        "HTTP_PROXY=http://127.0.0.1:1", &format!("HOME={}", home.display()), &format!("CODEX_HOME={}", codex_home.display()),
        &format!("PATH={}", std::env::var("PATH").unwrap()), cli.to_str().unwrap(),
    ]);
    let client = app.login().await;
    let api = |part: &str| app.url(&format!("/api/panes/{}/{part}", pane.replace('%', "%25")));
    let capture = || tmux.run(&[
        "display-message", "-p", "-t", &pane, "#{cursor_x} #{cursor_y}", ";", "capture-pane", "-pe", "-t", &pane,
    ]);
    for (n, (prompt, answer)) in TURNS.iter().enumerate() {
        let began = Instant::now();
        let (agent, home_column) = loop {
            let snapshot = get(&client, &app.url("/api/tmux")).await;
            let current = &snapshot["sessions"][0]["windows"][0]["panes"][0];
            let agent = &current["agent"];
            // A previous user turn also starts with ›. Wait for the actual composer,
            // exercising both the first prompt and the follow-up placeholder.
            let styled = capture();
            let (cursor, screen) = styled.split_once('\n').unwrap_or_default();
            if current["id"] == pane && agent["kind"] == "codex" && agent["state"] == "done"
                && empty_input(screen, cursor)
            {
                break (agent.clone(), cursor.split_once(' ').unwrap().0.to_owned());
            }
            assert!(began.elapsed() < Duration::from_secs(30), "not ready: {agent}\n{styled:?}");
            tokio::time::sleep(Duration::from_millis(200)).await;
        };
        let id = agent["session_id"].as_str().unwrap();
        let process = agent["process_id"].as_str().unwrap();
        assert!(!id.is_empty() && (n == 0 || !id.starts_with("pending-")));
        if n == 1 {
            // A human draft at Home must survive a web send entirely untouched.
            let draft = "keep this terminal draft";
            tmux.run(&["send-keys", "-t", &pane, "-l", draft]);
            tmux.wait_for(&pane, draft);
            tmux.run(&["send-keys", "-t", &pane, "Home"]);
            let began = Instant::now();
            while capture().split_whitespace().next() != Some(home_column.as_str()) {
                assert!(began.elapsed() < Duration::from_secs(5), "Home: {:?}", capture());
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            let blocked = json!({"kind":"codex","session_id":id,"process_id":process,"text":"do not mix"});
            let response = client.post(api("message")).json(&blocked).send().await.unwrap();
            assert_eq!(response.status(), 409);
            assert_eq!(response.json::<Value>().await.unwrap()["error"], "needs_terminal");
            let screen = tmux.screen(&pane);
            assert!(screen.contains(draft) && !screen.contains("do not mix"), "{screen}");
            // Remove only the draft created here, then prove that sending still works.
            tmux.run(&["send-keys", "-t", &pane, "End", "C-u"]);
            let began = Instant::now();
            while !capture().split_once('\n').is_some_and(|(cursor, screen)| empty_input(screen, cursor)) {
                assert!(began.elapsed() < Duration::from_secs(5), "not empty: {:?}", capture());
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        }
        turn.store(n, Ordering::SeqCst);
        let message = json!({"kind":"codex","session_id":id,"process_id":process,"text":prompt});
        let response = client.post(api("message")).json(&message).send().await.unwrap();
        let status = response.status();
        assert_eq!(status, 204, "{}\n{:?}", response.text().await.unwrap(), capture());

        let began = Instant::now();
        loop {
            let conversation = get(&client, &api("conversation")).await;
            let items = conversation["items"].as_array().unwrap();
            let count = |role: &str, text: &str| items.iter().filter(|item| item["kind"] == role && item["text"] == text).count();
            if count("assistant", answer) > 0 {
                for (question, reply) in &TURNS[..=n] {
                    assert_eq!(count("user", question), 1, "{conversation}");
                    assert_eq!(count("assistant", reply), 1, "{conversation}");
                }
                break;
            }
            assert!(began.elapsed() < Duration::from_secs(30), "turn {n}: {conversation}\n{}", tmux.screen(&pane));
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
        let agents = get(&client, &app.url("/api/agents")).await;
        assert!(agents["sessions"].as_array().unwrap().iter().any(|s| s["kind"] == "codex" && s["pane"] == pane), "{agents}");
    }
}
