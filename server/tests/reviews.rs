mod common;
use std::path::Path;

use axum::routing::get;
use axum::{Json, Router};
use common::{spawn_app, TestApp};
use serde_json::{json, Value};

fn me() -> u32 {
    unsafe { libc::getuid() }
}

fn put(dir: &Path, name: &str, text: &str) {
    let path = dir.join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// A program in the made-up /proc holding the sockets with these inodes.
fn program(proc_dir: &Path, pid: u32, comm: &str, uid: u32, inodes: &[u64]) {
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

fn sockets(proc_dir: &Path, lines: &[String]) {
    let head = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n";
    put(proc_dir, "net/tcp", &format!("{head}{}", lines.concat()));
}

const LOOPBACK: &str = "0100007F";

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
    let pages = serve(Router::new().route(
        "/state",
        get(|| async {
            Json(json!({"project_dir": "/work/talks", "port": 1, "artifacts": {
                "slides": {"layout": "slides", "main_file": "slides.html", "comment_counts": {"open": 2, "resolved": 1, "reference": 0}, "build_error": null},
                "report": {"layout": "report", "main_file": "report.html", "comment_counts": {"open": 0, "resolved": 0, "reference": 0}, "build_error": null},
            }}))
        }),
    ))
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
            {"kind": "pages", "port": pages, "folder": "/work/talks", "items": [
                {"name": "report.html", "artifact": "report", "layout": "report", "open": 0, "busy": false},
                {"name": "slides.html", "artifact": "slides", "layout": "slides", "open": 2, "busy": false},
            ]},
            {"kind": "paper", "port": paper, "folder": "/work/논문/fusion cell", "items": [
                {"name": "main.tex", "artifact": null, "layout": null, "open": 3, "busy": true},
            ]},
        ])
    );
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
    sockets(
        proc_dir,
        &[
            socket(LOOPBACK, 9001, "0A", me() + 1, 11),
            socket(LOOPBACK, 9002, "0A", me(), 22),
            socket(LOOPBACK, 9003, "01", me(), 33),
            socket("00000000", 9004, "0A", me(), 44),
            socket(LOOPBACK, 9, "0A", me(), 55),
            socket(LOOPBACK, 7, "0A", me(), 66),
            "garbage\n".to_string(),
        ],
    );
    let found = reviews(&app, &client).await;
    let ports: Vec<u64> = found.as_array().unwrap().iter().map(|entry| entry["port"].as_u64().unwrap()).collect();
    assert_eq!(ports, [7, 9], "in port order: {found}");
    assert_eq!(found[0]["kind"], "pages");
}
