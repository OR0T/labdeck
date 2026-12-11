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
            {"tool": "html-mcp", "title": "html-mcp", "kind": "pages", "port": pages, "folder": "/work/talks", "items": [
                {"name": "report.html", "id": "report", "layout": "report", "open": 0, "busy": false, "path": "/?artifact=report"},
                {"name": "slides.html", "id": "my slides", "layout": "slides", "open": 2, "busy": false, "path": "/?artifact=my%20slides"},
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
    let app = spawn_app().await;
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
    let app = spawn_app().await;
    let client = app.login().await;
    let proc_dir = app.proc_dir.path();
    program(proc_dir, 100, "tex-mcp", me() + 1, &[]);
    sockets(proc_dir, &[socket(LOOPBACK, closed, "0A", me() + 1, 11)]);
    assert_eq!(reviews(&app, &client).await, json!([]));
}

#[tokio::test]
async fn a_port_of_another_account_that_is_no_tool_is_left_out() {
    let other = serve(Router::new().route("/", get(|| async { "hello" }))).await;
    let app = spawn_app().await;
    let client = app.login().await;
    let proc_dir = app.proc_dir.path();
    program(proc_dir, 100, "tex-mcp", me() + 1, &[]);
    // And an account that runs no review tool is not asked at all.
    program(proc_dir, 200, "python", me() + 2, &[]);
    sockets(proc_dir, &[socket(LOOPBACK, other, "0A", me() + 1, 11), socket(LOOPBACK, other, "0A", me() + 2, 12)]);
    assert_eq!(reviews(&app, &client).await, json!([]));
}
