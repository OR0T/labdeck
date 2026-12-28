mod common;

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use common::person::Person;
use common::tmux::TestTmux;
use common::{spawn_app, spawn_app_with, TestApp};
use futures_util::{SinkExt, StreamExt};
use labdeck::app::{self, AppState};
use labdeck::desk_tool::hands::{Doing, Hands};
use reqwest::{Client, Method};
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::Message;

type Page = tokio_tungstenite::WebSocketStream<tokio::net::TcpStream>;

fn write_exec(dir: &Path, name: &str, body: &str) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, body).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

/// A small Python fake `xpra` binary that speaks `--version` and `start` (binding a real Unix
/// domain HTTP server on `--bind=<sock>`, which also takes WebSockets) and ends on SIGTERM, without starting Xvfb. Its page
/// says which display it is.
fn make_fake_xpra(dir: &Path, version: &str) -> PathBuf {
    let script = format!(
        r#"#!/usr/bin/env python3
import base64, hashlib, os, sys, socket, signal, threading, time

def swallow(conn):
    while conn.recv(4096):
        pass
    conn.close()

args = sys.argv[1:]
if "--version" in args:
    print("xpra {version}")
    sys.exit(0)

cmd = args[0] if args else ""
if cmd == "start":
    sock_path = None
    for a in args:
        if a.startswith("--bind="):
            sock_path = a.split("=", 1)[1]
    if not sock_path:
        sys.exit(1)
    if os.path.exists(sock_path):
        os.unlink(sock_path)
    srv = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    srv.bind(sock_path)
    os.chmod(sock_path, 0o600)
    srv.listen(16)
    stop = False
    def handle_sig(*_):
        global stop
        stop = True
        try:
            srv.close()
        except Exception:
            pass
    signal.signal(signal.SIGTERM, handle_sig)
    srv.settimeout(0.2)
    body = ("<!doctype html><html><head><title>xpra</title></head><body><h1>fake xpra html5 " + args[1] + "</h1></body></html>").encode()
    while not stop:
        try:
            conn, _ = srv.accept()
        except socket.timeout:
            continue
        except OSError:
            break
        try:
            req = conn.recv(4096)
            if b"sec-websocket-key: " in req.lower():
                key = req[req.lower().index(b"sec-websocket-key: ") + 19:].split(b"\r\n")[0]
                accept = base64.b64encode(hashlib.sha1(key + b"258EAFA5-E914-47DA-95CA-C5AB0DC85B11").digest())
                conn.sendall(b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Protocol: binary\r\nSec-WebSocket-Accept: " + accept + b"\r\n\r\n")
                threading.Thread(target=swallow, args=(conn,), daemon=True).start()
                conn = None
            elif req:
                resp = (
                    b"HTTP/1.1 200 OK\r\n"
                    b"Content-Type: text/html; charset=utf-8\r\n"
                    b"Access-Control-Allow-Origin: *\r\n"
                    b"Content-Security-Policy: frame-ancestors 'self'\r\n"
                    + f"Content-Length: {{len(body)}}\r\n\r\n".encode()
                    + body
                )
                conn.sendall(resp)
        except Exception:
            pass
        finally:
            if conn:
                conn.close()
    try:
        os.unlink(sock_path)
    except Exception:
        pass
    sys.exit(0)
"#
    );
    write_exec(dir, "fake-xpra", &script)
}

fn make_fake_html(dir: &Path) -> PathBuf {
    let html = dir.join("www");
    std::fs::create_dir_all(&html).unwrap();
    std::fs::write(html.join("index.html"), "<html><head></head><body>xpra</body></html>").unwrap();
    html
}

async fn raw_http(port: u16, req: &str) -> String {
    let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    stream.write_all(req.as_bytes()).await.unwrap();
    let mut out = Vec::new();
    let _ = tokio::time::timeout(Duration::from_secs(3), stream.read_to_end(&mut out)).await;
    String::from_utf8_lossy(&out).into_owned()
}

/// The processes that have the folder on their command line or in their environment.
fn processes_of(dir: &Path) -> Vec<u32> {
    let dir = dir.display().to_string();
    let pids = std::fs::read_dir("/proc").unwrap().flatten().filter_map(|entry| entry.file_name().to_str()?.parse().ok());
    let names = |pid: u32| ["cmdline", "environ"].iter().any(|file| String::from_utf8_lossy(&std::fs::read(format!("/proc/{pid}/{file}")).unwrap_or_default()).contains(&dir));
    pids.filter(|pid| names(*pid)).collect()
}

/// Ends what a test leaves behind, also when it fails: only processes of its own state folder, and
/// what an X server among them had in /tmp for its number.
struct Leftovers(PathBuf);

impl Drop for Leftovers {
    fn drop(&mut self) {
        for pid in processes_of(&self.0) {
            unsafe { libc::kill(pid as i32, libc::SIGKILL) };
            for lock in std::fs::read_dir("/tmp").unwrap().flatten().map(|entry| entry.path()) {
                let number = lock.file_name().and_then(|name| name.to_str()?.strip_prefix(".X")?.strip_suffix("-lock")?.parse::<u32>().ok());
                if let Some(number) = number.filter(|_| std::fs::read_to_string(&lock).is_ok_and(|text| text.trim() == pid.to_string())) {
                    let _ = std::fs::remove_file(&lock);
                    let _ = std::fs::remove_file(format!("/tmp/.X11-unix/X{number}"));
                }
            }
        }
    }
}

/// A server with a tmux of its own and, mostly, an xpra.
struct Programs {
    // Dropped in this order.
    _left: Leftovers,
    tmux: TestTmux,
    client: Client,
    app: TestApp,
    tmp: tempfile::TempDir,
}

/// Every server of these tests gives other display numbers.
static NUMBERS: AtomicU32 = AtomicU32::new(400);

impl Programs {
    /// `make` makes the xpra in a folder; None: there is none.
    async fn with(make: impl FnOnce(&Path) -> Option<PathBuf>) -> Programs {
        std::env::set_var("LABDECK_XPRA_LOGIN_ENV", "0");
        let tmp = tempfile::tempdir().unwrap();
        let (xpra, html) = (make(tmp.path()), make_fake_html(tmp.path()));
        let tmux = TestTmux::start();
        // The shells do not read the settings of whoever runs the tests.
        tmux.run(&["set-environment", "-g", "HOME", tmp.path().to_str().unwrap()]);
        let socket = tmux.socket.clone();
        let app = spawn_app_with(|c| {
            c.xpra_html = xpra.is_some().then_some(html);
            c.xpra = xpra;
            c.tmux_socket = Some(socket);
            c.proc_dir = PathBuf::from("/proc");
            c.xpra_displays = NUMBERS.fetch_add(50, Ordering::SeqCst);
        })
        .await;
        let client = app.login().await;
        Programs { _left: Leftovers(app.state_dir.path().to_path_buf()), tmux, client, app, tmp }
    }

    async fn start() -> Programs {
        Programs::with(|dir| Some(make_fake_xpra(dir, "v6.2.2"))).await
    }

    async fn ask(&self, method: Method, path: &str, body: Value) -> (u16, Value) {
        let answer = self.client.request(method, self.app.url(&format!("/api/programs{path}"))).json(&body).send().await.unwrap();
        (answer.status().as_u16(), answer.json().await.unwrap_or_default())
    }

    async fn overview(&self) -> Value {
        self.ask(Method::GET, "", json!({})).await.1
    }

    /// Asks for something about a workspace that has to work.
    async fn on(&self, id: &str, path: &str, body: Value) -> Value {
        let (status, answer) = self.ask(Method::POST, &format!("/workspaces/{id}/{path}"), body).await;
        assert!(status < 300, "{path}: {status} {answer}");
        answer
    }

    async fn refused(&self, id: &str, path: &str, body: Value) -> (u16, String) {
        let (status, answer) = self.ask(Method::POST, &format!("/workspaces/{id}/{path}"), body).await;
        (status, answer["error"].as_str().or(answer["code"].as_str()).unwrap_or_default().to_string())
    }

    async fn make(&self, body: Value) -> Value {
        let (status, made) = self.ask(Method::POST, "/workspaces", body).await;
        assert_eq!(status, 201, "{made}");
        made
    }

    /// Makes a workspace and waits until its display is on.
    async fn make_on(&self) -> Value {
        let made = self.make(json!({})).await;
        self.until(id(&made), |w| w["display"]["state"] == "on").await
    }

    async fn close(&self, id: &str) {
        assert_eq!(self.ask(Method::DELETE, &format!("/workspaces/{id}"), json!({})).await.0, 204);
    }

    /// Waits until the workspace is as told.
    async fn until(&self, id: &str, is: impl Fn(&Value) -> bool) -> Value {
        let began = Instant::now();
        loop {
            let overview = self.overview().await;
            let found = overview["workspaces"].as_array().unwrap().iter().find(|w| w["id"] == id).cloned().unwrap_or_default();
            if is(&found) {
                return found;
            }
            assert!(began.elapsed() < Duration::from_secs(60), "it never came to that: {found:#}\n{}", found["terminal"]["pane"].as_str().map(|pane| self.tmux.screen(pane)).unwrap_or_default());
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    }

    /// What the shell in the pane says of its environment, or anything else it prints.
    fn says(&self, pane: &str, command: &str) -> String {
        let file = self.tmp.path().join("said");
        let _ = std::fs::remove_file(&file);
        self.tmux.run(&["send-keys", "-t", pane, "-l", &format!("({command}) > {0}.new; mv {0}.new {0}", file.display())]);
        self.tmux.run(&["send-keys", "-t", pane, "Enter"]);
        wait_file(&file)
    }

    async fn shows(&self, pane: &str, text: &str) {
        wait_until(text, || self.tmux.screen(pane).contains(text)).await;
    }

    /// The name a device reaches a workspace's display under.
    async fn opened(&self, client: &Client, id: &str) -> String {
        let answer: Value = client.post(self.app.url(&format!("/api/programs/workspaces/{id}/open"))).json(&json!({"viewer": "page", "take": true})).send().await.unwrap().json().await.unwrap();
        format!("{}.labdeck.localhost:{}", answer["name"].as_str().unwrap(), self.app.port)
    }

    /// A page that shows the display: its WebSocket, as xpra's own page opens it.
    async fn page(&self, id: &str) -> Page {
        let host = self.opened(&self.client, id).await;
        let mut request = "ws://127.0.0.1/".into_client_request().unwrap();
        request.headers_mut().insert("host", host.parse().unwrap());
        request.headers_mut().insert("origin", format!("http://{host}").parse().unwrap());
        request.headers_mut().insert("sec-websocket-protocol", "binary".parse().unwrap());
        let stream = tokio::net::TcpStream::connect(("127.0.0.1", self.app.port)).await.unwrap();
        tokio_tungstenite::client_async(request, stream).await.unwrap().0
    }

    /// `labdeck tool` as an agent calls it.
    async fn tool(&self, id: &str, args: &[&str]) -> (bool, String) {
        // It thinks: what comes right after an answer was asked for before it.
        tokio::time::sleep(Duration::from_millis(800)).await;
        let mut command = tokio::process::Command::new(env!("CARGO_BIN_EXE_labdeck"));
        let out = command.arg("tool").args(args).env("LABDECK_WORKSPACE", self.folder(id)).output().await.unwrap();
        (out.status.success(), String::from_utf8_lossy(&[out.stdout, out.stderr].concat()).into_owned())
    }

    async fn tool_does(&self, id: &str, args: &[&str]) -> String {
        let (done, text) = self.tool(id, args).await;
        assert!(done, "{args:?}: {text}");
        text
    }

    /// labdeck started again on what this one has: another server on the same folder.
    async fn again(&self) -> AppState {
        let mut config = (*self.app.state.config).clone();
        config.port = 1;
        let instance = labdeck::config::prepare_state_dir(&config.state_dir).unwrap();
        let state = AppState::new(config, instance, self.app.clock.clone()).unwrap();
        app::start_background(&state);
        state
    }

    fn folder(&self, id: &str) -> PathBuf {
        self.app.state_dir.path().join("xpra/w").join(id)
    }

    /// The process the workspace's display was last started with.
    fn session(&self, id: &str) -> labdeck::xpra::Session {
        labdeck::xpra::Session::read(&self.folder(id)).unwrap()
    }
}

fn wait_file(file: &Path) -> String {
    for _ in 0..600 {
        if let Ok(text) = std::fs::read_to_string(file) {
            return text;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    panic!("{} never came", file.display());
}

async fn wait_until(what: &str, mut is: impl FnMut() -> bool) {
    let began = Instant::now();
    while !is() {
        assert!(began.elapsed() < Duration::from_secs(60), "{what}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

fn id(workspace: &Value) -> &str {
    workspace["id"].as_str().unwrap()
}

fn pane(workspace: &Value) -> &str {
    workspace["terminal"]["pane"].as_str().unwrap()
}

async fn asked(host: &str, port: u16, method: &str, path: &str, more: &str) -> String {
    raw_http(port, &format!("{method} {path} HTTP/1.1\r\nHost: {host}\r\nContent-Length: 0\r\nConnection: close\r\n{more}\r\n")).await
}

#[tokio::test]
async fn programs_endpoints_require_sign_in() {
    let app = spawn_app().await;
    for (method, path) in [
        ("GET", ""),
        ("POST", "/workspaces"),
        ("PATCH", "/workspaces/0"),
        ("DELETE", "/workspaces/0"),
        ("POST", "/workspaces/0/display"),
        ("POST", "/workspaces/0/terminal"),
        ("POST", "/workspaces/0/agent"),
        ("DELETE", "/workspaces/0/agent"),
        ("POST", "/workspaces/0/control"),
        ("POST", "/workspaces/0/line"),
        ("POST", "/workspaces/0/open"),
        ("POST", "/workspaces/0/windows/1/close"),
        ("POST", "/favourites"),
    ] {
        let request = app.client.request(method.parse().unwrap(), app.url(&format!("/api/programs{path}"))).json(&json!({}));
        assert_eq!(request.send().await.unwrap().status(), 401, "{method} {path} must require auth");
    }
}

#[tokio::test]
async fn without_an_xpra_a_workspace_has_its_terminal_and_says_why_it_has_no_display() {
    let none = Programs::with(|_| None).await;
    let overview = none.overview().await;
    assert_eq!(overview["xpra"]["available"], false);
    assert!(overview["xpra"]["install_hint"].as_str().is_some_and(|s| !s.is_empty()));

    let old = Programs::with(|dir| Some(make_fake_xpra(dir, "v4.3.0"))).await;
    let made = old.make(json!({})).await;
    assert_eq!(made["display"]["state"], "failed");
    assert_eq!(made["display"]["number"], Value::Null);
    assert!(made["display"]["why"].as_str().unwrap().contains("5.0"));
    // An empty DISPLAY: no program of it opens on another one.
    assert_eq!(old.says(pane(&made), "echo \"<${DISPLAY-unset}>\""), "<>\n");
    old.close(id(&made)).await;
}

#[tokio::test]
async fn a_display_that_does_not_come_up_is_taken_from_the_terminal_until_it_is_tried_again() {
    let p = Programs::with(|dir| {
        let fake = make_fake_xpra(dir, "v6.2.2");
        let broken = format!("#!/bin/sh\n[ \"$1\" = start ] && [ ! -e {0}/mended ] && {{ sleep 1; exit 1; }}\nexec {1} \"$@\"\n", dir.display(), fake.display());
        Some(write_exec(dir, "broken-xpra", &broken))
    })
    .await;
    let made = p.make(json!({})).await;
    assert_eq!(made["display"]["state"], "starting");
    let failed = p.until(id(&made), |w| w["display"]["state"] == "failed").await;
    assert!(failed["display"]["why"].as_str().unwrap().contains("xpra"));
    wait_until("the shell is started without it", || p.tmux.run(&["show-options", "-pqv", "-t", pane(&made), "@labdeck_display"]).is_empty()).await;
    assert_eq!(p.says(pane(&made), "echo \"<$DISPLAY>\""), "<>\n");

    std::fs::write(p.tmp.path().join("mended"), "").unwrap();
    p.on(id(&made), "display", json!({})).await;
    let on = p.until(id(&made), |w| w["display"]["state"] == "on").await;
    assert!(on["display"]["why"].as_str().unwrap().contains("새 터미널"), "its shell does not know the display: {on}");
    let new = p.on(id(&made), "terminal", json!({})).await;
    assert_ne!(pane(&new), pane(&made));
    assert_eq!(new["display"]["why"], Value::Null);
    assert_eq!(p.says(pane(&new), "echo $DISPLAY"), format!(":{}\n", new["display"]["number"]));
    p.close(id(&made)).await;
}

#[tokio::test]
async fn each_workspace_has_its_own_display_under_its_own_name_for_each_device() {
    let p = Programs::start().await;
    let (one, two) = (p.make_on().await, p.make_on().await);
    assert_ne!(one["display"]["number"], two["display"]["number"]);
    assert_eq!((&one["name"], &two["name"]), (&json!("작업 1"), &json!("작업 2")));
    for workspace in [&one, &two] {
        let folder = p.folder(id(workspace));
        let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&folder), 0o700);
        for file in ["workspace.json", "session.json", "xpra.sock", "xauthority"] {
            assert_eq!(mode(&folder.join(file)), 0o600, "{file}");
        }
        let env = p.says(pane(workspace), "echo $DISPLAY $XAUTHORITY $LABDECK_WORKSPACE");
        assert_eq!(env, format!(":{} {1}/xauthority {1}\n", workspace["display"]["number"], folder.display()));
    }

    let port = p.app.port;
    let other = p.app.login_again().await;
    let (first, second) = (p.opened(&p.client, id(&one)).await, p.opened(&p.client, id(&two)).await);
    let theirs = p.opened(&other, id(&one)).await;
    assert!(first != second && first != theirs);
    for (host, workspace) in [(&first, &one), (&second, &two), (&theirs, &one)] {
        let page = asked(host, port, "GET", "/", "Accept: text/html\r\n").await;
        assert!(page.starts_with("HTTP/1.1 200"), "{page}");
        assert!(page.contains(&format!("fake xpra html5 :{}<", workspace["display"]["number"])), "{page}");
        let lower = page.to_ascii_lowercase();
        assert!(!lower.contains("access-control-allow-origin: *") && lower.contains("content-security-policy:"));
        assert!(page.contains("/__labdeck/xpra-bridge.js"), "bridge script must be injected");
    }
    let wrong = format!("xpra-{}.labdeck.localhost:{port}", "0".repeat(32));
    assert!(asked(&wrong, port, "GET", "/", "").await.starts_with("HTTP/1.1 401"));
    assert!(asked(&first, port, "GET", "/", "Origin: https://evil.example\r\n").await.starts_with("HTTP/1.1 403"));
    assert!(asked(&first, port, "GET", "/", &format!("Origin: http://{second}\r\n")).await.starts_with("HTTP/1.1 403"), "nor may the other workspace's page");

    // The owner's hands are on the one they are on.
    let hands = |workspace: &Value| p.app.state.workspaces.get(id(workspace)).unwrap().control.last_used();
    assert!(asked(&first, port, "POST", "/__labdeck/hands", &format!("Origin: http://{second}\r\n")).await.starts_with("HTTP/1.1 403"));
    assert_eq!(hands(&one), None);
    assert!(asked(&first, port, "POST", "/__labdeck/hands", &format!("Origin: http://{first}\r\n")).await.starts_with("HTTP/1.1 204"));
    assert!(hands(&one).is_some() && hands(&two).is_none());

    // Closed, its names let nothing through, and the other workspace is as it was.
    let pid = p.session(id(&one)).pid;
    p.close(id(&one)).await;
    assert!(!Path::new(&format!("/proc/{pid}/cmdline")).exists() && !p.folder(id(&one)).exists());
    for host in [&first, &theirs] {
        assert!(asked(host, port, "GET", "/", "").await.starts_with("HTTP/1.1 401"));
    }
    assert!(asked(&second, port, "GET", "/", "").await.starts_with("HTTP/1.1 200"));
    assert_eq!(p.make(json!({})).await["name"], "작업 1", "the lowest free number is given again");
    // Nor does a name of a device that signed out.
    assert_eq!(p.client.post(p.app.url("/api/auth/logout")).send().await.unwrap().status(), 204);
    assert!(asked(&second, port, "GET", "/", "").await.starts_with("HTTP/1.1 401"));
}

#[tokio::test]
async fn a_page_that_connects_again_does_not_take_the_display_from_the_one_that_took_it_since() {
    let p = Programs::start().await;
    let made = p.make_on().await;
    let opens = |viewer: &'static str, take: bool| p.ask(Method::POST, format!("/workspaces/{}/open", id(&made)).leak(), json!({"viewer": viewer, "take": take}));
    assert_eq!(opens("mac", true).await.0, 200);
    assert_eq!(opens("mac", false).await.0, 200, "its connection was lost");
    assert_eq!(opens("ipad", true).await.0, 200);
    let (status, answer) = opens("mac", false).await;
    assert_eq!((status, answer["error"].as_str()), (409, Some("taken")));
    assert_eq!(opens("ipad", false).await.0, 200);
    assert_eq!(opens("mac", true).await.0, 200, "the owner took it back");
    p.close(id(&made)).await;
}

/// A packet as xpra's page sends it.
fn packet(name: &str) -> Message {
    let mut packet = b"P\x10\0\0\0\0\0\0\xcb".to_vec();
    packet.push(0x80 + name.len() as u8);
    packet.extend(name.as_bytes());
    packet.extend([b'x'; 100]);
    Message::Binary(packet.into())
}

#[tokio::test]
async fn a_page_counts_until_it_goes_and_its_keys_and_clicks_are_the_owners_hands() {
    let p = Programs::start().await;
    let made = p.make_on().await;
    let control = p.app.state.workspaces.get(id(&made)).unwrap().control.clone();
    assert!(!control.watched());
    let mut mac = p.page(id(&made)).await;
    assert!(control.watched());
    mac.send(packet("ping")).await.unwrap();
    mac.send(packet("clipboard-contents")).await.unwrap();
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(control.last_used(), None, "what the page sends by itself is not the owner");
    for name in [
        "clipboard-token", "key-action", "button-action", "wheel-motion",
        "clipboard-data", "keyboard-event", "pointer-button", "pointer-wheel",
    ] {
        let began = Instant::now();
        mac.send(packet(name)).await.unwrap();
        wait_until(name, || control.last_used().is_some_and(|ago| ago < began.elapsed())).await;
    }

    // Another device takes the display: there is a page all the time.
    let ipad = p.page(id(&made)).await;
    drop(mac);
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(control.watched());
    drop(ipad);
    wait_until("the last page has gone", || !control.watched()).await;
    p.close(id(&made)).await;
}

#[tokio::test]
async fn favourites_are_a_name_and_a_line() {
    let p = Programs::with(|_| None).await;
    let mut ids = Vec::new();
    for (name, line) in [("One", "xterm -title 'one'"), ("Two", "cd /tmp && xeyes &")] {
        let (status, made) = p.ask(Method::POST, "/favourites", json!({"name": name, "line": line})).await;
        assert_eq!((status, &made["favourite"]["line"]), (201, &json!(line)));
        ids.push(made["favourite"]["id"].as_i64().unwrap());
    }
    assert_eq!(p.ask(Method::POST, "/favourites", json!({"name": "Bad", "line": "a\nb"})).await.0, 400);
    assert_eq!(p.ask(Method::POST, "/favourites/reorder", json!({"ids": [ids[1], ids[0]]})).await.0, 204);
    assert_eq!(p.ask(Method::PATCH, &format!("/favourites/{}", ids[0]), json!({"name": "Renamed", "line": "xterm"})).await.0, 204);
    let expected = json!([{"id": ids[1], "name": "Two", "line": "cd /tmp && xeyes &"}, {"id": ids[0], "name": "Renamed", "line": "xterm"}]);
    assert_eq!(p.overview().await["favourites"], expected);
    assert_eq!(p.ask(Method::DELETE, &format!("/favourites/{}", ids[1]), json!({})).await.0, 204);
    assert_eq!(p.overview().await["favourites"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn a_line_waits_at_the_prompt_for_the_owner_to_send_it() {
    let p = Programs::start().await;
    let mut events = p.app.ws("/ws/events").await;
    let made = p.make(json!({"folder": p.tmp.path(), "line": "echo first; cat"})).await;
    // The pages are told that there is one to ask for.
    let told = async { while !matches!(events.next().await, Some(Ok(Message::Text(text))) if text.as_str() == r#"{"type":"programs"}"#) {} };
    tokio::time::timeout(Duration::from_secs(30), told).await.expect("the event `programs`");
    assert_eq!(made["folder"], p.tmp.path().to_str().unwrap());
    p.shows(pane(&made), "echo first; cat").await;
    assert!(!p.tmux.screen(pane(&made)).lines().any(|line| line == "first"), "it was not sent");
    p.tmux.run(&["send-keys", "-t", pane(&made), "Enter"]);
    p.shows(pane(&made), "\nfirst").await;
    assert_eq!(p.refused(id(&made), "line", json!({"line": "ls"})).await.0, 409, "cat is not a shell");
    p.tmux.run(&["send-keys", "-t", pane(&made), "C-c"]);
    let began = Instant::now();
    while p.refused(id(&made), "line", json!({"line": "echo $((40 + 2)) 'a  b'"})).await.0 == 409 {
        assert!(began.elapsed() < Duration::from_secs(30), "the prompt is back");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    p.shows(pane(&made), "echo $((40 + 2)) 'a  b'").await;
    // A shell without a line editor waits in the terminal's own read.
    for shell in ["dash", "bash --norc --noediting"] {
        let pane = pane(&made);
        p.tmux.run(&["respawn-pane", "-k", "-t", pane, shell]);
        let began = Instant::now();
        while p.refused(id(&made), "line", json!({"line": "sleep 100"})).await.0 == 409 {
            assert!(began.elapsed() < Duration::from_secs(30), "{shell} waits for a line");
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        p.shows(pane, "sleep 100").await;
        p.tmux.run(&["send-keys", "-t", pane, "Enter"]);
        wait_until("it runs", || p.tmux.run(&["display-message", "-p", "-t", pane, "#{pane_current_command}"]) == "sleep").await;
        assert_eq!(p.refused(id(&made), "line", json!({"line": "ls"})).await.0, 409, "{shell} runs something");
    }
    for bad in ["ls\nrm x", "", "a\u{1b}[31m"] {
        assert_eq!(p.refused(id(&made), "line", json!({"line": bad})).await.0, 400, "{bad:?}");
    }
    p.close(id(&made)).await;
}

#[tokio::test]
async fn a_terminal_keeps_its_display_when_others_attach_and_typing_there_is_noticed() {
    let p = Programs::start().await;
    // The tmux server has a display of somebody's `ssh -X`, which is not the workspace's.
    p.tmux.run(&["set-environment", "-g", "DISPLAY", "localhost:10.0"]);
    let made = p.make_on().await;
    let number = format!(":{}", made["display"]["number"]);
    // labdeck's own reader attaches to the session, with an environment of its own.
    let mut socket = p.app.ws(&format!("/ws/term?pane={}&mode=native", pane(&made).replace('%', "%25"))).await;
    let session = made["terminal"]["session"].as_str().unwrap();
    wait_until("the reader is attached", || !p.tmux.run(&["list-clients", "-t", session]).is_empty()).await;
    p.tmux.run(&["new-window", "-d", "-t", &format!("{session}:"), "-n", "more", "/bin/sh"]);
    let more = p.tmux.run(&["display-message", "-p", "-t", &format!("{session}:more"), "#{pane_id}"]);
    assert_eq!(p.says(&more, "echo $DISPLAY"), format!("{number}\n"));

    let control = p.app.state.workspaces.get(id(&made)).unwrap().control.clone();
    assert_eq!(control.last_typed(), None, "what a program or a line types is not the owner");
    socket.send(Message::Binary(b"l".to_vec().into())).await.unwrap();
    wait_until("typing is noticed", || control.last_typed().is_some()).await;
    // Begun at the shell's own prompt, until Enter.
    let shell = p.tmux.run(&["display-message", "-p", "-t", pane(&made), "#{pane_pid}"]).parse().unwrap();
    assert_eq!(control.begun(), Some(shell));
    socket.send(Message::Binary(b"\r".to_vec().into())).await.unwrap();
    wait_until("Enter is noticed", || control.begun().is_none()).await;
    p.close(id(&made)).await;
}

/// Each server learns PATH once. Serialize just that step so the agent tests
/// can run in parallel without finding one another's fake CLIs.
async fn with_agents(bin: &Path, folder: Option<&Path>) -> (Programs, Value) {
    static PATH_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _one = PATH_LOCK.lock().await;
    let path = std::env::var("PATH").unwrap();
    let fake = format!("{}:{path}", bin.display());
    std::env::set_var("PATH", &fake);
    let p = Programs::start().await;
    // A later new-window can get PATH from its tmux client, after the process
    // PATH below has been restored. Pin the fixture in every shell it opens.
    let bin = labdeck::workspaces::shell::quote(bin.to_str().unwrap());
    let shell = format!("export PATH={bin}:\"$PATH\" PS1='$PWD $ '; exec /bin/sh -i");
    p.tmux.run(&["set-option", "-g", "default-command", &shell]);
    let made = p.make_on().await;
    p.on(id(&made), "agent", json!({"kind": "claude", "folder": folder})).await;
    std::env::set_var("PATH", path);
    (p, made)
}

#[tokio::test]
async fn a_failed_switch_keeps_the_confirmed_agent_and_removes_only_the_provisional_pane() {
    use labdeck::workspaces::{agent::Kind, shell::quote, start_agent};
    let bin = tempfile::tempdir().unwrap();
    write_exec(bin.path(), "claude", "#!/bin/sh\ntouch \"$LABDECK_WORKSPACE/ready\"\nread -r reply\n");
    write_exec(bin.path(), "codex", r#"#!/bin/sh
echo $$ > "$LABDECK_WORKSPACE/started"
if [ -e "$LABDECK_WORKSPACE/fail" ]; then exit 42; fi
read -r reply
"#);
    let (p, made) = with_agents(bin.path(), None).await;
    let id = id(&made);
    let folder = p.folder(id);
    let old = p.until(id, |w| w["agent"]["alive"] == true && folder.join("ready").exists()).await;
    let pane = old["agent"]["pane"].as_str().unwrap();
    let expected = old["agent"]["version"].as_str().unwrap();
    p.tmux.run(&["split-window", "-d", "-t", pane, "/bin/sh"]);
    let panes = || p.tmux.run(&["list-panes", "-a", "-F", "#{pane_id} #{pane_pid} #{@labdeck_part}"]);
    let before = panes();
    let record = || std::fs::read(folder.join("workspace.json")).unwrap();
    let saved = record();
    let unchanged = async || {
        let now = &p.overview().await["workspaces"][0];
        assert_eq!(now["agent"], old["agent"]);
        assert_eq!(now["terminal"], old["terminal"]);
        assert_eq!(now["display"]["number"], old["display"]["number"]);
        assert_eq!(panes(), before);
        assert_eq!(record(), saved);
    };
    let switch = json!({"kind": "codex", "replace": true, "expected": expected});
    let started = folder.join("started");
    let exited = async || {
        let pid: u32 = std::fs::read_to_string(&started).unwrap().trim().parse().unwrap();
        wait_until("the provisional CLI exited", || {
            std::fs::read_to_string(format!("/proc/{pid}/stat")).map_or(true, |stat| !stat.contains("(codex)") || stat.contains(") Z "))
        }).await;
        std::fs::remove_file(&started).unwrap();
    };
    std::fs::write(folder.join("fail"), "").unwrap();
    assert_eq!(p.refused(id, "agent", switch.clone()).await, (409, "agent_start_failed".into()));
    assert!(started.exists(), "the failing CLI actually ran");
    unchanged().await;
    std::fs::remove_file(folder.join("fail")).unwrap();
    exited().await;

    // Block the atomic write even when the test runs as root.
    std::fs::create_dir(folder.join("workspace.tmp")).unwrap();
    assert_eq!(p.refused(id, "agent", switch).await.0, 500);
    assert!(started.exists());
    unchanged().await;
    std::fs::remove_dir(folder.join("workspace.tmp")).unwrap();
    exited().await;

    // Only this call goes through the shim. All other commands, including
    // cleanup, still go to the private, real tmux server.
    let mut state = p.app.state.clone();
    let workspace = state.workspaces.get(id).unwrap();
    let tmux = quote(common::tmux_bin().to_str().unwrap());
    let retire = format!("kill-pane -t {pane}");
    for (fail, launched) in [("@labdeck_part starting", false), ("Enter", false), ("@labdeck_part agent", true), (retire.as_str(), true)] {
        let shim = format!("#!/bin/sh\ncase \" $* \" in *\" {fail} \"*) exit 71;; esac\nexec {tmux} \"$@\"\n");
        state.tmux.bin = write_exec(bin.path(), "tmux-fault", &shim);
        let error = start_agent(&state, &workspace, Kind::Codex, None, Some(expected.into()), true).await.unwrap_err();
        assert_eq!(error.status.as_u16(), 500, "{fail}: {error:?}");
        assert_eq!(started.exists(), launched, "{fail}");
        unchanged().await;
        if launched {
            exited().await;
        }
    }
    // Hold promotion until the old CLI has returned to its prompt. The
    // switch must now be refused even though the new CLI started successfully.
    let gate = folder.join("promoting");
    let shim = format!(r#"#!/bin/sh
case " $* " in *" @labdeck_part agent "*)
  touch {}
  timeout 20 {tmux} -L {} wait-for proceed || exit 72;;
esac
exec {tmux} "$@"
"#, quote(gate.to_str().unwrap()), p.tmux.socket);
    state.tmux.bin = write_exec(bin.path(), "tmux-fault", &shim);
    let attempt = start_agent(&state, &workspace, Kind::Codex, None, Some(expected.into()), true);
    let (result, ended) = tokio::join!(attempt, async {
        wait_until("the new CLI is ready", || gate.exists()).await;
        p.tmux.run(&["send-keys", "-t", pane, "Enter"]);
        let ended = p.until(id, |w| w["agent"]["alive"] == false).await;
        p.tmux.run(&["wait-for", "-S", "proceed"]);
        ended
    });
    assert_eq!(result.unwrap_err().code, "agent_changed");
    assert_eq!(panes(), before);
    assert_eq!(record(), saved);
    exited().await;
    let path = format!("/workspaces/{id}/agent");
    assert_eq!(p.ask(Method::DELETE, &format!("{path}?expected={expected}"), json!({})).await.0, 409);
    let idle = ended["agent"]["version"].as_str().unwrap();
    // A half-written command belongs to the owner, even if it looks like a
    // prompt. Neither a new launch nor an idle close may clear or submit it.
    let draft = r#"echo preserved > "$LABDECK_WORKSPACE/draft" # $"#;
    p.tmux.run(&["send-keys", "-t", pane, "-l", draft]);
    p.shows(pane, "echo preserved").await;
    let reuse = json!({"kind": "codex", "expected": idle});
    assert_eq!(p.refused(id, "agent", reuse.clone()).await, (409, "agent_input_pending".into()));
    let close_idle = format!("{path}?expected={idle}");
    assert_eq!(p.ask(Method::DELETE, &close_idle, json!({})).await.1["error"], "agent_input_pending");
    assert!(!started.exists() && !folder.join("draft").exists());
    assert_eq!(record(), saved);
    p.tmux.run(&["send-keys", "-t", pane, "Enter"]);
    wait_until("the owner could still submit their own line", || std::fs::read_to_string(folder.join("draft")).is_ok_and(|s| s == "preserved\n")).await;
    // Even a different CLI in the reused shell must not start on a failed write.
    std::fs::create_dir(folder.join("workspace.tmp")).unwrap();
    assert_eq!(p.refused(id, "agent", reuse).await.0, 500);
    std::fs::remove_dir(folder.join("workspace.tmp")).unwrap();
    assert!(!started.exists());
    assert_eq!(record(), saved);
    assert_eq!(panes(), before);
    assert_eq!(p.ask(Method::DELETE, &format!("{path}?expected={idle}"), json!({})).await.0, 204);
    p.close(id).await;
}

#[tokio::test]
async fn an_agents_shell_is_used_again_after_a_run_in_another_folder() {
    let bin = tempfile::tempdir().unwrap();
    let there = tempfile::tempdir().unwrap();
    write_exec(bin.path(), "claude", "#!/bin/sh\npwd >> \"$LABDECK_WORKSPACE/folders\"\nread -r reply\n");
    let (p, made) = with_agents(bin.path(), None).await;
    let id = id(&made);
    let first = p.until(id, |w| w["agent"]["alive"] == true).await;
    let pane = first["agent"]["pane"].as_str().unwrap();
    let mut version = String::new();
    for folder in [Some(there.path()), None, Some(there.path())] {
        p.tmux.run(&["send-keys", "-t", pane, "Enter"]);
        version = p.until(id, |w| w["agent"]["alive"] == false).await["agent"]["version"].as_str().unwrap().into();
        p.on(id, "agent", json!({"kind": "claude", "folder": folder, "expected": version})).await;
        let now = p.until(id, |w| w["agent"]["alive"] == true).await;
        assert_eq!(now["agent"]["pane"], pane);
    }
    let folders = std::fs::read_to_string(p.folder(id).join("folders")).unwrap();
    assert_eq!(folders.lines().filter(|line| *line == there.path().to_str().unwrap()).count(), 2, "{folders}");
    p.tmux.run(&["send-keys", "-t", pane, "Enter"]);
    let ended = p.until(id, |w| w["agent"]["alive"] == false).await;
    assert_ne!(ended["agent"]["version"], version);
    let end = format!("/workspaces/{id}/agent?expected={}", ended["agent"]["version"].as_str().unwrap());
    assert_eq!(p.ask(Method::DELETE, &end, json!({})).await.0, 204);
    p.close(id).await;
}

#[tokio::test]
async fn losing_the_reply_after_kill_keeps_the_replacement_and_its_record() {
    use labdeck::workspaces::{agent::Kind, shell::quote, start_agent};
    let bin = tempfile::tempdir().unwrap();
    for cli in ["claude", "codex"] {
        write_exec(bin.path(), cli, "#!/bin/sh\nread -r reply\n");
    }
    let (p, made) = with_agents(bin.path(), None).await;
    let id = id(&made);
    let old = p.until(id, |w| w["agent"]["alive"] == true).await;
    let pane = old["agent"]["pane"].as_str().unwrap();
    let expected = old["agent"]["version"].as_str().unwrap();
    let mut state = p.app.state.clone();
    let workspace = state.workspaces.get(id).unwrap();
    let tmux = quote(common::tmux_bin().to_str().unwrap());
    let lost = bin.path().join("lost");
    let shim = format!(r#"#!/bin/sh
case " $* " in *" kill-pane -t {pane} "*)
    {tmux} "$@" || exit 72
    touch {}
    exit 71;;
esac
exec {tmux} "$@"
"#, quote(lost.to_str().unwrap()));
    state.tmux.bin = write_exec(bin.path(), "tmux-lost-reply", &shim);
    start_agent(&state, &workspace, Kind::Codex, None, Some(expected.into()), true).await.unwrap();
    assert!(lost.exists(), "the shim ran the real kill first");
    let now = &p.overview().await["workspaces"][0];
    assert_eq!(now["terminal"], made["terminal"]);
    assert_eq!(now["agent"]["kind"], "codex");
    assert_eq!(now["agent"]["alive"], true);
    let kept: Value = serde_json::from_slice(&std::fs::read(p.folder(id).join("workspace.json")).unwrap()).unwrap();
    assert_eq!(kept["agent_pane"], now["agent"]["pane"]);
    assert_eq!(kept["agent"], "codex");
    assert!(!p.tmux.run(&["list-panes", "-a", "-F", "#{pane_id}"]).lines().any(|id| id == pane));
    let end = format!("/workspaces/{id}/agent");
    assert_eq!(p.ask(Method::DELETE, &format!("{end}?expected={expected}"), json!({})).await.0, 409);
    // Change just the foreground job after the server checked /proc but
    // before tmux executes its conditional kill. The shell PID is unchanged.
    let current = now["agent"]["pane"].as_str().unwrap();
    let gate = bin.path().join("closing");
    let shim = format!(r#"#!/bin/sh
case " $* " in *" kill-pane -t {current} "*)
    touch {}
    timeout 20 {tmux} -L {} wait-for close-now || exit 72;;
esac
exec {tmux} "$@"
"#, quote(gate.to_str().unwrap()), p.tmux.socket);
    state.tmux.bin = write_exec(bin.path(), "tmux-delay-close", &shim);
    let close = labdeck::workspaces::end_agent(&state, &workspace, now["agent"]["version"].as_str().unwrap());
    let command = || p.tmux.run(&["display-message", "-p", "-t", current, "#{pane_current_command}"]);
    let (result, ()) = tokio::join!(close, async {
        wait_until("tmux reached the conditional kill", || gate.exists()).await;
        p.tmux.run(&["send-keys", "-t", current, "Enter"]);
        p.until(id, |w| w["agent"]["alive"] == false).await;
        p.tmux.run(&["send-keys", "-t", current, "sleep 60", "Enter"]);
        wait_until("the owner's job is in front", || command() == "sleep").await;
        p.tmux.run(&["wait-for", "-S", "close-now"]);
    });
    assert_eq!(result.unwrap_err().code, "agent_changed");
    assert_eq!(command(), "sleep");
    p.tmux.run(&["send-keys", "-t", current, "C-c"]);
    p.until(id, |w| w["agent"]["alive"] == false).await;
    // A hand-started command with the very same name must survive even a
    // confirmation made after that job became visible.
    p.tmux.run(&["send-keys", "-t", current, "codex", "Enter"]);
    let other = p.until(id, |w| w["agent"]["alive"] == true).await;
    let version = other["agent"]["version"].as_str().unwrap();
    assert_ne!(version, now["agent"]["version"].as_str().unwrap());
    assert_eq!(p.ask(Method::DELETE, &format!("{end}?expected={version}"), json!({})).await.0, 409);
    assert_eq!(p.refused(id, "agent", json!({"kind":"claude","replace":true,"expected":version})).await.0, 409);
    assert_eq!(p.overview().await["workspaces"][0]["agent"], other["agent"]);
    p.close(id).await;
}

#[tokio::test]
async fn an_agent_is_started_stopped_and_started_again_in_its_own_window() {
    // An agent that writes down how it was started and which keys it gets.
    let bin = tempfile::tempdir().unwrap();
    write_exec(
        bin.path(),
        "claude",
        &format!("#!/bin/sh\npwd > {0}/folder\nprintf '%s\\n' \"$@\" > {0}/args.new; mv {0}/args.new {0}/args\nstty -icanon -echo -isig\nwhile :; do k=$(dd bs=1 count=1 2>/dev/null | od -An -tx1); echo $k >> {0}/keys; [ \"$k\" = ' 71' ] && {{ stty sane; exit; }}; done\n", bin.path().display()),
    );
    // Keep the script as the foreground CLI. An exec of sleep is a different job.
    write_exec(bin.path(), "codex", &format!("#!/bin/sh\nprintf '%s\\n' \"$@\" > {0}/next.new; mv {0}/next.new {0}/next\nread -r reply\n", bin.path().display()));
    let folder = bin.path().join("it's a 칩; $(x)");
    std::fs::create_dir(&folder).unwrap();
    let (p, made) = with_agents(bin.path(), Some(&folder)).await;
    let agents = p.overview().await["agents"].clone();
    assert_eq!(agents[0], json!({"kind": "claude", "available": true, "path": bin.path().join("claude")}));
    let id = id(&made);
    assert_eq!(p.refused(id, "agent", json!({"kind": "claude", "folder": "/nowhere/at/all"})).await.0, 400);

    let args = wait_file(&bin.path().join("args"));
    assert_eq!(args.lines().take(2).collect::<Vec<_>>(), ["--mcp-config", p.folder(id).join("mcp.json").to_str().unwrap()]);
    assert_eq!(std::fs::read_to_string(bin.path().join("folder")).unwrap().trim_end(), folder.to_str().unwrap());
    let runs = p.until(id, |w| w["agent"]["alive"] == true).await;
    assert_eq!(runs["agent"]["kind"], "claude");
    assert_eq!(runs["agent"]["session"], runs["terminal"]["session"]);
    assert_ne!(runs["agent"]["window"], runs["terminal"]["window"]);
    assert_eq!(p.refused(id, "agent", json!({"kind": "claude"})).await.0, 409, "one runs already");

    // Stopped, it is sent Escape once, and that it is stopped outlasts labdeck.
    let keys = || std::fs::read_to_string(bin.path().join("keys")).unwrap_or_default();
    let paused = p.on(id, "control", json!({"paused": true})).await;
    assert_eq!(paused["control"], json!({"paused": true, "state": "idle", "what": null, "at": null, "used": null}));
    p.on(id, "control", json!({"paused": true})).await;
    wait_until("Escape arrives", || keys() == "1b\n").await;
    assert!(p.again().await.workspaces.get(id).unwrap().control.paused());
    p.on(id, "control", json!({"paused": false})).await;
    let control = p.app.state.workspaces.get(id).unwrap().control.clone();
    control.tell(Doing::Acting, Some("click 10 20".into()));
    let acting = p.until(id, |w| w["control"]["state"] == "acting").await;
    assert_eq!(acting["control"]["what"], "click 10 20");
    assert!(acting["control"]["at"].as_i64().is_some_and(|at| at > 0));

    // It ends by itself: the window stays, and is used by the next one.
    std::fs::remove_file(bin.path().join("args")).unwrap();
    p.tmux.run(&["send-keys", "-t", runs["agent"]["pane"].as_str().unwrap(), "q"]);
    let ended = p.until(id, |w| w["agent"]["alive"] == false).await;
    assert_eq!(ended["agent"]["pane"], runs["agent"]["pane"]);
    // Another job started after the AI exits must survive a switch.
    let terminal = ended["agent"]["pane"].as_str().unwrap();
    p.tmux.run(&["send-keys", "-t", terminal, "sleep 60", "Enter"]);
    let other = p.until(id, |w| w["agent"]["alive"] == true).await;
    assert_eq!(p.refused(id, "agent", json!({"kind":"codex","replace":true,"expected":other["agent"]["version"]})).await.0, 409);
    let end = format!("/workspaces/{id}/agent");
    let other_version = other["agent"]["version"].as_str().unwrap();
    assert_eq!(p.ask(Method::DELETE, &format!("{end}?expected={other_version}"), json!({})).await.0, 409);
    assert_eq!(p.ask(Method::DELETE, &end, json!({})).await.0, 409);
    assert_eq!(p.tmux.run(&["display-message", "-p", "-t", terminal, "#{pane_current_command}"]), "sleep");
    p.tmux.run(&["send-keys", "-t", terminal, "C-c"]);
    p.until(id, |w| w["agent"]["alive"] == false).await;
    p.on(id, "agent", json!({"kind": "claude"})).await;
    wait_file(&bin.path().join("args"));
    let again = p.until(id, |w| w["agent"]["alive"] == true).await;
    assert_eq!(again["agent"]["pane"], runs["agent"]["pane"]);

    // A pane the owner has opened beside it stays.
    let beside = p.tmux.run(&["split-window", "-d", "-P", "-F", "#{pane_id}", "-t", again["agent"]["pane"].as_str().unwrap(), "/bin/sh"]);
    let expected = again["agent"]["version"].as_str().unwrap();
    assert_ne!(expected, runs["agent"]["version"].as_str().unwrap(), "the agent restarted in the same pane");
    let first = runs["agent"]["version"].as_str().unwrap();
    assert_eq!(p.ask(Method::DELETE, &format!("{end}?expected={first}"), json!({})).await.0, 409);
    assert_eq!(p.refused(id, "agent", json!({"kind": "codex", "replace": true})).await.0, 409);
    assert_eq!(p.refused(id, "agent", json!({"kind": "codex", "replace": true, "expected": runs["agent"]["version"]})).await.0, 409);
    assert_eq!(p.refused(id, "agent", json!({"kind": "codex", "replace": true, "expected": expected, "folder": "/nowhere/at/all"})).await.0, 400);
    assert!(!bin.path().join("next").exists());

    // Two devices confirm the same change. Only the first may replace the agent. A delayed
    // confirmation of ending the previous agent must never end the new one.
    let switch = json!({"kind": "codex", "replace": true, "expected": expected});
    let (a, b) = tokio::join!(p.refused(id, "agent", switch.clone()), p.refused(id, "agent", switch));
    assert!(matches!((a.0, b.0), (200, 409) | (409, 200)), "{a:?} {b:?}");
    let args = wait_file(&bin.path().join("next"));
    assert_eq!(args.lines().count(), 6, "only per-session MCP options, no opening turn");
    assert!(args.contains("LABDECK_MCP_GUIDE") && args.contains(p.folder(id).to_str().unwrap()));
    let now = p.until(id, |w| w["agent"]["alive"] == true && w["agent"]["kind"] == "codex").await;
    assert_eq!(now["terminal"], made["terminal"]);
    assert_eq!(now["display"]["number"], made["display"]["number"]);
    assert_ne!(now["agent"]["pane"], again["agent"]["pane"]);
    assert!(!p.tmux.run(&["list-panes", "-a", "-F", "#{pane_id}"]).lines().any(|pane| pane == terminal));
    assert_eq!(p.ask(Method::DELETE, &format!("{end}?expected={expected}"), json!({})).await.0, 409);
    for path in [&end, &format!("{end}?expected=")] {
        let (status, error) = p.ask(Method::DELETE, path, json!({})).await;
        assert_eq!(status, 409);
        assert!(error["message"].as_str().unwrap().contains("새로고침"));
    }
    assert_eq!(p.overview().await["workspaces"][0]["agent"], now["agent"]);
    let current = now["agent"]["version"].as_str().unwrap();
    assert_eq!(p.ask(Method::DELETE, &format!("{end}?expected={current}"), json!({})).await.0, 204);
    let alone = p.until(id, |w| w["agent"].is_null()).await;
    assert!(p.tmux.run(&["list-panes", "-a", "-F", "#{pane_id}"]).lines().any(|pane| pane == beside));
    assert_eq!(alone["terminal"], made["terminal"]);
    p.close(id).await;
}

#[test]
fn codex_receives_workspace_instructions_at_mcp_initialization_without_a_model_call() {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let tmp = tempfile::tempdir().unwrap();
    let mut tool = Command::new(env!("CARGO_BIN_EXE_labdeck"))
        .args(["tool", "mcp"])
        .env("LABDECK_WORKSPACE", tmp.path())
        .env("LABDECK_MCP_GUIDE", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn().unwrap();
    writeln!(tool.stdin.take().unwrap(), "{}", json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}})).unwrap();
    let reply = tool.wait_with_output().unwrap();
    assert!(reply.status.success());
    let response: Value = serde_json::from_slice(&reply.stdout).unwrap();
    let guide = response["result"]["instructions"].as_str().unwrap();
    assert!(guide.starts_with("You share") && guide.contains("tool <name>") && !guide.contains("{tool}"));
}

#[tokio::test]
async fn a_workspace_can_have_any_name_and_its_folder_can_be_gone() {
    let p = Programs::start().await;
    p.tmux.run(&["new-session", "-d", "-s", "taken", "/bin/sh"]);
    let folder = p.tmp.path().join("내 폴더 #1;");
    std::fs::create_dir(&folder).unwrap();
    let made = p.make(json!({"folder": folder})).await;
    let id = id(&made);
    assert_eq!(p.until(id, |w| w["folder"] == folder.to_str().unwrap()).await["id"], id);
    let session = made["terminal"]["session"].as_str().unwrap();
    let address = format!("/workspaces/{id}");
    let rename = |name: &str| p.ask(Method::PATCH, &address, json!({"name": name}));
    for (name, in_tmux) in [("칩 v1.2: \"it's\"", "칩 v1_2_ \"it's\""), ("taken", "taken 2"), ("#{pid} #S;", "#{pid} #S;"), ("-x", "-x")] {
        let (status, renamed) = rename(name).await;
        assert_eq!((status, &renamed["name"]), (200, &json!(name)), "{renamed}");
        assert_eq!(p.tmux.run(&["display-message", "-p", "-t", session, "#{session_name}"]), in_tmux);
        assert_eq!(renamed["terminal"], made["terminal"], "it is found under every name");
    }
    for bad in ["", " ", "a\nb"] {
        assert_eq!(rename(bad).await.0, 400);
    }

    // Its session is ended elsewhere, and the folder it was in with it.
    assert_eq!(p.refused(id, "terminal", json!({})).await.0, 409, "it has one");
    p.tmux.run(&["kill-session", "-t", session]);
    std::fs::remove_dir(&folder).unwrap();
    let closed = p.until(id, |w| w["terminal"].is_null()).await;
    assert_eq!(closed["name"], "-x");
    assert_eq!(p.refused(id, "line", json!({"line": "ls"})).await.0, 409);
    assert_eq!(p.refused(id, "agent", json!({"kind": "claude"})).await.0, 409);
    p.until(id, |w| w["display"]["state"] == "on").await;
    let new = p.on(id, "terminal", json!({})).await;
    assert_eq!(new["folder"], p.app.state_dir.path().to_str().unwrap(), "the home, as the folder is gone");
    assert_eq!(new["display"], json!({"state": "on", "number": made["display"]["number"], "why": null}));
    p.close(id).await;
    assert_eq!(p.ask(Method::POST, "/workspaces", json!({"folder": folder})).await.0, 400);
    assert!(p.tmux.run(&["list-sessions", "-F", "#{session_name}"]).lines().eq(["base", "taken"]), "no session of anybody else's was closed");
}

#[tokio::test]
async fn labdeck_started_again_finds_a_display_that_was_just_starting() {
    let p = Programs::with(|dir| {
        let fake = make_fake_xpra(dir, "v6.2.2");
        Some(write_exec(dir, "slow-xpra", &format!("#!/bin/sh\n[ \"$1\" = start ] && sleep 3\nexec {} \"$@\"\n", fake.display())))
    })
    .await;
    let made = p.make(json!({})).await;
    let id = id(&made);
    wait_until("it is being started", || p.folder(id).join("session.json").exists()).await;
    let again = p.again().await;
    wait_until("the next labdeck has it", || again.workspaces.display(id).unwrap().session().is_some()).await;
    assert_eq!(again.workspaces.display(id).unwrap().session().unwrap().pid, p.session(id).pid);
    p.until(id, |w| w["display"]["state"] == "on").await;
    p.close(id).await;
    assert_eq!(processes_of(&p.folder(id)), [0; 0]);
}

#[tokio::test]
async fn twenty_workspaces_at_once_have_twenty_names_and_displays() {
    let p = Programs::start().await;
    let made = futures_util::future::join_all((0..20).map(|_| p.make(json!({})))).await;
    let mut names: Vec<&str> = made.iter().map(|w| w["name"].as_str().unwrap()).collect();
    names.sort();
    names.dedup();
    assert_eq!(names.len(), 20);
    let mut numbers = Vec::new();
    for workspace in &made {
        numbers.push(p.until(id(workspace), |w| w["display"]["state"] == "on").await["display"]["number"].as_u64().unwrap());
    }
    numbers.sort();
    numbers.dedup();
    assert_eq!(numbers.len(), 20);
    futures_util::future::join_all(made.iter().map(|workspace| p.close(id(workspace)))).await;
    assert_eq!(p.overview().await["workspaces"], json!([]));
    assert_eq!(p.tmux.run(&["list-sessions", "-F", "#{session_name}"]), "base");
    let left = p.app.state_dir.path().join("xpra");
    wait_until("nothing runs any more", || processes_of(&left).is_empty()).await;
}

#[tokio::test]
async fn the_old_shared_session_is_there_until_it_ends_and_never_again() {
    let p = Programs::start().await;
    assert_eq!(p.overview().await["old_session"], Value::Null);
    // As the last release left it: the file has no start times and holds a name for the pass.
    let dir = p.app.state_dir.path().join("xpra");
    std::fs::create_dir(&dir).unwrap();
    let number = p.app.state.config.xpra_displays;
    let sock = dir.join("xpra.sock");
    let mut old = std::process::Command::new(p.app.state.config.xpra.clone().unwrap()).args(["start", &format!(":{number}"), &format!("--bind={}", sock.display())]).spawn().unwrap();
    wait_until("the old one runs", || sock.exists()).await;
    let session = json!({"display": format!(":{number}"), "pid": old.id(), "xvfb_pid": null, "socket": sock, "xauthority": dir.join("xauthority"), "started_at": 1, "sharing": false});
    std::fs::write(dir.join("session.json"), session.to_string()).unwrap();

    let next = p.again().await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let mut config = (*next.config).clone();
    config.port = port;
    let instance = labdeck::config::prepare_state_dir(&config.state_dir).unwrap();
    let state = AppState::new(config, instance, p.app.clock.clone()).unwrap();
    app::start_background(&state);
    let served = state.clone();
    tokio::spawn(async move { axum::serve(listener, app::build(served)).await });
    wait_until("it is found", || state.workspaces.display("old").unwrap().session().is_some()).await;

    let on = |method: Method, path: &str| p.client.request(method, format!("http://127.0.0.1:{port}/api/programs{path}")).json(&json!({}));
    let overview: Value = on(Method::GET, "").send().await.unwrap().json().await.unwrap();
    assert_eq!(overview["old_session"], json!({"display": format!(":{number}"), "windows": []}));
    assert_eq!(overview["workspaces"], json!([]));
    let opened: Value = on(Method::POST, "/workspaces/old/open").json(&json!({"viewer": "page", "take": true})).send().await.unwrap().json().await.unwrap();
    let host = format!("{}.labdeck.localhost:{port}", opened["name"].as_str().unwrap());
    assert!(asked(&host, port, "GET", "/", "").await.starts_with("HTTP/1.1 200"));
    // A new workspace has another number.
    let made: Value = on(Method::POST, "/workspaces").send().await.unwrap().json().await.unwrap();
    assert_ne!(made["display"]["number"], number);

    assert_eq!(on(Method::DELETE, "/workspaces/old").send().await.unwrap().status(), 204);
    old.wait().unwrap();
    let overview: Value = on(Method::GET, "").send().await.unwrap().json().await.unwrap();
    assert_eq!(overview["old_session"], Value::Null);
    assert!(!dir.join("session.json").exists());
    assert_eq!(overview["workspaces"][0]["id"], made["id"], "the workspaces in the same folder are not touched");
    assert_eq!(on(Method::DELETE, &format!("/workspaces/{}", id(&made))).send().await.unwrap().status(), 204);
}

#[test]
fn an_xpra_that_no_longer_answers_holds_nobody_up() {
    use std::os::fd::AsRawFd;
    let tmp = tempfile::tempdir().unwrap();
    let sock = tmp.path().join("xpra.sock");
    let listener = std::os::unix::net::UnixListener::bind(&sock).unwrap();
    // As many wait to be taken as the socket has room for, and nobody takes them.
    unsafe { libc::listen(listener.as_raw_fd(), 0) };
    let _waiting = std::os::unix::net::UnixStream::connect(&sock).unwrap();
    let ticks = labdeck::xpra::start_ticks(std::process::id());
    let session = json!({"display": ":250", "pid": std::process::id(), "start_ticks": ticks, "xvfb_pid": null, "socket": sock, "xauthority": tmp.path().join("xauthority"), "started_at": 1});
    std::fs::write(tmp.path().join("session.json"), session.to_string()).unwrap();
    let session = labdeck::xpra::Session::read(tmp.path()).unwrap();
    let (tell, told) = std::sync::mpsc::channel();
    std::thread::spawn(move || tell.send(session.answers()));
    assert_eq!(told.recv_timeout(Duration::from_secs(30)), Ok(true), "it is there, and the question is answered at once");
}

/// Two workspaces with a real xpra: each program opens on the display of the terminal it was typed
/// in, whatever happens to labdeck, to an xpra or to an X server.
#[tokio::test(flavor = "multi_thread")]
async fn real_programs_open_in_their_own_workspace_and_outlive_labdeck_and_xpra() {
    // Set LABDECK_TEST_XPRA to an xpra that works here; without it the test is passed over.
    let real = PathBuf::from(std::env::var_os("LABDECK_TEST_XPRA").unwrap_or_default());
    if !real.is_file() {
        eprintln!("skipping real xpra integration test: LABDECK_TEST_XPRA is not set");
        return;
    }
    let p = Programs::with(|_| Some(real)).await;
    let (one, two) = (p.make_on().await, p.make_on().await);
    let xterm = |title: &str, more: &str| format!("/usr/bin/xterm -title {title} {more} -e sh -c 'echo $PPID > {}/{title}; exec sh' &", p.tmp.path().display());
    let run = |workspace: &Value, line: &str| {
        p.tmux.run(&["send-keys", "-t", pane(workspace), "-l", line]);
        p.tmux.run(&["send-keys", "-t", pane(workspace), "Enter"]);
    };
    run(&one, &xterm("first", ""));
    run(&two, &xterm("second", ""));
    for (workspace, title) in [(&one, "first"), (&two, "second")] {
        let told = p.until(id(workspace), |w| w["windows"].as_array().is_some_and(|all| all.len() == 1) && w["windows"][0]["pane"].is_string()).await;
        assert_eq!(told["windows"][0]["title"], title);
        assert_eq!(told["windows"][0]["class_name"], "xterm");
        assert_eq!(told["windows"][0]["pane"], workspace["terminal"]["pane"]);
        assert_eq!(told["windows"][0]["pid"].to_string(), std::fs::read_to_string(p.tmp.path().join(title)).unwrap().trim());
        p.until(id(workspace), |w| w["memory_bytes"].as_u64().unwrap() > 50_000_000).await;
    }

    // The X server lets in only who has the workspace's key, and the shared GPU is never opened.
    let session = p.session(id(&one));
    let looks = |xauthority: &Path| std::process::Command::new("xdpyinfo").env("DISPLAY", &session.display).env("XAUTHORITY", xauthority).output().unwrap().status.success();
    assert!(looks(&session.xauthority) && !looks(&p.session(id(&two)).xauthority) && !looks(Path::new("/dev/null")));
    match std::fs::read_dir(format!("/proc/{}/fd", session.pid)) {
        Ok(fds) => for fd in fds {
            match std::fs::read_link(fd.unwrap().path()) {
                Ok(file) => assert!(!file.to_string_lossy().contains("nvidia")),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => (), // closed meanwhile
                Err(e) => panic!("cannot inspect xpra descriptor: {e}"),
            }
        },
        // Xpra 7 protects its descriptors even from its owner. Keep that protection.
        // Only a machine with no NVIDIA driver can prove the same fact without them.
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
            let devices = std::fs::read_to_string("/proc/devices").unwrap();
            assert!(devices.contains("Character devices:") && !devices.contains("nvidia"), "cannot verify GPU isolation: {e}");
            let args = std::fs::read(format!("/proc/{}/cmdline", session.pid)).unwrap();
            for flag in ["--opengl=no", "--video-encoders=none", "--csc-modules=none"] {
                assert!(args.split(|b| *b == 0).any(|a| a == flag.as_bytes()), "missing {flag}");
            }
        }
        Err(e) => panic!("cannot inspect xpra descriptors: {e}"),
    }
    let page = asked(&p.opened(&p.client, id(&one)).await, p.app.port, "GET", "/index.html", "Accept: text/html\r\n").await;
    assert!(page.contains("/__labdeck/xpra-bridge.js"), "{page}");

    // labdeck starts again and has the windows again.
    let again = p.again().await;
    wait_until("the windows are found", || again.workspaces.display(id(&two)).unwrap().windows().iter().any(|window| window.title == "second")).await;

    // xpra is killed: the program lives on, and is there again at the same number, also when labdeck
    // had ended before it could note which X server is the session's.
    let mut noted: Value = serde_json::from_str(&std::fs::read_to_string(p.folder(id(&one)).join("session.json")).unwrap()).unwrap();
    noted["xvfb_pid"] = Value::Null;
    std::fs::write(p.folder(id(&one)).join("session.json"), noted.to_string()).unwrap();
    let kill = |pid: u32| assert_eq!(unsafe { libc::kill(pid as i32, libc::SIGKILL) }, 0);
    kill(session.pid);
    p.until(id(&one), |w| w["display"]["state"] == "off").await;
    p.on(id(&one), "display", json!({})).await;
    let back = p.until(id(&one), |w| w["display"]["state"] == "on" && w["windows"].as_array().is_some_and(|all| all.len() == 1)).await;
    assert_eq!((&back["display"]["number"], &back["windows"][0]["title"]), (&one["display"]["number"], &json!("first")));
    assert_ne!(p.session(id(&one)).pid, session.pid);

    // The X server is killed: its programs are gone, and the terminal's next one works again.
    kill(p.session(id(&one)).xvfb_pid.unwrap());
    p.until(id(&one), |w| w["display"]["state"] == "off").await;
    let began = Instant::now();
    loop {
        p.on(id(&one), "display", json!({})).await;
        let tried = p.until(id(&one), |w| w["display"]["state"] != "starting").await;
        if tried["display"]["state"] == "on" {
            break;
        }
        assert!(began.elapsed() < Duration::from_secs(60), "{tried}");
    }
    run(&one, &xterm("third", ""));
    let third = p.until(id(&one), |w| w["windows"].as_array().is_some_and(|all| all.len() == 1)).await;
    assert_eq!((&third["windows"][0]["title"], &third["display"]["number"]), (&json!("third"), &one["display"]["number"]));

    // A window is asked to close.
    p.on(id(&one), &format!("windows/{}/close", third["windows"][0]["wid"]), json!({})).await;
    p.until(id(&one), |w| w["windows"] == json!([])).await;
    assert_eq!(p.refused(id(&one), "windows/999/close", json!({})).await.0, 404);

    let numbers = [&one, &two].map(|workspace| workspace["display"]["number"].to_string());
    futures_util::future::join_all([&one, &two].map(|workspace| p.close(id(workspace)))).await;
    let left = p.app.state_dir.path().join("xpra");
    wait_until("nothing runs any more", || processes_of(&left).is_empty()).await;
    assert!(numbers.iter().all(|n| !Path::new(&format!("/tmp/.X{n}-lock")).exists()));
}

/// The commands an agent is told of are those of the program labdeck runs from, also when an update
/// has put another file in its place since labdeck was started.
#[tokio::test]
async fn the_commands_an_agent_is_told_of_work_in_its_window_and_in_the_terminal_after_an_update() {
    let tmp = tempfile::tempdir().unwrap();
    let _left = Leftovers(tmp.path().to_path_buf());
    let bin = tmp.path().join("a bin");
    std::fs::create_dir(&bin).unwrap();
    let program = bin.join("labdeck");
    std::fs::copy(env!("CARGO_BIN_EXE_labdeck"), &program).unwrap();
    // An agent that does what it was told: both ways, once.
    let agent = r#"#!/usr/bin/env python3
import json, os, re, subprocess, sys
out = {}
server = json.load(open(sys.argv[sys.argv.index('--mcp-config') + 1]))['mcpServers']['labdeck']
calls = [{'method': 'initialize', 'params': {}}, {'method': 'tools/call', 'params': {'name': 'shell', 'arguments': {}}}]
lines = ''.join(json.dumps({'jsonrpc': '2.0', 'id': i, **call}) + '\n' for i, call in enumerate(calls))
mcp = subprocess.Popen([server['command'], *server['args']], env={'PATH': os.environ['PATH'], **server['env']}, stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
mcp.stdin.write(lines); mcp.stdin.flush()
out['mcp'] = [json.loads(mcp.stdout.readline()) for _ in calls][1]['result']['content'][0]['text']
command = re.search('`(.*?) <name>`', sys.argv[sys.argv.index('--append-system-prompt') + 1]).group(1)
out['command'] = command
out['line'] = subprocess.run(command + ' shell', shell=True, capture_output=True, text=True).stdout
open(sys.argv[0] + '.new', 'w').write(json.dumps(out)); os.rename(sys.argv[0] + '.new', sys.argv[0] + '.said')
"#;
    write_exec(&bin, "claude", agent);
    let tmux = TestTmux::start();
    tmux.run(&["set-environment", "-g", "HOME", tmp.path().to_str().unwrap()]);
    tmux.run(&["set-environment", "-g", "PATH", &format!("{}:{}", bin.display(), std::env::var("PATH").unwrap())]);
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let state = tmp.path().join("state");
    let mut labdeck = std::process::Command::new(&program);
    labdeck.args(["serve", "--port", &port.to_string(), "--tmux-socket", &tmux.socket, "--state-dir", state.to_str().unwrap()]);
    labdeck.arg("--tmux").arg(common::tmux_bin()).arg("--xpra").arg(make_fake_xpra(tmp.path(), "v6.2.2"));
    labdeck.env("HOME", tmp.path()).env("PATH", format!("{}:{}", bin.display(), std::env::var("PATH").unwrap()));
    labdeck.env("LABDECK_XPRA_HTML", make_fake_html(tmp.path())).env("LABDECK_XPRA_LOGIN_ENV", "0").env("LABDECK_XPRA_DISPLAY_BASE", NUMBERS.fetch_add(50, Ordering::SeqCst).to_string());
    let mut labdeck = labdeck.stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn().unwrap();
    let url = |path: &str| format!("http://localhost:{port}/api{path}");
    let began = Instant::now();
    while reqwest::get(url("/health")).await.is_err() {
        assert!(began.elapsed() < Duration::from_secs(30), "labdeck does not start");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let code = std::process::Command::new(&program).args(["setup-code", "--state-dir", state.to_str().unwrap()]).output().unwrap();
    let code = String::from_utf8(code.stdout).unwrap();
    let code = code.lines().next().unwrap().trim_start_matches("Setup code: ").trim();
    let client = common::client();
    let signed = client.post(url("/auth/setup")).json(&json!({"code": code, "password": common::PASSWORD, "remember": true})).send().await.unwrap();
    let key = signed.headers()[common::KEY_HEADER].clone();
    let ask = |method: Method, path: String, body: Value| client.request(method, url(&format!("/programs{path}"))).header(common::KEY_HEADER, key.clone()).json(&body).send();
    let made: Value = ask(Method::POST, "/workspaces".into(), json!({})).await.unwrap().json().await.unwrap();
    let began = Instant::now();
    loop {
        let now: Value = ask(Method::GET, String::new(), json!({})).await.unwrap().json().await.unwrap();
        if now["workspaces"][0]["display"]["state"] == "on" {
            break;
        }
        assert!(began.elapsed() < Duration::from_secs(60), "{now}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }

    let fresh = bin.join(".labdeck.new");
    std::fs::copy(env!("CARGO_BIN_EXE_labdeck"), &fresh).unwrap();
    std::fs::rename(&fresh, &program).unwrap();
    let started = ask(Method::POST, format!("/workspaces/{}/agent", id(&made)), json!({"kind": "claude"})).await.unwrap();
    assert_eq!(started.status(), 200, "{}", started.text().await.unwrap());
    let said: Value = serde_json::from_str(&wait_file(&bin.join("claude.said"))).unwrap();
    assert_eq!(said["command"], format!("'{}' tool", program.display()));
    for way in ["mcp", "line"] {
        assert!(said[way].as_str().unwrap().contains("prompt"), "{said}");
    }
    let file = tmp.path().join("terminal");
    tmux.run(&["send-keys", "-t", pane(&made), "-l", &format!("{} windows > {1}.new 2>&1; mv {1}.new {1}", said["command"].as_str().unwrap(), file.display())]);
    tmux.run(&["send-keys", "-t", pane(&made), "Enter"]);
    // There is no real display here, and it is the workspace's tool part that says so.
    assert!(wait_file(&file).contains("the workspace's display"));
    assert_eq!(ask(Method::DELETE, format!("/workspaces/{}", id(&made)), json!({})).await.unwrap().status(), 204);
    labdeck.kill().unwrap();
    labdeck.wait().unwrap();
}

/// The agent's side of a workspace, with a real xpra: whatever happens to the workspace, its tools
/// work in it as it is then, and never leave a button pressed.
#[tokio::test(flavor = "multi_thread")]
async fn an_agents_tools_work_in_a_workspace_whatever_happens_to_it() {
    let real = PathBuf::from(std::env::var_os("LABDECK_TEST_XPRA").unwrap_or_default());
    if !real.is_file() {
        eprintln!("skipped: LABDECK_TEST_XPRA is not set");
        return;
    }
    let p = Programs::with(|_| Some(real)).await;
    let made = p.make_on().await;
    let id = id(&made);
    let xterm = |title: &str| format!("/usr/bin/xterm -geometry 80x24+20+20 -title {title} -e sh -c 'cat > {}/{title}' &", p.tmp.path().display());
    let typed = |title: &str| std::fs::read_to_string(p.tmp.path().join(title)).unwrap_or_default();
    // The agent starts a program with the terminal, sees it with no page connected, and types.
    assert!(p.tool_does(id, &["run", &xterm("first")]).await.contains("lines]"));
    p.tool_does(id, &["wait", "--window", "first"]).await;
    p.tool_does(id, &["click", "100", "100"]).await;
    p.tool_does(id, &["type", "one\n"]).await;
    wait_until("the text is there", || typed("first") == "one\n").await;
    let person = || Person::on(made["display"]["number"].as_u64().unwrap() as u32, &p.folder(id).join("xauthority"));

    // The last page goes with a button down: it is let go. One page of two does not do that.
    let (mac, ipad) = (p.page(id).await, p.page(id).await);
    let owner = person();
    owner.fake(4, 1, 0, 0);
    drop(mac);
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_ne!(owner.buttons(), 0);
    drop(ipad);
    wait_until("the button is let go", || owner.buttons() == 0).await;

    // Stopped by the owner, and let go on.
    p.on(id, "control", json!({"paused": true})).await;
    for args in [&["click", "50", "50"][..], &["type", "no"], &["run", "echo no"]] {
        let (done, text) = p.tool(id, args).await;
        assert!(!done && text.contains("멈춤 상태"), "{text}");
    }
    p.tool_does(id, &["look"]).await;
    p.on(id, "control", json!({"paused": false})).await;
    p.tool_does(id, &["look"]).await;
    p.tool_does(id, &["click", "100", "100"]).await;
    p.tool_does(id, &["type", "two\n"]).await;
    wait_until("the text is there", || typed("first") == "one\ntwo\n").await;
    p.until(id, |w| w["control"]["state"] == "idle").await;

    // In the middle of a drag; the page is told what the agent does.
    let drag: Vec<String> = ["drag", "--slow"].iter().map(|arg| arg.to_string()).chain((0..12).flat_map(|i| [(40 + 200 * (i % 2)).to_string(), "60".into()])).collect();
    let drag: Vec<&str> = drag.iter().map(String::as_str).collect();
    let look = |title: &'static str| p.tool_does(id, Vec::leak(vec!["wait", "--window", title]));
    let paused = async {
        p.until(id, |w| w["control"]["state"] == "acting" && w["control"]["what"].as_str().unwrap().starts_with("끌기")).await;
        wait_until("the drag has begun", || owner.buttons() != 0).await;
        p.on(id, "control", json!({"paused": true})).await;
        wait_until("the button is let go", || owner.buttons() == 0).await;
    };
    let ((done, text), ()) = tokio::join!(p.tool(id, &drag), paused);
    assert!(!done && text.contains("멈춤 상태") && text.contains("released"), "{text}");
    p.on(id, "control", json!({"paused": false})).await;

    // xpra dies and comes back, then the X server.
    unsafe { libc::kill(p.session(id).pid as i32, libc::SIGKILL) };
    p.until(id, |w| w["display"]["state"] == "off").await;
    assert!(p.tool_does(id, &["run", "echo $((40 + 2))"]).await.contains("42"));
    p.on(id, "display", json!({})).await;
    p.until(id, |w| w["display"]["state"] == "on").await;
    // What was clicked before xpra came back does not count.
    look("first").await;
    p.tool_does(id, &["click", "100", "100"]).await;
    p.tool_does(id, &["type", "three\n"]).await;
    wait_until("the text is there", || typed("first") == "one\ntwo\nthree\n").await;
    unsafe { libc::kill(p.session(id).xvfb_pid.unwrap() as i32, libc::SIGKILL) };
    p.until(id, |w| w["display"]["state"] == "off").await;
    let (done, text) = p.tool(id, &["click", "50", "50"]).await;
    assert!(!done && text.contains("does not answer"), "{text}");
    let began = Instant::now();
    while p.until(id, |w| w["display"]["state"] != "starting").await["display"]["state"] != "on" {
        assert!(began.elapsed() < Duration::from_secs(60));
        p.on(id, "display", json!({})).await;
    }

    // The terminal is closed elsewhere: nothing is typed anywhere, and the new one is used.
    p.tmux.run(&["kill-window", "-t", made["terminal"]["window"].as_str().unwrap()]);
    let closed = p.until(id, |w| w["terminal"].is_null()).await;
    assert_eq!(closed["display"]["state"], "on");
    assert!(!p.tool(id, &["run", "echo no"]).await.0);
    let new = p.on(id, "terminal", json!({})).await;
    // Its shell is starting.
    let began = Instant::now();
    while !p.tool(id, &["run", &xterm("second")]).await.0 {
        assert!(began.elapsed() < Duration::from_secs(30), "{}", p.tmux.screen(pane(&new)));
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    assert!(p.tool_does(id, &["run", "echo $TMUX_PANE"]).await.contains(pane(&new)));
    look("second").await;

    // labdeck was killed in a drag: the button it left down is up before a page is let in.
    let owner = person();
    owner.fake(4, 1, 0, 0);
    std::fs::write(p.folder(id).join("held"), "").unwrap();
    let again = p.again().await;
    let display = again.workspaces.display(id).unwrap();
    wait_until("the next labdeck has it", || display.session().is_some()).await;
    assert_eq!(owner.buttons(), 0);
    look("second").await;

    // labdeck ends, or the workspace is closed, in the middle of a drag.
    let ends = async {
        wait_until("the drag has begun", || owner.buttons() != 0).await;
        labdeck::workspaces::leave(&again).await;
        assert_eq!(owner.buttons(), 0);
    };
    let ((done, text), ()) = tokio::join!(p.tool(id, &drag), ends);
    assert!(!done && text.contains("released"), "{text}");
    let next = p.again().await;
    let display = next.workspaces.display(id).unwrap();
    wait_until("the next labdeck has it", || display.session().is_some()).await;
    look("second").await;
    let closes = async {
        wait_until("the drag has begun", || owner.buttons() != 0).await;
        labdeck::workspaces::close(&next, id).await.unwrap();
    };
    let ((done, _), ()) = tokio::join!(p.tool(id, &drag), closes);
    assert!(!done && !p.folder(id).exists());
    let left = p.app.state_dir.path().join("xpra");
    wait_until("nothing runs any more", || processes_of(&left).is_empty()).await;
}

/// The answer to a program's first size, coming after it asked for its second, left an xterm one
/// letter wide now and then. A size that is given is told by the change alone; one that changes
/// nothing has its answer all the same, for which the program waits.
#[tokio::test(flavor = "multi_thread")]
async fn a_program_that_asks_for_two_sizes_is_not_told_the_first_again() {
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::{ConfigureWindowAux, ConnectionExt, CreateWindowAux, EventMask, WindowClass};
    use x11rb::protocol::Event;

    let real = PathBuf::from(std::env::var_os("LABDECK_TEST_XPRA").unwrap_or_default());
    if !real.is_file() {
        eprintln!("skipping real xpra integration test: LABDECK_TEST_XPRA is not set");
        return;
    }
    let p = Programs::with(|_| Some(real)).await;
    let made = p.make_on().await;
    let session = p.session(id(&made));
    let list = std::process::Command::new("xauth").arg("-f").arg(&session.xauthority).args(["list", &session.display]).output().unwrap();
    let cookie = hex::decode(String::from_utf8_lossy(&list.stdout).split_whitespace().last().unwrap()).unwrap();
    let stream = std::os::unix::net::UnixStream::connect(format!("/tmp/.X11-unix/X{}", session.number().unwrap())).unwrap();
    let stream = x11rb::rust_connection::DefaultStream::from_unix_stream(stream).unwrap().0;
    let x = x11rb::rust_connection::RustConnection::connect_to_stream_with_auth_info(stream, 0, b"MIT-MAGIC-COOKIE-1".to_vec(), cookie).unwrap();

    let (window, root) = (x.generate_id().unwrap(), x.setup().roots[0].root);
    let hears = CreateWindowAux::new().event_mask(EventMask::STRUCTURE_NOTIFY);
    x.create_window(0, window, root, 0, 0, 1, 1, 0, WindowClass::INPUT_OUTPUT, 0, &hears).unwrap().check().unwrap();
    let mut told = Vec::new();
    // Each is asked for once the one before is there, as xterm does; the last is the size it has.
    for (width, height, by_xpra) in [(10, 17, false), (484, 316, false), (484, 316, true)] {
        x.configure_window(window, &ConfigureWindowAux::new().width(width).height(height)).unwrap().check().unwrap();
        wait_until("the size is answered", || {
            while let Some(event) = x.poll_for_event().unwrap() {
                if let Event::ConfigureNotify(event) = event {
                    told.push((u32::from(event.width), u32::from(event.height), event.response_type & 0x80 != 0));
                }
            }
            told.contains(&(width, height, by_xpra))
        })
        .await;
    }
    assert_eq!(told, [(10, 17, false), (484, 316, false), (484, 316, true)]);
    p.close(id(&made)).await;
}

/// The display was lost, and none comes up for the new terminal either.
#[tokio::test]
async fn an_agents_lines_go_to_the_new_terminal_also_without_a_display() {
    let p = Programs::with(|dir| {
        let fake = make_fake_xpra(dir, "v6.2.2");
        let breaks = format!("#!/bin/sh\n[ \"$1\" = start ] && [ -e {0}/broken ] && exit 1\nexec {1} \"$@\"\n", dir.display(), fake.display());
        Some(write_exec(dir, "breaking-xpra", &breaks))
    })
    .await;
    let made = p.make_on().await;
    let (id, number) = (id(&made), made["display"]["number"].as_u64().unwrap());
    let pane_of_run = async || {
        let (done, text) = p.tool(id, &["run", "echo at $TMUX_PANE"]).await;
        assert!(done, "{text}");
        text
    };
    assert!(pane_of_run().await.contains(pane(&made)));
    unsafe { libc::kill(p.session(id).pid as i32, libc::SIGKILL) };
    p.until(id, |w| w["display"]["state"] == "off").await;
    let lock = PathBuf::from(format!("/tmp/.X{number}-lock"));
    std::fs::write(&lock, format!("{:>10}\n", std::process::id())).unwrap();
    std::fs::write(p.tmp.path().join("broken"), "").unwrap();
    let new = p.ask(Method::POST, &format!("/workspaces/{id}/terminal"), json!({})).await;
    std::fs::remove_file(&lock).unwrap();
    assert_eq!(new.0, 200, "{}", new.1);
    let failed = p.until(id, |w| w["display"]["state"] == "failed").await;
    assert_ne!(pane(&failed), pane(&made));
    wait_until("its prompt", || p.tmux.screen(pane(&failed)).contains('$')).await;
    assert!(pane_of_run().await.contains(pane(&failed)));
    p.close(id).await;
}

#[tokio::test]
async fn a_number_somebody_else_took_is_not_changed_silently() {
    let p = Programs::start().await;
    let made = p.make_on().await;
    let (id, number) = (id(&made), made["display"]["number"].as_u64().unwrap());
    unsafe { libc::kill(p.session(id).pid as i32, libc::SIGKILL) };
    p.until(id, |w| w["display"]["state"] == "off").await;
    let lock = PathBuf::from(format!("/tmp/.X{number}-lock"));
    std::fs::write(&lock, format!("{:>10}\n", std::process::id())).unwrap();
    let refused = p.refused(id, "display", json!({})).await;
    let new = p.ask(Method::POST, &format!("/workspaces/{id}/terminal"), json!({})).await;
    std::fs::remove_file(&lock).unwrap();
    assert_eq!(refused.0, 409);
    assert_eq!(new.0, 200, "{}", new.1);
    let on = p.until(id, |w| w["display"]["state"] == "on").await;
    assert_ne!(on["display"]["number"], number);
    assert_ne!(on["terminal"]["pane"], made["terminal"]["pane"]);
    assert_eq!(p.says(pane(&on), "echo $DISPLAY"), format!(":{}\n", on["display"]["number"]));
    p.close(id).await;
}
