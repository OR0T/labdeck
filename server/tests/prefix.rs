//! tmux's own prefix keys, pressed in labdeck.

mod common;

use common::tmux::TestTmux;
use common::{spawn_app_with, TestApp};
use serde_json::{json, Value};

async fn app_on(tmux: &TestTmux) -> (TestApp, reqwest::Client) {
    let socket = tmux.socket.clone();
    let app = spawn_app_with(|config| config.tmux_socket = Some(socket)).await;
    let client = app.login().await;
    (app, client)
}

fn panes(tmux: &TestTmux, target: &str) -> Vec<String> {
    tmux.run(&["list-panes", "-t", target, "-F", "#{pane_id}"]).lines().map(str::to_string).collect()
}

fn active(tmux: &TestTmux, target: &str) -> String {
    tmux.run(&["display-message", "-p", "-t", target, "#{pane_id}"]).trim().to_string()
}

async fn press(app: &TestApp, client: &reqwest::Client, pane: &str, body: Value) -> Value {
    let origin = format!("http://127.0.0.1:{}", app.port);
    let response = client.post(app.url(&format!("/api/panes/{}/prefix", pane.replace('%', "%25")))).header("origin", origin).json(&body).send().await.unwrap();
    assert_eq!(response.status(), 200, "{}", response.text().await.unwrap());
    response.json().await.unwrap()
}

#[tokio::test]
async fn the_prefix_keys_are_tmuxs_own() {
    let tmux = TestTmux::start();
    tmux.run(&["new-session", "-d", "-s", "a"]);
    let (app, client) = app_on(&tmux).await;
    assert_eq!(app.client.get(app.url("/api/tmux/prefix")).send().await.unwrap().status(), 401);
    let keys: Value = client.get(app.url("/api/tmux/prefix")).send().await.unwrap().json().await.unwrap();
    assert_eq!(keys, json!({"keys": ["C-b"]}));

    tmux.run(&["set-option", "-g", "prefix2", "C-a"]);
    let keys: Value = client.get(app.url("/api/tmux/prefix")).send().await.unwrap().json().await.unwrap();
    assert_eq!(keys, json!({"keys": ["C-b", "C-a"]}));
}

#[tokio::test]
async fn a_bound_key_runs_on_the_pane_it_was_pressed_in() {
    let tmux = TestTmux::start();
    tmux.run(&["new-session", "-d", "-s", "a", "-x", "100", "-y", "30"]);
    tmux.run(&["split-window", "-t", "a"]);
    // Another session that was used later: the command must not land there.
    tmux.run(&["new-session", "-d", "-s", "b"]);
    let (app, client) = app_on(&tmux).await;
    let first = panes(&tmux, "a")[0].clone();
    assert_ne!(active(&tmux, "a"), first);

    let done = press(&app, &client, &first, json!({"key": "%"})).await;
    assert_eq!(done, json!({"did": "ran", "command": "split-window -h", "repeat": false}));
    let now = panes(&tmux, "a");
    assert_eq!(now.len(), 3);
    assert_eq!(panes(&tmux, "b").len(), 1);
    // The new pane is beside the one the key was pressed in, and is tmux's active pane.
    let placed = tmux.run(&["list-panes", "-t", "a", "-F", "#{pane_id} #{pane_top} #{pane_active}"]);
    let top_of = |id: &str| placed.lines().find(|line| line.starts_with(&format!("{id} "))).unwrap().split(' ').nth(1).unwrap().to_string();
    let new = now.iter().find(|id| placed.contains(&format!("{id} {} 1", top_of(&first)))).expect("a new active pane beside the first");
    assert_ne!(new, &first);

    // A key with a name, repeatable: tmux says so.
    let done = press(&app, &client, &first, json!({"key": "C-Down"})).await;
    assert_eq!(done["did"], "ran");
    assert_eq!(done["repeat"], true);

    // The user's own binding, of two commands.
    tmux.run(&["bind-key", "-T", "prefix", "T", "set-option", "-w", "@one", "1", "\\;", "set-option", "-w", "@two", "2"]);
    assert_eq!(press(&app, &client, &first, json!({"key": "T"})).await["did"], "ran");
    assert_eq!(tmux.run(&["show-options", "-wv", "-t", "a", "@two"]).trim(), "2");
    assert_eq!(tmux.run(&["show-options", "-wv", "-t", "a", "@one"]).trim(), "1");
}

#[tokio::test]
async fn keys_that_need_a_screen_of_tmux_are_told_apart() {
    let tmux = TestTmux::start();
    tmux.run(&["new-session", "-d", "-s", "a"]);
    tmux.run(&["split-window", "-t", "a"]);
    let (app, client) = app_on(&tmux).await;
    let pane = panes(&tmux, "a")[0].clone();

    assert_eq!(press(&app, &client, &pane, json!({"key": "q"})).await["did"], "panes");
    assert_eq!(press(&app, &client, &pane, json!({"key": "d"})).await["did"], "leave");
    assert_eq!(press(&app, &client, &pane, json!({"key": "w"})).await["did"], "leave");
    assert_eq!(press(&app, &client, &pane, json!({"key": "["})).await, json!({"did": "unsupported", "command": "copy-mode", "repeat": false}));
    assert_eq!(press(&app, &client, &pane, json!({"key": ","})).await["did"], "unsupported");
    assert_eq!(press(&app, &client, &pane, json!({"key": "F9"})).await, json!({"did": "unbound", "command": "", "repeat": false}));
    // A key told with its backslash in the table.
    assert_eq!(press(&app, &client, &pane, json!({"key": "\""})).await["did"], "ran");
    assert_eq!(panes(&tmux, "a").len(), 3);

    // Closing asks first, and nothing is closed until the answer.
    let asked = press(&app, &client, &pane, json!({"key": "x"})).await;
    assert_eq!(asked, json!({"did": "confirm", "command": "kill-pane", "repeat": false}));
    assert_eq!(panes(&tmux, "a").len(), 3);
    let done = press(&app, &client, &pane, json!({"key": "x", "confirmed": true})).await;
    assert_eq!(done["did"], "ran");
    let left = panes(&tmux, "a");
    assert_eq!(left.len(), 2);
    assert!(!left.contains(&pane));
}

#[tokio::test]
async fn a_pane_is_picked_and_a_gone_one_is_not_found() {
    let tmux = TestTmux::start();
    tmux.run(&["new-session", "-d", "-s", "a"]);
    tmux.run(&["split-window", "-t", "a"]);
    let (app, client) = app_on(&tmux).await;
    let first = panes(&tmux, "a")[0].clone();
    let origin = format!("http://127.0.0.1:{}", app.port);
    let select = |pane: &str| client.post(app.url(&format!("/api/panes/{}/select", pane.replace('%', "%25")))).header("origin", &origin).send();

    assert_eq!(select(&first).await.unwrap().status(), 204);
    assert_eq!(active(&tmux, "a"), first);
    assert_eq!(select("%999").await.unwrap().status(), 404);
    let gone = client.post(app.url("/api/panes/%25999/prefix")).header("origin", &origin).json(&json!({"key": "c"})).send().await.unwrap();
    assert_eq!(gone.status(), 404);
    // Signed out: nothing.
    let out = app.client.post(app.url(&format!("/api/panes/{}/prefix", first.replace('%', "%25")))).header("origin", &origin).json(&json!({"key": "c"})).send().await.unwrap();
    assert!(out.status() == 401 || out.status() == 403);
}

#[tokio::test]
async fn the_line_between_two_panes_is_moved_by_giving_one_a_size() {
    let tmux = TestTmux::start();
    tmux.run(&["new-session", "-d", "-s", "a", "-x", "100", "-y", "30"]);
    tmux.run(&["split-window", "-h", "-t", "a"]);
    let (app, client) = app_on(&tmux).await;
    let first = panes(&tmux, "a")[0].clone();
    let origin = format!("http://127.0.0.1:{}", app.port);
    let size = |pane: &str, body: Value| client.post(app.url(&format!("/api/panes/{}/size", pane.replace('%', "%25")))).header("origin", &origin).json(&body).send();
    let width = || tmux.run(&["display-message", "-p", "-t", &first, "#{pane_width}"]).trim().to_string();

    assert_eq!(size(&first, json!({"width": 30})).await.unwrap().status(), 204);
    assert_eq!(width(), "30");
    // The window stays as wide as it was: the other pane took the rest.
    assert_eq!(tmux.run(&["display-message", "-p", "-t", "a", "#{window_width}"]).trim(), "100");

    // A size that is none, or both at once, is refused; a pane that is gone is not found.
    for body in [json!({}), json!({"width": 0}), json!({"width": 30, "height": 10}), json!({"width": 100000})] {
        assert_eq!(size(&first, body).await.unwrap().status(), 400);
    }
    assert_eq!(width(), "30");
    assert_eq!(size("%999", json!({"height": 5})).await.unwrap().status(), 404);
}

/// tmux prints a command that was bound in braces with them, and with its own quotes.
#[tokio::test]
async fn a_command_in_braces_runs_after_a_yes() {
    let tmux = TestTmux::start();
    let conf = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(conf.path(), "bind V confirm-before -p 'sure?' { set-option -g @one 'a  b' ; set-option -g @two 2 }\n").unwrap();
    tmux.run(&["source-file", conf.path().to_str().unwrap()]);
    let (app, client) = app_on(&tmux).await;
    let pane = panes(&tmux, "base")[0].clone();
    assert_eq!(press(&app, &client, &pane, json!({"key": "V"})).await["did"], "confirm");
    assert_eq!(press(&app, &client, &pane, json!({"key": "V", "confirmed": true})).await["did"], "ran");
    assert_eq!(tmux.run(&["show-options", "-gv", "@one"]), "a  b");
    assert_eq!(tmux.run(&["show-options", "-gv", "@two"]), "2");
}
