//! How much of the AI subscriptions is used: read from where the tools leave it.

mod common;

use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::time::Duration;

use common::{spawn_app_with, TestApp};
use labdeck::auth::Clock;
use labdeck::config::Config;
use serde_json::{json, Value};

async fn app_with(adjust: impl FnOnce(&mut Config)) -> (TestApp, reqwest::Client) {
    let app = spawn_app_with(adjust).await;
    let client = app.login().await;
    (app, client)
}

fn put(home: &Path, name: &str, text: &str) {
    let file = home.join(name);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, text).unwrap();
}

async fn usage(app: &TestApp, client: &reqwest::Client) -> Vec<Value> {
    let response = client.get(app.url("/api/usage")).send().await.unwrap();
    assert_eq!(response.status(), 200);
    response.json::<Value>().await.unwrap()["tools"].as_array().unwrap().clone()
}

#[tokio::test]
async fn usage_needs_sign_in_and_is_empty_where_no_tool_left_anything() {
    let (app, client) = app_with(|_| {}).await;
    assert_eq!(app.client.get(app.url("/api/usage")).send().await.unwrap().status(), 401);
    assert_eq!(usage(&app, &client).await, Vec::<Value>::new());
}

#[tokio::test]
async fn claude_use_is_that_of_the_account_signed_in_now() {
    let (app, client) = app_with(|_| {}).await;
    let now = app.clock.now();
    let state = json!({
        "current": "acct-b",
        "accounts": {
            "acct-a": {"email": "other@example.com", "plan": "Pro", "t": now - 50, "five_hour": {"pct": 99.0, "resets_at": now + 10, "t": now - 50}},
            "acct-b": {
                "email": "me@example.com", "plan": "Max 20x", "t": now - 30,
                "five_hour": {"pct": 42.5, "resets_at": now + 7200, "t": now - 30},
                // Its week is over: nothing of the new one is used yet.
                "seven_day": {"pct": 80.0, "resets_at": now - 5, "t": now - 4000},
            },
        },
        "sessions": {"s1": {"account": "acct-b", "name": "secret name", "cwd": "/secret/dir", "t": now}},
    });
    put(app.state_dir.path(), ".cache/xu/claude-usage.json", &state.to_string());

    let tools = usage(&app, &client).await;
    assert_eq!(
        tools,
        vec![json!({
            "name": "Claude Code", "plan": "Max 20x", "at": now - 30, "failed": false,
            "windows": [{"window": "5h", "used": 42.5, "resets_at": now + 7200}, {"window": "7d", "used": 0.0, "resets_at": null}],
        })]
    );
    // Neither the account nor what the sessions are about goes out.
    let text = serde_json::to_string(&tools).unwrap();
    assert!(!text.contains("example.com") && !text.contains("secret"), "{text}");

    // A file that cannot be read is no tool, not an error.
    put(app.state_dir.path(), ".cache/xu/claude-usage.json", "{ cut short");
    assert_eq!(usage(&app, &client).await, Vec::<Value>::new());
}

#[tokio::test]
async fn codex_use_is_the_last_one_its_newest_conversation_was_told() {
    let (app, client) = app_with(|_| {}).await;
    let now = app.clock.now();
    let line = |used: f64, text: &str| {
        json!({
            "timestamp": "2027-01-15T08:00:00.000Z", "type": "event_msg",
            "payload": {"type": "token_count", "said": text, "rate_limits": {
                "plan_type": "plus",
                "primary": {"used_percent": used, "window_minutes": 300, "resets_at": now + 600},
                "secondary": {"used_percent": 7.0, "window_minutes": 10080, "resets_at": now + 90000},
            }},
        })
        .to_string()
    };
    let rollout = format!("{}\n{}\n{{\"type\":\"other\"}}\n{{\"rate_limits\": cut", line(10.0, "first"), line(33.0, "private words"));
    put(app.state_dir.path(), ".codex/sessions/2027/01/15/rollout-2027-01-15T08-00-00-abc.jsonl", &rollout);
    put(app.state_dir.path(), ".codex/sessions/2027/01/15/notes.jsonl", &line(99.0, "not a rollout"));

    let tools = usage(&app, &client).await;
    assert_eq!(tools.len(), 1, "{tools:?}");
    assert_eq!(tools[0]["name"], "Codex");
    assert_eq!(tools[0]["plan"], "Plus");
    assert_eq!(tools[0]["windows"], json!([{"window": "5h", "used": 33.0, "resets_at": now + 600}, {"window": "7d", "used": 7.0, "resets_at": now + 90000}]));
    assert!(!serde_json::to_string(&tools).unwrap().contains("private"));
}

#[test]
fn codex_checks_only_five_recent_tails_including_resumed_sessions_in_old_folders() {
    use std::time::UNIX_EPOCH;
    let home = tempfile::tempdir().unwrap();
    let root = home.path().join(".codex/sessions");
    let line = json!({"msg":{"rate_limits":{"primary":{"used_percent":42.0,"window_minutes":300,"resets_in_seconds":600}}}}).to_string();
    // The sixth most recently modified rollout has limits, but the five newer ones do not.
    for i in 1..=6 {
        let name = format!("2026/01/{i:02}/rollout-{i}.jsonl");
        put(&root, &name, if i == 1 { &line } else { "{}" });
        std::fs::File::open(root.join(name)).unwrap().set_modified(UNIX_EPOCH + Duration::from_secs(i)).unwrap();
    }
    let read = || labdeck::usage::codex(home.path(), 0);
    assert!(read().is_none());
    let old = "2025/01/01/rollout-resumed.jsonl";
    put(&root, old, &format!("{line}\n{}", "x".repeat(300_000)));
    assert!(read().is_none(), "limits outside the tail are ignored");
    put(&root, old, &format!("{}\n{line}\n{{\"rate_limits\":", "x".repeat(300_000)));
    let tool = read().unwrap();
    assert_eq!(tool.windows[0].used, 42.0);
    assert_eq!(tool.windows[0].resets_at, Some(tool.at + 600));
}

#[test]
fn codex_usage_follows_the_accounts_own_folder_elsewhere_and_no_link_below_it() {
    use std::os::unix::fs::symlink;
    let other = tempfile::tempdir().unwrap();
    let name = ".codex/sessions/2026/01/01/rollout-foreign.jsonl";
    put(other.path(), name, r#"{"rate_limits":{"primary":{"used_percent":99.0}}}"#);
    for relative in Path::new(name).ancestors().filter(|path| !path.as_os_str().is_empty()) {
        let home = tempfile::tempdir().unwrap();
        let link = home.path().join(relative);
        std::fs::create_dir_all(link.parent().unwrap()).unwrap();
        symlink(other.path().join(relative), &link).unwrap();
        // The folder may be kept on another disk, by a link of the owner's own.
        let moved = [".codex", ".codex/sessions"].map(Path::new).contains(&relative);
        assert_eq!(labdeck::usage::codex(home.path(), 0).is_some(), moved, "{relative:?}");
    }
}

fn agy_cache(now: i64, at: i64, used: f64) -> String {
    json!({
        "t": at, "ok": at,
        "groups": [
            {"name": "Gemini Models", "five": {"used": used, "reset": now + 1000}, "seven": {"used": 12.0, "reset": now + 50000}},
            {"name": "Claude and GPT models", "five": {"used": 1.0, "reset": now - 1}},
        ],
    })
    .to_string()
}

#[tokio::test]
async fn antigravity_use_comes_from_what_xu_asked_while_that_is_fresh() {
    // An `agy` that would say otherwise: it is not asked while the answer at hand is new.
    let dir = tempfile::tempdir().unwrap();
    let agy = fake_agy(dir.path(), "0.1");
    let (app, client) = app_with(|config| config.agy = Some(agy)).await;
    let now = app.clock.now();
    put(app.state_dir.path(), ".cache/xu/agy-usage.json", &agy_cache(now, now - 100, 25.0));

    let tools = usage(&app, &client).await;
    assert_eq!(
        tools,
        vec![
            json!({"name": "Gemini", "plan": "Antigravity", "at": now - 100, "failed": false,
                "windows": [{"window": "5h", "used": 25.0, "resets_at": now + 1000}, {"window": "7d", "used": 12.0, "resets_at": now + 50000}]}),
            json!({"name": "Claude·GPT", "plan": "Antigravity", "at": now - 100, "failed": false,
                "windows": [{"window": "5h", "used": 0.0, "resets_at": null}]}),
        ]
    );
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(usage(&app, &client).await[0]["windows"][0]["used"], 25.0);
    assert!(!dir.path().join("asked").exists());
}

/// A stand-in for `agy`: answers `/usage` with this much of every quota left.
fn fake_agy(dir: &Path, remaining: &str) -> std::path::PathBuf {
    let script = dir.join("agy");
    let answer = json!({"status": "SUCCESS", "command": {"data": {"groups": [{"name": "Gemini Models", "buckets": [
        {"window": "5h", "remaining_fraction": remaining.parse::<f64>().unwrap(), "reset_time": "2099-01-01T00:00:00Z"},
        {"window": "weekly", "remaining_fraction": 1.0, "reset_time": null},
        {"window": "monthly", "remaining_fraction": 0.5},
    ]}]}}});
    std::fs::write(&script, format!("#!/bin/sh\necho \"$@\" >> \"$(dirname \"$0\")/asked\"\ncat <<'EOF'\n{answer}\nEOF\n")).unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    script
}

async fn until(app: &TestApp, client: &reqwest::Client, done: impl Fn(&[Value]) -> bool) -> Vec<Value> {
    for _ in 0..100 {
        let tools = usage(app, client).await;
        if done(&tools) {
            return tools;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the answer never came");
}

#[tokio::test]
async fn antigravity_is_asked_itself_when_nothing_fresh_is_at_hand() {
    let dir = tempfile::tempdir().unwrap();
    let agy = fake_agy(dir.path(), "0.25");
    let (app, client) = app_with(|config| config.agy = Some(agy)).await;
    let now = app.clock.now();
    put(app.state_dir.path(), ".cache/xu/agy-usage.json", &agy_cache(now, now - 1000, 25.0));

    // The old answer shows at once, with its age; the new one follows.
    let first = usage(&app, &client).await;
    assert_eq!(first[0]["at"], now - 1000);
    let tools = until(&app, &client, |tools| tools.first().is_some_and(|tool| tool["at"] == now)).await;
    assert_eq!(tools.len(), 1);
    assert_eq!(tools[0]["windows"], json!([{"window": "5h", "used": 75.0, "resets_at": 4_070_908_800_i64}, {"window": "7d", "used": 0.0, "resets_at": null}]));
    assert_eq!(std::fs::read_to_string(dir.path().join("asked")).unwrap().trim(), "-p /usage --output-format json --log-file /dev/null");

    // It is asked once for five minutes, however often the screen asks.
    app.clock.advance(200);
    usage(&app, &client).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(std::fs::read_to_string(dir.path().join("asked")).unwrap().lines().count(), 1);
    app.clock.advance(200);
    until(&app, &client, |tools| tools[0]["at"] == now + 400).await;
    assert_eq!(std::fs::read_to_string(dir.path().join("asked")).unwrap().lines().count(), 2);
}

#[tokio::test]
async fn an_antigravity_that_fails_keeps_the_last_answer_and_says_so() {
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("agy");
    std::fs::write(&script, "#!/bin/sh\necho '{\"status\": \"LOGGED_OUT\"}'\n").unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    let (app, client) = app_with(|config| config.agy = Some(script)).await;
    let now = app.clock.now();
    put(app.state_dir.path(), ".cache/xu/agy-usage.json", &agy_cache(now, now - 1000, 25.0));

    let tools = until(&app, &client, |tools| tools[0]["failed"] == true).await;
    assert_eq!(tools[0]["at"], now - 1000);
    assert_eq!(tools[0]["windows"][0]["used"], 25.0);

    // Without the program there is nothing to ask and nothing has failed.
    let (app, client) = app_with(|_| {}).await;
    let now = app.clock.now();
    put(app.state_dir.path(), ".cache/xu/agy-usage.json", &agy_cache(now, now - 1000, 25.0));
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(usage(&app, &client).await[0]["failed"], false);
}

/// What Claude Code hands its status line command.
fn status_input(now: i64, five: f64) -> Value {
    json!({
        "session_id": "secret-session", "cwd": "/secret/dir", "model": {"display_name": "Opus"},
        "rate_limits": {"five_hour": {"used_percentage": five, "resets_at": now + 3600}, "seven_day": {"used_percentage": 12.0, "resets_at": now + 90000}},
    })
}

#[tokio::test]
async fn claude_use_is_what_labdecks_own_status_line_was_told() {
    let (app, client) = app_with(|_| {}).await;
    let now = app.clock.now();
    assert!(labdeck::usage::record_claude(app.state_dir.path(), &status_input(now, 37.5), now - 20));
    let tools = usage(&app, &client).await;
    assert_eq!(
        tools,
        vec![json!({
            "name": "Claude Code", "plan": "", "at": now - 20, "failed": false,
            "windows": [{"window": "5h", "used": 37.5, "resets_at": now + 3600}, {"window": "7d", "used": 12.0, "resets_at": now + 90000}],
        })]
    );
    // Only the numbers are kept.
    let kept = std::fs::read_to_string(app.state_dir.path().join("claude-usage.json")).unwrap();
    assert!(!kept.contains("secret") && !kept.contains("Opus"), "{kept}");

    // An account without limits (an API key) tells none: what is kept stays.
    assert!(!labdeck::usage::record_claude(app.state_dir.path(), &json!({"model": {"display_name": "Opus"}}), now));
    assert_eq!(usage(&app, &client).await[0]["at"], now - 20);
}

#[tokio::test]
async fn the_newer_of_two_records_of_claude_is_shown() {
    let (app, client) = app_with(|_| {}).await;
    let now = app.clock.now();
    let other = json!({"current": "a", "accounts": {"a": {"plan": "Max", "five_hour": {"pct": 80.0, "resets_at": now + 100, "t": now - 50}}}});
    put(app.state_dir.path(), ".cache/xu/claude-usage.json", &other.to_string());
    labdeck::usage::record_claude(app.state_dir.path(), &status_input(now, 10.0), now - 500);
    assert_eq!(usage(&app, &client).await[0]["windows"][0]["used"], 80.0);
    labdeck::usage::record_claude(app.state_dir.path(), &status_input(now, 11.0), now - 5);
    assert_eq!(usage(&app, &client).await[0]["windows"][0]["used"], 11.0);
}

#[test]
fn the_status_line_command_records_and_passes_the_line_of_another_command_on() {
    use std::io::Write;
    let dir = tempfile::tempdir().unwrap();
    let run = |args: &[&str]| {
        let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_labdeck"))
            .arg("claude-status").arg("--state-dir").arg(dir.path()).args(args)
            .env("HOME", dir.path())
            .stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped())
            .spawn().unwrap();
        child.stdin.take().unwrap().write_all(status_input(1_800_000_000, 42.0).to_string().as_bytes()).unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success());
        String::from_utf8(output.stdout).unwrap()
    };
    assert_eq!(run(&[]).trim(), "Opus · 5h 42% · 7d 12%");
    let kept: Value = serde_json::from_str(&std::fs::read_to_string(dir.path().join("claude-usage.json")).unwrap()).unwrap();
    assert_eq!(kept["five_hour"]["used"], 42.0);
    // A status line the user already had still gets the same input and keeps its place.
    assert_eq!(run(&["--", "sh", "-c", "grep -c secret-session; echo mine"]), "1\nmine\n");
}
