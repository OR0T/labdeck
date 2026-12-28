mod common;
use std::path::Path as FsPath;

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};

use axum::extract::{Path, Query};
use axum::routing::get;
use axum::{Json, Router};
use common::{spawn_app, TestApp};
use serde_json::{json, Value};

fn me() -> u32 {
    unsafe { libc::getuid() }
}

fn put(dir: &FsPath, name: &str, text: &str) {
    let path = dir.join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// A program in the made-up /proc holding the sockets with these inodes.
fn program(proc_dir: &FsPath, pid: u32, comm: &str, uid: u32, inodes: &[u64]) {
    put(proc_dir, &format!("{pid}/stat"), &format!("{pid} ({comm}) S 1 {pid} {pid} 0 -1 0 0 0 0 0 0 0 0 0 20 0 1 0 100 1000000 10 0 0\n"));
    put(proc_dir, &format!("{pid}/status"), &format!("Name:\t{comm}\nUid:\t{uid}\t{uid}\t{uid}\t{uid}\n"));
    std::fs::create_dir_all(proc_dir.join(format!("{pid}/fd"))).unwrap();
    for (n, inode) in inodes.iter().enumerate() {
        std::os::unix::fs::symlink(format!("socket:[{inode}]"), proc_dir.join(format!("{pid}/fd/{}", n + 3))).unwrap();
    }
    std::os::unix::fs::symlink("/dev/null", proc_dir.join(format!("{pid}/fd/0"))).unwrap();
}

/// One line of /proc/net/tcp.
fn socket(address: &str, port: u16, state: &str, uid: u32, inode: u64) -> String {
    format!("   0: {address}:{port:04X} 00000000:0000 {state} 00000000:00000000 00:00000000 00000000  {uid}        0 {inode} 1 0000000000000000 100 0 0 10 0\n")
}

fn sockets(proc_dir: &FsPath, lines: &[String]) {
    let head = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n";
    put(proc_dir, "net/tcp", &format!("{head}{}", lines.concat()));
}

const LOOPBACK: &str = "0100007F";

/// A port on which nothing listens.
async fn dead_port() -> u16 {
    tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap().local_addr().unwrap().port()
}

/// A stand-in for a review server; returns its port.
async fn serve(router: Router) -> u16 {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    port
}

async fn reviews(app: &TestApp, client: &reqwest::Client) -> Value {
    let response = client.get(app.url("/api/reviews")).send().await.unwrap();
    assert_eq!(response.status(), 200);
    response.json().await.unwrap()
}

#[tokio::test]
async fn reviews_need_sign_in() {
    let app = spawn_app().await;
    assert_eq!(app.client.get(app.url("/api/reviews")).send().await.unwrap().status(), 401);
}

#[tokio::test]
async fn lists_papers_and_pages_with_their_open_comments() {
    let paper = serve(Router::new().route(
        "/paper",
        get(|| async {
            Json(json!({"main_file": "main.tex", "watch_dir": "/work/논문/fusion cell", "compiling": true,
                        "comments": {"open": 3, "resolved": 9, "archived": 0, "stale": 1}, "sections": []}))
        }),
    ))
    .await;
    // Reading /state makes html-mcp-web check layouts, so it is read rarely; the counts
    // come from the comment lists, which only read.
    static STATE_READS: AtomicUsize = AtomicUsize::new(0);
    let pages = serve(
        Router::new()
            .route(
                "/state",
                get(|| async {
                    STATE_READS.fetch_add(1, Ordering::SeqCst);
                    Json(json!({"project_dir": "/work/talks", "port": 1, "artifacts": {
                        "my slides": {"layout": "slides", "main_file": "slides.html", "comment_counts": {"open": 99, "resolved": 1, "reference": 0}, "build_error": null},
                        "report": {"layout": "report", "main_file": "report.html", "comment_counts": {"open": 99, "resolved": 0, "reference": 0}, "build_error": null},
                    }}))
                }),
            )
            .route(
                "/artifacts/{alias}/comments",
                get(|Path(alias): Path<String>, Query(query): Query<HashMap<String, String>>| async move {
                    assert_eq!(query.get("status").map(String::as_str), Some("open"));
                    let open = if alias == "my slides" { json!([{"id": "a"}, {"id": "b"}]) } else { json!([]) };
                    Json(json!({"comments": open}))
                }),
            ),
    )
    .await;
    let app = spawn_app().await;
    let client = app.login().await;
    let proc_dir = app.proc_dir.path();
    program(proc_dir, 100, "tex-mcp", me(), &[11]);
    program(proc_dir, 200, "html-mcp", me(), &[22]);
    sockets(proc_dir, &[socket(LOOPBACK, paper, "0A", me(), 11), socket(LOOPBACK, pages, "0A", me(), 22)]);

    let mut found = reviews(&app, &client).await;
    let list = found.as_array_mut().unwrap();
    list.sort_by_key(|entry| entry["kind"].as_str().unwrap().to_string());
    assert_eq!(
        found,
        json!([
            // One row for the project, opened at its start: html-mcp's own tabs are its artifacts,
            // under labdeck's tab for the project. Its open comments are those of all of them.
            {"tool": "html-mcp", "title": "html-mcp", "kind": "pages", "port": pages, "folder": "/work/talks", "items": [
                {"name": "talks", "id": null, "layout": null, "open": 2, "busy": false, "path": "/"},
            ]},
            {"tool": "tex-mcp", "title": "tex-mcp", "kind": "paper", "port": paper, "folder": "/work/논문/fusion cell", "items": [
                {"name": "main.tex", "id": null, "layout": null, "open": 3, "busy": true, "path": "/"},
            ]},
        ])
    );

    reviews(&app, &client).await;
    reviews(&app, &client).await;
    assert_eq!(STATE_READS.load(Ordering::SeqCst), 1, "the pages of a project are remembered for a while");
    app.clock.advance(301);
    reviews(&app, &client).await;
    assert_eq!(STATE_READS.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn finds_the_tools_under_each_of_their_command_names() {
    let app = spawn_app().await;
    let client = app.login().await;
    let proc_dir = app.proc_dir.path();
    let names = [("tex-mcp", "paper"), ("tex-mcp-web", "paper"), ("tex-web", "paper"), ("html-mcp", "pages"), ("html-mcp-web", "pages")];
    let mut lines = Vec::new();
    let mut ports = Vec::new();
    for (n, (name, _)) in names.iter().enumerate() {
        let port = dead_port().await;
        program(proc_dir, 100 + n as u32, name, me(), &[10 + n as u64]);
        lines.push(socket(LOOPBACK, port, "0A", me(), 10 + n as u64));
        ports.push(port);
    }
    sockets(proc_dir, &lines);
    let found = reviews(&app, &client).await;
    for (n, (name, kind)) in names.iter().enumerate() {
        let entry = found.as_array().unwrap().iter().find(|entry| entry["port"] == ports[n]).unwrap_or_else(|| panic!("{name} is not listed"));
        assert_eq!(entry["kind"], *kind, "{name}");
    }
}

#[tokio::test]
async fn a_server_that_does_not_answer_is_listed_by_port_alone() {
    // One accepts the connection and says nothing; one answers something that is not the expected JSON.
    let silent = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let silent_port = silent.local_addr().unwrap().port();
    tokio::spawn(async move {
        let mut held = Vec::new();
        loop {
            held.push(silent.accept().await.unwrap());
        }
    });
    let odd = serve(Router::new().route("/state", get(|| async { "<html>not json</html>" }))).await;
    let app = spawn_app().await;
    let client = app.login().await;
    let proc_dir = app.proc_dir.path();
    program(proc_dir, 100, "tex-mcp", me(), &[11]);
    program(proc_dir, 200, "html-mcp", me(), &[22]);
    sockets(proc_dir, &[socket(LOOPBACK, silent_port, "0A", me(), 11), socket(LOOPBACK, odd, "0A", me(), 22)]);

    let started = std::time::Instant::now();
    let found = reviews(&app, &client).await;
    assert!(started.elapsed() < std::time::Duration::from_secs(4), "{:?}", started.elapsed());
    let list = found.as_array().unwrap();
    assert_eq!(list.len(), 2);
    for entry in list {
        assert_eq!(entry["folder"], Value::Null);
        assert_eq!(entry["items"], json!([]));
    }
}

#[tokio::test]
async fn ignores_other_users_other_programs_and_sockets_that_do_not_listen() {
    let app = spawn_app().await;
    let client = app.login().await;
    let proc_dir = app.proc_dir.path();
    program(proc_dir, 100, "tex-mcp", me() + 1, &[11]);
    program(proc_dir, 200, "python", me(), &[22]);
    // Mine and a review server, but the socket is a connection, or listens on every address.
    program(proc_dir, 300, "tex-mcp", me(), &[33, 44]);
    // A review server with two listening ports is listed once for each.
    program(proc_dir, 400, "html-mcp", me(), &[55, 66]);
    let (low, high) = {
        let (a, b) = (dead_port().await, dead_port().await);
        (a.min(b), a.max(b))
    };
    sockets(
        proc_dir,
        &[
            socket(LOOPBACK, 9001, "0A", me() + 1, 11),
            socket(LOOPBACK, 9002, "0A", me(), 22),
            socket(LOOPBACK, 9003, "01", me(), 33),
            socket("00000000", 9004, "0A", me(), 44),
            socket(LOOPBACK, high, "0A", me(), 55),
            socket(LOOPBACK, low, "0A", me(), 66),
            "garbage\n".to_string(),
        ],
    );
    let found = reviews(&app, &client).await;
    let ports: Vec<u64> = found.as_array().unwrap().iter().map(|entry| entry["port"].as_u64().unwrap()).collect();
    assert_eq!(ports, [low as u64, high as u64], "in port order: {found}");
    assert_eq!(found[0]["kind"], "pages");
}

#[tokio::test]
async fn a_tool_without_a_list_is_one_row_with_its_title() {
    let app = spawn_app().await;
    let client = app.login().await;
    let proc_dir = app.proc_dir.path();
    let port = dead_port().await;
    program(proc_dir, 100, "sunlight", me(), &[11]);
    sockets(proc_dir, &[socket(LOOPBACK, port, "0A", me(), 11)]);
    assert_eq!(
        reviews(&app, &client).await,
        json!([{"tool": "sunlight", "title": "Sunlight", "kind": "reader", "port": port, "folder": null, "items": []}])
    );
}

#[tokio::test]
async fn a_tool_described_in_the_users_folder_is_listed_from_an_array() {
    let reader = serve(Router::new().route(
        "/things",
        get(|| async { Json(json!({"where": "/data", "rows": [{"key": 7, "label": "둘째", "left": {"open": 4}}, {"label": "no key"}, {"key": "a/b", "wrong": true}]})) }),
    ))
    .await;
    let tools = tempfile::tempdir().unwrap();
    put(
        tools.path(),
        "shelf.toml",
        r#"
name = "shelf"
kind = "shelf"
commands = ["shelfd"]
open = "/item/{id}"
[list]
path = "/things"
each = "rows"
id = "key"
name = "label"
open_count = "left.open"
busy = "label"
folder = "where"
"#,
    );
    let dir = tools.path().to_path_buf();
    let app = common::spawn_app_with(|config| config.tools_dir = dir).await;
    let client = app.login().await;
    let proc_dir = app.proc_dir.path();
    program(proc_dir, 100, "shelfd", me(), &[11]);
    sockets(proc_dir, &[socket(LOOPBACK, reader, "0A", me(), 11)]);
    // A row without an id is left out; a missing name falls back to the id; a field of the
    // wrong type counts as absent.
    assert_eq!(
        reviews(&app, &client).await,
        json!([{"tool": "shelf", "title": "shelf", "kind": "shelf", "port": reader, "folder": "/data", "items": [
            {"name": "둘째", "id": "7", "layout": null, "open": 4, "busy": false, "path": "/item/7"},
            {"name": "a/b", "id": "a/b", "layout": null, "open": 0, "busy": false, "path": "/item/a%2Fb"},
        ]}])
    );
}

#[tokio::test]
async fn a_whole_server_is_one_row_of_its_folder_with_all_its_open_comments() {
    let pages = serve(
        Router::new()
            .route("/state", get(|| async { Json(json!({"project_dir": "/work/talks", "artifacts": {"b": {"main_file": "b.html"}, "a": {"main_file": "a.html"}}})) }))
            .route("/artifacts/a/comments", get(|| async { Json(json!({"comments": [1, 2]})) }))
            .route("/artifacts/b/comments", get(|| async { Json(json!({"comments": [3]})) })),
    )
    .await;
    let tools = tempfile::tempdir().unwrap();
    put(
        tools.path(),
        "html-mcp.toml",
        r#"
name = "html-mcp"
kind = "pages"
commands = ["html-mcp"]
open = "/?artifact={id}"
[list]
path = "/state"
each = "artifacts"
name = "main_file"
folder = "project_dir"
whole = true
[count]
path = "/artifacts/{id}/comments"
array = "comments"
"#,
    );
    let dir = tools.path().to_path_buf();
    let app = common::spawn_app_with(|config| config.tools_dir = dir).await;
    let client = app.login().await;
    let proc_dir = app.proc_dir.path();
    program(proc_dir, 100, "html-mcp", me(), &[11]);
    sockets(proc_dir, &[socket(LOOPBACK, pages, "0A", me(), 11)]);
    assert_eq!(
        reviews(&app, &client).await,
        json!([{"tool": "html-mcp", "title": "html-mcp", "kind": "pages", "port": pages, "folder": "/work/talks", "items": [
            {"name": "talks", "id": null, "layout": null, "open": 3, "busy": false, "path": "/"},
        ]}])
    );
}

#[tokio::test]
async fn a_server_whose_config_file_is_gone_is_left_out() {
    // A review server left running after its project's config was removed or moved: the
    // user's own list of sites leaves these out, and so does this one.
    let kept = tempfile::NamedTempFile::new().unwrap();
    let kept_path = kept.path().to_str().unwrap().to_string();
    let live = serve(Router::new().route("/paper", get(move || async move { Json(json!({"main_file": "live.tex", "config_path": kept_path})) }))).await;
    let stale = serve(Router::new().route("/paper", get(|| async { Json(json!({"main_file": "stale.tex", "config_path": "/nowhere/.tex-mcp-web.yaml"})) }))).await;
    let app = spawn_app().await;
    let client = app.login().await;
    let proc_dir = app.proc_dir.path();
    program(proc_dir, 100, "tex-mcp", me(), &[11]);
    program(proc_dir, 200, "tex-mcp", me(), &[22]);
    sockets(proc_dir, &[socket(LOOPBACK, live, "0A", me(), 11), socket(LOOPBACK, stale, "0A", me(), 22)]);

    let found = reviews(&app, &client).await;
    let names: Vec<_> = found.as_array().unwrap().iter().map(|review| review["items"][0]["name"].as_str().unwrap().to_string()).collect();
    assert_eq!(names, ["live.tex"]);
}

/// A tex-mcp page of another account's, answering /paper with this status.
async fn page_of_another(status: u16) -> u16 {
    serve(Router::new().route(
        "/paper",
        get(move || async move {
            let body = Json(json!({"main_file": "main.tex", "watch_dir": "/home/kim/paper", "compiling": false,
                                   "comments": {"open": 2, "resolved": 0, "archived": 0, "stale": 0}, "sections": []}));
            (axum::http::StatusCode::from_u16(status).unwrap(), body)
        }),
    ))
    .await
}

#[tokio::test]
async fn another_accounts_shared_page_is_listed_with_its_owner() {
    let shared = page_of_another(200).await;
    let app = common::spawn_app_with(|config| config.shared_pages = true).await;
    let client = app.login().await;
    let proc_dir = app.proc_dir.path();
    // Another account's fd folder cannot be read, so only its listening socket and its
    // program's name say a page may be there.
    program(proc_dir, 100, "tex-mcp", me() + 1, &[]);
    sockets(proc_dir, &[socket(LOOPBACK, shared, "0A", me() + 1, 11)]);
    let found = reviews(&app, &client).await;
    assert_eq!(found.as_array().unwrap().len(), 1, "{found}");
    assert_eq!(found[0]["port"], shared);
    assert_eq!(found[0]["owner"], labdeck::machine::processes::user_name(me() + 1));
    assert_eq!(found[0]["items"][0]["open"], 2);
}

#[tokio::test]
async fn another_accounts_page_that_answers_403_is_left_out() {
    let closed = page_of_another(403).await;
    let app = common::spawn_app_with(|config| config.shared_pages = true).await;
    let client = app.login().await;
    let proc_dir = app.proc_dir.path();
    program(proc_dir, 100, "tex-mcp", me() + 1, &[]);
    sockets(proc_dir, &[socket(LOOPBACK, closed, "0A", me() + 1, 11)]);
    assert_eq!(reviews(&app, &client).await, json!([]));
}

#[tokio::test]
async fn a_port_of_another_account_that_is_no_tool_is_left_out() {
    let other = serve(Router::new().route("/", get(|| async { "hello" }))).await;
    let app = common::spawn_app_with(|config| config.shared_pages = true).await;
    let client = app.login().await;
    let proc_dir = app.proc_dir.path();
    program(proc_dir, 100, "tex-mcp", me() + 1, &[]);
    // And an account that runs no review tool is not asked at all.
    program(proc_dir, 200, "python", me() + 2, &[]);
    sockets(proc_dir, &[socket(LOOPBACK, other, "0A", me() + 1, 11), socket(LOOPBACK, other, "0A", me() + 2, 12)]);
    assert_eq!(reviews(&app, &client).await, json!([]));
}

#[tokio::test]
async fn another_accounts_ports_are_not_asked_unless_the_settings_say_so() {
    let asked = std::sync::Arc::new(AtomicUsize::new(0));
    let count = asked.clone();
    let theirs = serve(Router::new().fallback(move || {
        count.fetch_add(1, Ordering::SeqCst);
        async { Json(json!({"main_file": "main.tex"})) }
    }))
    .await;
    let app = spawn_app().await;
    let client = app.login().await;
    let proc_dir = app.proc_dir.path();
    program(proc_dir, 100, "tex-mcp", me() + 1, &[]);
    sockets(proc_dir, &[socket(LOOPBACK, theirs, "0A", me() + 1, 11)]);
    assert_eq!(reviews(&app, &client).await, json!([]));
    assert_eq!(asked.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn a_tool_run_as_a_python_module_is_listed_as_the_tool() {
    let paper = serve(Router::new().route("/paper", get(|| async { Json(json!({"main_file": "main.tex"})) }))).await;
    let app = spawn_app().await;
    let client = app.login().await;
    let proc_dir = app.proc_dir.path();
    // As the plugin starts it: Linux names the process after the interpreter.
    program(proc_dir, 100, "python", me(), &[11]);
    put(proc_dir, "100/cmdline", "/home/me/.venv/bin/python\0-m\0tex_mcp_web.cli\0mcp\0");
    // Other programs of the interpreter are no tool, whatever their arguments say.
    let other = dead_port().await;
    program(proc_dir, 200, "python3.11", me(), &[22]);
    put(proc_dir, "200/cmdline", "python3.11\0notes.py\0-m\0tex_mcp_web\0");
    program(proc_dir, 300, "python3", me(), &[22]);
    put(proc_dir, "300/cmdline", "python3\0-m\0tex_mcp_webby\0");
    sockets(proc_dir, &[socket(LOOPBACK, paper, "0A", me(), 11), socket(LOOPBACK, other, "0A", me(), 22)]);
    let found = reviews(&app, &client).await;
    assert_eq!(found.as_array().unwrap().len(), 1, "{found}");
    assert_eq!((&found[0]["tool"], &found[0]["port"]), (&json!("tex-mcp"), &json!(paper)));
}

#[tokio::test]
async fn a_tool_that_answers_late_does_not_hold_the_others() {
    // Answers at once the first time, and not in time after that.
    let times = std::sync::Arc::new(AtomicUsize::new(0));
    let late = serve(Router::new().route(
        "/paper",
        get(move || {
            let nth = times.fetch_add(1, Ordering::SeqCst);
            async move {
                if nth > 0 {
                    tokio::time::sleep(std::time::Duration::from_secs(30)).await;
                }
                Json(json!({"main_file": "late.tex"}))
            }
        }),
    ))
    .await;
    // Listens, and never says anything.
    let silent = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let app = common::spawn_app_with(|config| config.shared_pages = true).await;
    let client = app.login().await;
    let proc_dir = app.proc_dir.path();
    program(proc_dir, 100, "tex-mcp", me(), &[11]);
    program(proc_dir, 200, "tex-mcp", me() + 1, &[]);
    sockets(proc_dir, &[socket(LOOPBACK, late, "0A", me(), 11), socket(LOOPBACK, silent.local_addr().unwrap().port(), "0A", me() + 1, 12)]);
    for nth in 0..4 {
        if nth == 3 {
            // Long enough for the one that is late to have been given up.
            tokio::time::sleep(std::time::Duration::from_millis(2200)).await;
        }
        let began = std::time::Instant::now();
        let found = reviews(&app, &client).await;
        assert!(began.elapsed() < std::time::Duration::from_millis(1500), "{:?}", began.elapsed());
        assert_eq!(found.as_array().unwrap().len(), 1, "{found}");
        assert_eq!(found[0]["items"][0]["name"], "late.tex");
    }
}

/// An account folder with datadeck's token file, as datadeck writes it.
fn account_with_token(token: &str) -> tempfile::TempDir {
    let account = tempfile::tempdir().unwrap();
    put(account.path(), ".local/share/datadeck/session.json", &json!({"token": token, "port": 1, "pid": 1}).to_string());
    account
}

#[tokio::test]
async fn datadeck_is_listed_one_row_per_project() {
    // datadeck answers only requests with its token.
    let data = serve(Router::new().route(
        "/api/projects",
        get(|headers: axum::http::HeaderMap| async move {
            if headers.get("x-datadeck-token").and_then(|v| v.to_str().ok()) != Some("secret") {
                return (axum::http::StatusCode::UNAUTHORIZED, Json(json!({"error": "no token"})));
            }
            (axum::http::StatusCode::OK, Json(json!({"projects": [{"path": "/w/논문 그림/a&b #1+.datadeck", "name": "a&b #1+", "open": true}]})))
        }),
    ))
    .await;
    let account = account_with_token("secret");
    let home = account.path().to_path_buf();
    let app = common::spawn_app_with(|config| config.account = home).await;
    let client = app.login().await;
    let proc_dir = app.proc_dir.path();
    program(proc_dir, 100, "datadeck", me(), &[11]);
    sockets(proc_dir, &[socket(LOOPBACK, data, "0A", me(), 11)]);
    let path = labdeck::tools::fill("/?project={id}", "/w/논문 그림/a&b #1+.datadeck");
    assert_eq!(
        reviews(&app, &client).await,
        json!([{"tool": "datadeck", "title": "datadeck", "kind": "data", "port": data, "folder": null, "items": [
            {"name": "a&b #1+", "id": "/w/논문 그림/a&b #1+.datadeck", "layout": null, "open": 0, "busy": false, "path": path},
        ]}])
    );
}

/// An account folder whose `~/.local/bin/datadeck` writes what it was asked into `started`.
fn account_with_datadeck() -> tempfile::TempDir {
    use std::os::unix::fs::PermissionsExt;
    let account = tempfile::tempdir().unwrap();
    let script = account.path().join(".local/bin/datadeck");
    put(account.path(), ".local/bin/datadeck", &format!("#!/bin/sh\necho \"$@\" >> '{}'\n", account.path().join("started").display()));
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    account
}

/// The lines the script has written, once it has written `want` of them or 2 s have passed.
async fn started_lines(account: &FsPath, want: usize) -> Vec<String> {
    let read = || std::fs::read_to_string(account.join("started")).unwrap_or_default().lines().map(str::to_string).collect::<Vec<_>>();
    for _ in 0..40 {
        if read().len() >= want {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    read()
}

async fn start(app: &TestApp, client: &reqwest::Client, body: Option<Value>) -> Value {
    let request = client.post(app.url("/api/reviews/start"));
    let request = match body {
        Some(body) => request.json(&body),
        None => request,
    };
    let response = request.send().await.unwrap();
    assert_eq!(response.status(), 200);
    response.json().await.unwrap()
}

#[tokio::test]
async fn the_pages_screen_starts_datadeck_when_none_runs() {
    let account = account_with_datadeck();
    let home = account.path().to_path_buf();
    let app = common::spawn_app_with(|config| config.account = home).await;
    assert_eq!(app.client.post(app.url("/api/reviews/start")).send().await.unwrap().status(), 401);
    let client = app.login().await;
    assert_eq!(start(&app, &client, None).await, json!({"started": ["datadeck"]}));
    assert_eq!(started_lines(account.path(), 1).await, ["serve"]);
    // While it comes up it is not started again, and the screen keeps looking for it.
    assert_eq!(start(&app, &client, None).await, json!({"started": ["datadeck"]}));
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert_eq!(std::fs::read_to_string(account.path().join("started")).unwrap(), "serve\n");
}

#[tokio::test]
async fn a_running_datadeck_or_a_reader_is_not_started_from_the_pages_screen() {
    use std::os::unix::fs::PermissionsExt;
    let account = account_with_datadeck();
    let home = account.path().to_path_buf();
    // A reader is started from the Papers screen only.
    let tools = tempfile::tempdir().unwrap();
    let reader_mark = tools.path().join("reader-started");
    put(tools.path(), "fake-sunlight", &format!("#!/bin/sh\necho started > '{}'\n", reader_mark.display()));
    std::fs::set_permissions(tools.path().join("fake-sunlight"), std::fs::Permissions::from_mode(0o755)).unwrap();
    put(
        tools.path(),
        "sunlight.toml",
        &format!(
            "name = \"sunlight\"\ntitle = \"Sunlight\"\nkind = \"reader\"\ncommands = [\"sunlight\"]\n[send]\npath = \"/api/papers\"\nfield = \"file\"\nid = \"id\"\nopen = \"/#/paper/{{id}}\"\n[start]\ncommand = \"{}\"\n",
            tools.path().join("fake-sunlight").display()
        ),
    );
    let dir = tools.path().to_path_buf();
    let app = common::spawn_app_with(|config| {
        config.account = home;
        config.tools_dir = dir;
    })
    .await;
    let client = app.login().await;
    let proc_dir = app.proc_dir.path();
    program(proc_dir, 100, "datadeck", me(), &[11]);
    sockets(proc_dir, &[socket(LOOPBACK, dead_port().await, "0A", me(), 11)]);
    assert_eq!(start(&app, &client, None).await, json!({"started": []}));
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert!(!account.path().join("started").exists());
    assert!(!reader_mark.exists());
}

#[tokio::test]
async fn nothing_is_started_when_the_command_is_not_there() {
    let account = tempfile::tempdir().unwrap();
    let home = account.path().to_path_buf();
    let app = common::spawn_app_with(|config| config.account = home).await;
    let client = app.login().await;
    assert_eq!(start(&app, &client, None).await, json!({"started": []}));
    assert_eq!(start(&app, &client, Some(json!({}))).await, json!({"started": []}));
}

#[tokio::test]
async fn a_title_limits_what_is_started() {
    let account = account_with_datadeck();
    let home = account.path().to_path_buf();
    let app = common::spawn_app_with(|config| config.account = home).await;
    let client = app.login().await;
    assert_eq!(start(&app, &client, Some(json!({"title": "TeX"}))).await, json!({"started": []}));
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert!(!account.path().join("started").exists());
    assert_eq!(start(&app, &client, Some(json!({"title": "datadeck"}))).await, json!({"started": ["datadeck"]}));
    assert_eq!(started_lines(account.path(), 1).await, ["serve"]);
}

#[tokio::test]
async fn a_body_that_is_not_json_is_refused() {
    let account = account_with_datadeck();
    let home = account.path().to_path_buf();
    let app = common::spawn_app_with(|config| config.account = home).await;
    let client = app.login().await;
    for body in ["title=datadeck", "{\"title\": 3}", "[]"] {
        let response = client.post(app.url("/api/reviews/start")).header("content-type", "application/json").body(body).send().await.unwrap();
        assert_eq!(response.status(), 400, "{body}");
    }
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert!(!account.path().join("started").exists());
}

#[tokio::test]
async fn a_datadeck_that_cannot_run_is_not_reported_as_started() {
    use std::os::unix::fs::PermissionsExt;
    let account = account_with_datadeck();
    std::fs::set_permissions(account.path().join(".local/bin/datadeck"), std::fs::Permissions::from_mode(0o644)).unwrap();
    let home = account.path().to_path_buf();
    let app = common::spawn_app_with(|config| config.account = home).await;
    let client = app.login().await;
    assert_eq!(start(&app, &client, None).await, json!({"started": []}));
    assert_eq!(start(&app, &client, None).await, json!({"started": []}), "a failed start is not one started lately");
}

#[tokio::test]
async fn a_port_another_account_also_listens_on_is_asked_without_the_token() {
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let noted = seen.clone();
    let data = serve(Router::new().route(
        "/api/projects",
        get(move |headers: axum::http::HeaderMap| {
            let noted = noted.clone();
            async move {
                if let Some(token) = headers.get("x-datadeck-token").and_then(|v| v.to_str().ok()) {
                    noted.lock().unwrap().push(token.to_string());
                }
                Json(json!({"projects": [{"path": "/w/a.datadeck", "name": "a", "open": true}]}))
            }
        }),
    ))
    .await;
    let account = account_with_token("secret");
    let home = account.path().to_path_buf();
    let app = common::spawn_app_with(|config| config.account = home).await;
    let client = app.login().await;
    let proc_dir = app.proc_dir.path();
    program(proc_dir, 100, "datadeck", me(), &[11]);
    sockets(proc_dir, &[socket(LOOPBACK, data, "0A", me(), 11)]);
    // Another account listens on every IPv6 address of the same port, which takes loopback
    // connections too: the scan of the user's programs still finds datadeck there.
    let any6 = "00000000000000000000000000000000";
    put(proc_dir, "net/tcp6", &format!("head\n   0: {any6}:{data:04X} {any6}:0000 0A 00000000:00000000 00:00000000 00000000  {}        0 12 1 0000000000000000 100 0 0 10 0\n", me() + 1));
    reviews(&app, &client).await;
    assert_eq!(*seen.lock().unwrap(), Vec::<String>::new(), "the token went to a port that is not only the user's");

    // Once the port is the user's alone, datadeck is asked with its token.
    put(proc_dir, "net/tcp6", "head\n");
    let listed = reviews(&app, &client).await;
    assert_eq!(listed[0]["items"][0]["name"], "a");
    assert_eq!(*seen.lock().unwrap(), ["secret"]);
}
