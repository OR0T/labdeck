mod common;
use std::time::Duration;

use common::tmux::TestTmux;
use common::{spawn_app_with, TestApp, Ws};
use futures_util::StreamExt;
use labdeck::tmux::ids::PaneId;
use labdeck::tmux::{ops, Tmux};
use serde_json::{json, Value};
use tokio_tungstenite::tungstenite::Message;

async fn app_on(tmux: &TestTmux) -> (TestApp, reqwest::Client) {
    let socket = tmux.socket.clone();
    let app = spawn_app_with(|config| config.tmux_socket = Some(socket)).await;
    let client = app.login().await;
    (app, client)
}

async fn snapshot(app: &TestApp, client: &reqwest::Client) -> Value {
    let response = client.get(app.url("/api/tmux")).send().await.unwrap();
    assert_eq!(response.status(), 200);
    response.json().await.unwrap()
}

fn session<'a>(snapshot: &'a Value, name: &str) -> &'a Value {
    snapshot["sessions"].as_array().unwrap().iter().find(|s| s["name"] == name).unwrap_or_else(|| panic!("no session {name} in {snapshot}"))
}

async fn next_frame(ws: &mut Ws, wait: Duration) -> Option<Value> {
    loop {
        match tokio::time::timeout(wait, ws.next()).await {
            Err(_) => return None,
            Ok(Some(Ok(Message::Text(text)))) => return Some(serde_json::from_str(&text).unwrap()),
            Ok(Some(Ok(_))) => continue,
            Ok(other) => panic!("socket ended: {other:?}"),
        }
    }
}

#[tokio::test]
async fn snapshot_needs_login() {
    let tmux = TestTmux::start();
    let (app, _) = app_on(&tmux).await;
    assert_eq!(app.client.get(app.url("/api/tmux")).send().await.unwrap().status(), 401);
}

// These fixtures start outside labdeck. The first snapshot needs an actual shell,
// not the child tmux just forked. The echoed command must not match the marker.
fn shell_ready(tmux: &TestTmux, target: &str) {
    tmux.run(&["send-keys", "-t", target, "echo SESSION-REA''DY", "Enter"]);
    tmux.wait_for(target, "SESSION-READY");
}

#[tokio::test]
async fn snapshot_lists_sessions_windows_panes() {
    let tmux = TestTmux::start();
    tmux.run(&["new-session", "-d", "-s", "a", "-n", "first", "-x", "80", "-y", "24", "-c", "/tmp"]);
    tmux.run(&["new-window", "-d", "-t", "a:", "-n", "second"]);
    tmux.run(&["split-window", "-d", "-t", "a:second"]);
    tmux.run(&["new-session", "-d", "-s", "b"]);
    shell_ready(&tmux, "a:first");
    let (app, client) = app_on(&tmux).await;
    let snap = snapshot(&app, &client).await;
    assert_eq!(snap["sessions"].as_array().unwrap().len(), 3);
    let a = session(&snap, "a");
    assert!(a["id"].as_str().unwrap().starts_with('$'));
    assert!(a["activity"].as_i64().unwrap() > 1_600_000_000);
    let windows = a["windows"].as_array().unwrap();
    assert_eq!(windows.len(), 2);
    assert_eq!(windows[0]["name"], "first");
    assert_eq!(windows[0]["index"], 0);
    assert_eq!(windows[0]["active"], true);
    assert_eq!(windows[1]["name"], "second");
    assert_eq!(windows[1]["active"], false);
    assert!(windows[1]["id"].as_str().unwrap().starts_with('@'));
    let panes = windows[1]["panes"].as_array().unwrap();
    assert_eq!(panes.len(), 2);
    assert_eq!(panes.iter().filter(|p| p["active"] == true).count(), 1);
    let pane = &windows[0]["panes"][0];
    assert!(pane["id"].as_str().unwrap().starts_with('%'));
    assert_eq!(pane["command"], "sh");
    assert_eq!(pane["path"], "/tmp");
    assert_eq!(pane["width"], 80);
    // Where the pane sits in its window, for drawing a split window as tmux lays it out.
    assert_eq!((&pane["left"], &pane["top"]), (&json!(0), &json!(0)));
    assert_eq!((&windows[0]["width"], &windows[0]["height"], &windows[0]["zoomed"]), (&json!(80), &json!(24), &json!(false)));
    assert_eq!(pane["dead"], false);
    assert_eq!(pane["agent"], Value::Null);
    assert!(pane.get("pid").is_none(), "process ids stay inside the server");
}

#[tokio::test]
async fn snapshot_is_empty_when_no_server_runs() {
    let tmux = TestTmux::unstarted();
    let (app, client) = app_on(&tmux).await;
    assert_eq!(snapshot(&app, &client).await, json!({"sessions": []}));
}

#[tokio::test]
async fn names_with_spaces_and_unicode_and_paths_with_tabs_survive() {
    let tmux = TestTmux::start();
    let dir = tempfile::tempdir().unwrap();
    let odd = dir.path().join("dir 한\tx");
    std::fs::create_dir(&odd).unwrap();
    tmux.run(&["new-session", "-d", "-s", "한글 a b", "-c", odd.to_str().unwrap()]);
    shell_ready(&tmux, "한글 a b:");
    let (app, client) = app_on(&tmux).await;
    let snap = snapshot(&app, &client).await;
    let s = session(&snap, "한글 a b");
    assert_eq!(s["windows"][0]["panes"][0]["path"], odd.to_str().unwrap());
}

/// The folder of a session's shell. tmux knows none in the moment the shell is being started.
async fn folder_of(app: &TestApp, client: &reqwest::Client, name: &str) -> String {
    for _ in 0..50 {
        let snap = snapshot(app, client).await;
        let path = session(&snap, name)["windows"][0]["panes"][0]["path"].as_str().unwrap().to_string();
        if !path.is_empty() {
            return path;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    String::new()
}

#[tokio::test]
async fn a_new_window_can_immediately_supply_the_next_windows_directory() {
    let server = TestTmux::start();
    let tmux = Tmux { bin: common::tmux_bin(), socket: Some(server.socket.clone()) };
    let temp = tempfile::tempdir().unwrap();
    let folder = temp.path().join("새 작업 #1");
    std::fs::create_dir(&folder).unwrap();
    let folder = folder.canonicalize().unwrap();
    let dir = folder.to_str().unwrap();
    let id = ops::new_session(&tmux, "work", dir).await.unwrap();
    // Read the directory in the first call after creation, with no retry.
    let cwd = |target: &str| server.run(&["display-message", "-p", "-t", target, "#{pane_current_path}"]);
    let mut actual = cwd(&format!("{id}:"));
    assert_eq!(actual, dir);
    for _ in 0..4 {
        let window = ops::new_window(&tmux, &id, Some(&actual)).await.unwrap();
        actual = cwd(window.as_str());
        assert_eq!(actual, dir);
    }
}

#[tokio::test]
async fn a_renewed_workspace_terminal_keeps_its_folder() {
    use labdeck::workspaces::shell;
    let server = TestTmux::start();
    let tmux = Tmux { bin: common::tmux_bin(), socket: Some(server.socket.clone()) };
    let temp = tempfile::tempdir().unwrap();
    let folder = temp.path().canonicalize().unwrap();
    let dir = folder.to_str().unwrap();
    let id = server.run(&["display-message", "-p", "-t", "base:", "#{session_id}"]).parse().unwrap();
    let (pane, _) = shell::new_window(&tmux, &id, "terminal", dir, "").await.unwrap();
    assert_eq!(ops::pane_path(&tmux, &pane).await.unwrap(), dir);
    shell::renew(&tmux, &pane, "terminal", "").await.unwrap();
    assert_eq!(ops::pane_path(&tmux, &pane).await.unwrap(), dir);
}

#[tokio::test]
async fn empty_start_folder_uses_the_servers_configured_home() {
    let tmux = TestTmux::start();
    let (app, client) = app_on(&tmux).await;
    let url = app.url("/api/tmux/sessions");
    let first = json!({"name": "study", "path": ""});
    assert_eq!(app.client.post(&url).json(&first).send().await.unwrap().status(), 401);
    assert_eq!(client.post(&url).json(&first).send().await.unwrap().status(), 201);
    assert_eq!(folder_of(&app, &client, "study").await, app.state.config.home.to_str().unwrap());
}

#[tokio::test]
async fn create_session_validates_name_and_path() {
    let tmux = TestTmux::start();
    let (app, client) = app_on(&tmux).await;
    for (name, path) in [("", "/tmp"), ("a.b", "/tmp"), ("a:b", "/tmp"), ("ok", "/no/such/dir"), ("ok", "relative")] {
        let r = client.post(app.url("/api/tmux/sessions")).json(&json!({"name": name, "path": path})).send().await.unwrap();
        assert_eq!(r.status(), 400, "{name:?} {path:?}");
    }
    let r = client.post(app.url("/api/tmux/sessions")).json(&json!({"name": "work 1", "path": "/tmp"})).send().await.unwrap();
    assert_eq!(r.status(), 201);
    let body: Value = r.json().await.unwrap();
    let snap = snapshot(&app, &client).await;
    let s = session(&snap, "work 1");
    assert_eq!(s["id"], body["id"]);
    assert_eq!(folder_of(&app, &client, "work 1").await, "/tmp");
    let duplicate = client.post(app.url("/api/tmux/sessions")).json(&json!({"name": "work 1", "path": "/tmp"})).send().await.unwrap();
    assert_eq!(duplicate.status(), 409);
}

#[tokio::test]
async fn window_can_be_created_renamed_and_closed() {
    let tmux = TestTmux::start();
    tmux.run(&["new-session", "-d", "-s", "a", "-c", "/usr"]);
    let (app, client) = app_on(&tmux).await;
    let snap = snapshot(&app, &client).await;
    let a = session(&snap, "a");
    let sid = a["id"].as_str().unwrap().to_string();
    let pane = a["windows"][0]["panes"][0]["id"].as_str().unwrap().to_string();

    let r = client.post(app.url(&format!("/api/tmux/sessions/{sid}/windows"))).json(&json!({"from_pane": pane})).send().await.unwrap();
    assert_eq!(r.status(), 201);
    let wid = r.json::<Value>().await.unwrap()["id"].as_str().unwrap().to_string();
    let mut path = Value::Null;
    // tmux knows the folder of a new pane only once its shell runs.
    for _ in 0..100 {
        let snap = snapshot(&app, &client).await;
        let windows = session(&snap, "a")["windows"].as_array().unwrap().clone();
        assert_eq!(windows.len(), 2);
        path = windows.iter().find(|w| w["id"] == wid.as_str()).unwrap()["panes"][0]["path"].clone();
        if path != "" {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert_eq!(path, "/usr");

    let r = client.patch(app.url(&format!("/api/tmux/windows/{wid}"))).json(&json!({"name": "-빌드 2"})).send().await.unwrap();
    assert_eq!(r.status(), 204);
    let snap = snapshot(&app, &client).await;
    assert!(session(&snap, "a")["windows"].as_array().unwrap().iter().any(|w| w["name"] == "-빌드 2"));
    let r = client.patch(app.url(&format!("/api/tmux/windows/{wid}"))).json(&json!({"name": ""})).send().await.unwrap();
    assert_eq!(r.status(), 400);

    let r = client.delete(app.url(&format!("/api/tmux/windows/{wid}"))).send().await.unwrap();
    assert_eq!(r.status(), 204);
    let snap = snapshot(&app, &client).await;
    assert_eq!(session(&snap, "a")["windows"].as_array().unwrap().len(), 1);
    let again = client.delete(app.url(&format!("/api/tmux/windows/{wid}"))).send().await.unwrap();
    assert_eq!(again.status(), 404);
}

/// Claude Code draws no pictures inside tmux unless it is told to: tmux cannot say what
/// terminal labdeck's page is. The sessions and windows labdeck makes tell it.
#[tokio::test]
async fn sessions_and_windows_labdeck_makes_let_claude_code_draw_pictures() {
    let tmux = TestTmux::start();
    let control = Tmux { bin: common::tmux_bin(), socket: Some(tmux.socket.clone()) };
    let session = ops::new_session(&control, "pictures", "/tmp").await.unwrap();
    let window = ops::new_window(&control, &session, None).await.unwrap();
    // tmux before 3.2 takes no -e for a new session, which is then made without it.
    let session_takes_it = tmux.try_run(&["new-session", "-d", "-e", "A=1", "-s", "probe"]).is_ok();
    let first = session_takes_it.then(|| format!("{session}:0"));
    for target in first.into_iter().chain([window.to_string()]) {
        tmux.run(&["send-keys", "-t", &target, "echo FORCE=${CLAUDE_CODE_FORCE_TERMINAL_IMAGES}=", "Enter"]);
        tmux.wait_for(&target, "FORCE=1=");
    }
    // A pane labdeck did not make has none.
    tmux.run(&["send-keys", "-t", "base:", "echo FORCE=${CLAUDE_CODE_FORCE_TERMINAL_IMAGES}=", "Enter"]);
    tmux.wait_for("base:", "FORCE==");
    // A window labdeck opens in a session it did not make gets it too.
    let base = tmux.run(&["display-message", "-p", "-t", "base:", "#{session_id}"]).parse().unwrap();
    let window = ops::new_window(&control, &base, None).await.unwrap();
    tmux.run(&["send-keys", "-t", window.as_str(), "echo FORCE=${CLAUDE_CODE_FORCE_TERMINAL_IMAGES}=", "Enter"]);
    tmux.wait_for(window.as_str(), "FORCE=1=");
}

#[tokio::test]
async fn session_can_be_renamed() {
    let tmux = TestTmux::start();
    tmux.run(&["new-session", "-d", "-s", "a"]);
    let (app, client) = app_on(&tmux).await;
    let snap = snapshot(&app, &client).await;
    let sid = session(&snap, "a")["id"].as_str().unwrap().to_string();
    let rename = |name: &str| client.patch(app.url(&format!("/api/tmux/sessions/{sid}"))).json(&json!({"name": name})).send();
    // What tmux would read as a format, an option or the end of the command is only a name.
    for name in ["-빌드 2", "#S;", "b"] {
        assert_eq!(rename(name).await.unwrap().status(), 204, "{name}");
        assert_eq!(session(&snapshot(&app, &client).await, name)["id"], sid.as_str());
    }
    for name in ["", "a.b", "a:b"] {
        assert_eq!(rename(name).await.unwrap().status(), 400, "{name}");
    }
    assert_eq!(rename("base").await.unwrap().status(), 409);
    assert_eq!(rename("b").await.unwrap().status(), 204);
    assert_eq!(session(&snapshot(&app, &client).await, "b")["id"], sid.as_str());
}

#[tokio::test]
async fn session_can_be_deleted() {
    let tmux = TestTmux::start();
    tmux.run(&["new-session", "-d", "-s", "gone"]);
    let (app, client) = app_on(&tmux).await;
    let snap = snapshot(&app, &client).await;
    let sid = session(&snap, "gone")["id"].as_str().unwrap().to_string();
    let r = client.delete(app.url(&format!("/api/tmux/sessions/{sid}"))).send().await.unwrap();
    assert_eq!(r.status(), 204);
    let snap = snapshot(&app, &client).await;
    assert!(snap["sessions"].as_array().unwrap().iter().all(|s| s["name"] != "gone"));
}

#[tokio::test]
async fn malformed_ids_are_400() {
    let tmux = TestTmux::start();
    let (app, client) = app_on(&tmux).await;
    for path in ["/api/tmux/windows/@1;kill-server", "/api/tmux/windows/1", "/api/tmux/windows/%251", "/api/tmux/sessions/base", "/api/tmux/sessions/$1%20-a"] {
        let r = client.delete(app.url(path)).send().await.unwrap();
        assert_eq!(r.status(), 400, "{path}");
    }
    let r = client.post(app.url("/api/tmux/sessions/$0/windows")).json(&json!({"from_pane": "0; kill-server"})).send().await.unwrap();
    assert_eq!(r.status(), 400);
    assert!(tmux.alive());
}

#[tokio::test]
async fn events_socket_pushes_snapshot_on_change() {
    let tmux = TestTmux::start();
    let (app, _client) = app_on(&tmux).await;
    let mut ws = app.ws("/ws/events").await;
    let first = next_frame(&mut ws, Duration::from_secs(2)).await.expect("snapshot right after connecting");
    assert_eq!(first["type"], "tmux");
    assert_eq!(first["snapshot"]["sessions"][0]["name"], "base");
    let extra = next_frame(&mut ws, Duration::from_secs(5)).await;
    assert!(extra.is_none(), "nothing changed, so nothing is sent: first {first} then {extra:?}");
    tmux.run(&["new-window", "-d", "-t", "base:", "-n", "added"]);
    let second = next_frame(&mut ws, Duration::from_secs(3)).await.expect("snapshot after a change");
    assert_eq!(second["snapshot"]["sessions"][0]["windows"].as_array().unwrap().len(), 2);
}

#[tokio::test]
async fn change_made_through_the_api_is_pushed_at_once() {
    let tmux = TestTmux::start();
    let (app, client) = app_on(&tmux).await;
    let mut ws = app.ws("/ws/events").await;
    next_frame(&mut ws, Duration::from_secs(2)).await.unwrap();
    client.post(app.url("/api/tmux/sessions")).json(&json!({"name": "fresh", "path": "/tmp"})).send().await.unwrap();
    let pushed = next_frame(&mut ws, Duration::from_millis(700)).await.expect("pushed without waiting for the next poll");
    assert!(pushed["snapshot"]["sessions"].as_array().unwrap().iter().any(|s| s["name"] == "fresh"));
}

#[tokio::test]
async fn events_socket_needs_login_and_own_origin() {
    let tmux = TestTmux::start();
    let (app, _client) = app_on(&tmux).await;
    let anonymous = tokio_tungstenite::connect_async(app.ws_request("/ws/events", None)).await;
    assert!(format!("{anonymous:?}").contains("401"), "{anonymous:?}");
    let cookie = app.session().await;
    let mut request = app.ws_request("/ws/events", Some(&cookie));
    request.headers_mut().insert("origin", "http://evil.example".parse().unwrap());
    let foreign = tokio_tungstenite::connect_async(request).await;
    assert!(format!("{foreign:?}").contains("403"), "{foreign:?}");
}

#[tokio::test]
async fn paste_delivers_multiline_text_as_one_paste() {
    let tmux = TestTmux::start();
    tmux.run(&["new-session", "-d", "-s", "p", "-x", "80", "-y", "24", "cat"]);
    let pane: PaneId = tmux.run(&["display-message", "-p", "-t", "p:", "#{pane_id}"]).parse().unwrap();
    let runner = Tmux { bin: common::tmux_bin(), socket: Some(tmux.socket.clone()) };
    ops::paste(&runner, &pane, "a\nb한글 $HOME `x`").await.unwrap();
    ops::send_key(&runner, &pane, "Enter").await.unwrap();
    tmux.wait_for(pane.as_str(), "b한글 $HOME `x`");
    let screen = tmux.screen(pane.as_str());
    assert!(screen.lines().any(|l| l == "a"), "{screen}");
    assert!(tmux.run(&["list-buffers"]).is_empty(), "the paste buffer is removed afterwards");
}

#[tokio::test]
async fn what_tmux_just_copied_is_told_and_what_is_old_is_not() {
    let tmux = TestTmux::start();
    let (app, client) = app_on(&tmux).await;
    let copied = || async { client.get(app.url("/api/tmux/copied")).send().await.unwrap().json::<Value>().await.unwrap() };
    // Nothing was copied.
    assert_eq!(copied().await, json!({"text": null}));
    tmux.run(&["set-buffer", "첫 줄\nsecond line"]);
    assert_eq!(copied().await, json!({"text": "첫 줄\nsecond line"}));
    // The newest one counts.
    tmux.run(&["set-buffer", "newer"]);
    assert_eq!(copied().await, json!({"text": "newer"}));
    // A while later it is no longer what was "just" copied.
    tokio::time::sleep(Duration::from_secs(6)).await;
    assert_eq!(copied().await, json!({"text": null}));
    assert_eq!(app.client.get(app.url("/api/tmux/copied")).send().await.unwrap().status(), 401);
}

#[tokio::test]
async fn a_change_first_seen_by_a_page_that_connects_reaches_the_others() {
    let tmux = TestTmux::start();
    let (app, _client) = app_on(&tmux).await;
    let mut first = app.ws("/ws/events").await;
    next_frame(&mut first, Duration::from_secs(2)).await.unwrap();
    // Several times: once in a while labdeck's own look comes in between.
    for n in 0..3 {
        tokio::time::sleep(Duration::from_millis(700)).await;
        let name = format!("added-{n}");
        tmux.run(&["new-window", "-d", "-t", "base:", "-n", &name, "/bin/sh"]);
        let mut second = app.ws("/ws/events").await;
        next_frame(&mut second, Duration::from_secs(2)).await.unwrap();
        let pushed = next_frame(&mut first, Duration::from_secs(5)).await.expect("the page that was there already is told as well");
        assert!(pushed["snapshot"]["sessions"][0]["windows"].as_array().unwrap().iter().any(|w| w["name"] == name.as_str()));
        while next_frame(&mut first, Duration::from_millis(2500)).await.is_some() {}
    }
}

/// tmux takes `#` in a name or a folder for a format, and `;` at the end of a word for the end of the command.
#[tokio::test]
async fn names_and_folders_are_taken_as_they_are_written() {
    let tmux = TestTmux::start();
    let (app, client) = app_on(&tmux).await;
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().canonicalize().unwrap().join("a#Sb");
    std::fs::create_dir(&folder).unwrap();
    let folder = folder.to_str().unwrap();
    let r = client.post(app.url("/api/tmux/sessions")).json(&json!({"name": "c#S", "path": folder})).send().await.unwrap();
    assert_eq!(r.status(), 201);
    let id = r.json::<Value>().await.unwrap()["id"].as_str().unwrap().to_string();
    let r = client.post(app.url("/api/tmux/sessions")).json(&json!({"name": "end;", "path": "/tmp"})).send().await.unwrap();
    assert_eq!(r.status(), 201);
    let names = tmux.run(&["list-sessions", "-F", "#{session_name}"]);
    assert!(names.lines().any(|name| name == "c#S") && names.lines().any(|name| name == "end;"), "{names}");
    let shown = |target: String| tmux.run(&["display-message", "-p", "-t", &target, "#{pane_current_path}"]);
    let at = std::time::Instant::now();
    while shown(format!("{id}:")).is_empty() && at.elapsed() < Duration::from_secs(5) {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(shown(format!("{id}:")), folder);

    let pane = tmux.run(&["display-message", "-p", "-t", &format!("{id}:"), "#{pane_id}"]);
    let r = client.post(app.url(&format!("/api/tmux/sessions/{id}/windows"))).json(&json!({"from_pane": pane})).send().await.unwrap();
    let window = r.json::<Value>().await.unwrap()["id"].as_str().unwrap().to_string();
    let at = std::time::Instant::now();
    while shown(window.clone()).is_empty() && at.elapsed() < Duration::from_secs(5) {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(shown(window.clone()), folder);
    for name in ["#S", "make;"] {
        client.patch(app.url(&format!("/api/tmux/windows/{window}"))).json(&json!({"name": name})).send().await.unwrap();
        assert_eq!(tmux.run(&["display-message", "-p", "-t", &window, "#{window_name}"]), name);
    }
}

#[tokio::test]
async fn names_on_a_panes_screen_are_told_apart_from_files() {
    let tmux = TestTmux::start();
    let (app, client) = app_on(&tmux).await;
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().canonicalize().unwrap();
    std::fs::create_dir(folder.join("그림")).unwrap();
    std::fs::write(folder.join("그림/a.png"), "12345").unwrap();
    let pane = tmux.run(&["new-session", "-d", "-P", "-F", "#{pane_id}", "-s", "named", "-c", folder.to_str().unwrap()]);
    let whole = folder.join("그림/a.png");
    let whole = whole.to_str().unwrap();
    let names = json!({"names": ["그림/a.png", "./그림/../그림/a.png", whole, "그림", "none.png", "~/none.png", ""]});
    let address = app.url(&format!("/api/panes/{}/files", pane.replace('%', "%25")));
    let at = std::time::Instant::now();
    let found = loop {
        let found: Value = client.post(&address).json(&names).send().await.unwrap().json().await.unwrap();
        if found.as_array().unwrap().len() == 3 || at.elapsed() > Duration::from_secs(5) {
            break found;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    let found = found.as_array().unwrap();
    assert_eq!(found.iter().map(|file| file["name"].as_str().unwrap()).collect::<Vec<_>>(), ["그림/a.png", "./그림/../그림/a.png", whole]);
    assert!(found.iter().all(|file| file["path"] == whole && file["size"] == 5 && file["modified"].as_u64().unwrap() > 1_600_000_000_000));
    assert_eq!(app.client.post(&address).json(&names).send().await.unwrap().status(), 401);
}
