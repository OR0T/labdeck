//! The commands that keep labdeck running: supervise, stop, status.

mod common;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use common::tmux::TestTmux;
use futures_util::SinkExt;
use serde_json::{json, Value};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::Message;

const BIN: &str = env!("CARGO_BIN_EXE_labdeck");

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

struct Run {
    dir: tempfile::TempDir,
    port: u16,
    child: Child,
}

impl Run {
    fn state(&self) -> PathBuf {
        self.dir.path().join("state")
    }
    fn log(&self) -> PathBuf {
        self.dir.path().join("labdeck.log")
    }
    fn url(&self, path: &str) -> String {
        format!("http://localhost:{}{path}", self.port)
    }
    fn pid(&self, name: &str) -> Option<i32> {
        std::fs::read_to_string(self.state().join(name)).ok()?.trim().parse().ok()
    }
    fn labdeck(&self, args: &[&str]) -> std::process::Output {
        Command::new(BIN).args(args).arg("--state-dir").arg(self.state()).output().unwrap()
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        let _ = self.labdeck(&["stop"]);
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn supervise(tmux: &TestTmux, port: u16) -> Run {
    let dir = tempfile::tempdir().unwrap();
    let child = Command::new(BIN)
        .args(["supervise", "--port", &port.to_string(), "--tmux-socket", &tmux.socket])
        .arg("--tmux").arg(common::tmux_bin())
        .arg("--state-dir").arg(dir.path().join("state"))
        .arg("--claude-dir").arg(dir.path().join("claude"))
        .arg("--proc-dir").arg(dir.path().join("proc"))
        .arg("--log-file").arg(dir.path().join("labdeck.log"))
        // The server starts the tools it keeps from the account's home, none in an empty one,
        // and, with a site named, a Sunlight installed for every user.
        .env("HOME", dir.path())
        .env_remove("SUNLIGHT_SITE")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    Run { dir, port, child }
}

async fn healthy(url: &str) -> bool {
    matches!(reqwest::get(url).await, Ok(response) if response.status() == 200)
}

async fn wait_healthy(run: &Run, within: Duration) -> bool {
    let until = Instant::now() + within;
    while Instant::now() < until {
        if healthy(&run.url("/api/health")).await {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    false
}

fn alive(pid: i32) -> bool {
    // A killed child stays as a zombie until reaped; that is not alive.
    match std::fs::read_to_string(format!("/proc/{pid}/stat")) {
        Ok(stat) => !stat.rsplit(')').next().unwrap_or("").trim_start().starts_with('Z'),
        Err(_) => false,
    }
}

async fn wait_gone(pid: i32, within: Duration) -> bool {
    let until = Instant::now() + within;
    while Instant::now() < until {
        if !alive(pid) {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    false
}

#[tokio::test]
async fn supervise_restarts_serve_within_three_seconds() {
    let tmux = TestTmux::start();
    let run = supervise(&tmux, free_port());
    assert!(wait_healthy(&run, Duration::from_secs(10)).await, "never came up");
    let before = tmux.run(&["list-windows", "-a", "-F", "#{session_name} #{window_width}x#{window_height}"]);
    let first = run.pid("serve.pid").expect("serve.pid");
    assert!(run.pid("supervise.pid").is_some());

    Command::new("kill").args(["-9", &first.to_string()]).status().unwrap();
    assert!(wait_gone(first, Duration::from_secs(2)).await);
    assert!(wait_healthy(&run, Duration::from_secs(3)).await, "not back within three seconds");
    let second = run.pid("serve.pid").expect("serve.pid after restart");
    assert_ne!(first, second);
    assert_eq!(tmux.run(&["list-windows", "-a", "-F", "#{session_name} #{window_width}x#{window_height}"]), before);
    let log = std::fs::read_to_string(run.log()).unwrap();
    assert!(log.contains("restarting"), "{log}");
}

#[tokio::test]
async fn supervise_gives_up_after_five_quick_failures() {
    let tmux = TestTmux::start();
    let blocker = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let mut run = supervise(&tmux, blocker.local_addr().unwrap().port());
    let until = Instant::now() + Duration::from_secs(20);
    let status = loop {
        if let Some(status) = run.child.try_wait().unwrap() {
            break status;
        }
        assert!(Instant::now() < until, "still retrying after 20 seconds");
        tokio::time::sleep(Duration::from_millis(100)).await;
    };
    assert!(!status.success());
    let log = std::fs::read_to_string(run.log()).unwrap();
    assert!(log.contains("already in use"), "{log}");
    assert!(log.contains("giving up"), "{log}");
    assert_eq!(log.matches("already in use").count(), 5, "{log}");
    assert!(run.pid("supervise.pid").is_none(), "pid file left behind");
}

#[tokio::test]
async fn stop_ends_supervisor_and_server() {
    let tmux = TestTmux::start();
    let mut run = supervise(&tmux, free_port());
    assert!(wait_healthy(&run, Duration::from_secs(10)).await);
    let serve = run.pid("serve.pid").unwrap();
    let supervisor = run.pid("supervise.pid").unwrap();
    assert_eq!(supervisor, run.child.id() as i32);

    let out = run.labdeck(&["stop"]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let _ = run.child.wait();
    assert!(wait_gone(serve, Duration::from_secs(3)).await, "serve still running");
    assert!(!healthy(&run.url("/api/health")).await);
    assert!(run.pid("supervise.pid").is_none());
    assert!(run.pid("serve.pid").is_none());
    // The tmux sessions are not labdeck's to end.
    assert!(tmux.run(&["list-sessions"]).contains("base"));
}

#[tokio::test]
async fn stop_leaves_an_unrelated_process_alone() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    std::fs::create_dir_all(&state).unwrap();
    let mut bystander = Command::new("sleep").arg("30").spawn().unwrap();
    std::fs::write(state.join("supervise.pid"), bystander.id().to_string()).unwrap();
    std::fs::write(state.join("serve.pid"), bystander.id().to_string()).unwrap();

    let out = Command::new(BIN).arg("stop").arg("--state-dir").arg(&state).output().unwrap();
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains("not running"));
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(bystander.try_wait().unwrap().is_none(), "an unrelated process was signalled");
    assert!(!state.join("supervise.pid").exists(), "stale pid file kept");
    bystander.kill().unwrap();
    let _ = bystander.wait();
}

/// Answers every request like some other labdeck would.
fn impostor(instance: &'static str) -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { break };
            let mut buffer = [0u8; 1024];
            let _ = stream.read(&mut buffer);
            let body = format!(r#"{{"app":"labdeck","instance":"{instance}"}}"#);
            let _ = write!(stream, "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len());
        }
    });
    port
}

#[tokio::test]
async fn status_reports_only_this_installation() {
    let tmux = TestTmux::start();
    let run = supervise(&tmux, free_port());
    assert!(wait_healthy(&run, Duration::from_secs(10)).await);
    let port = run.port.to_string();
    let mine = run.labdeck(&["status", "--port", &port]);
    assert!(mine.status.success());
    let text = String::from_utf8_lossy(&mine.stdout).to_string();
    // The Windows app reads the first line (mac/src-tauri/src/windows-server.sh).
    assert!(text.lines().next().unwrap().starts_with(&format!("running on port {port} (pid ")), "{text}");

    let other = impostor("someone-else").to_string();
    let theirs = run.labdeck(&["status", "--port", &other]);
    assert!(!theirs.status.success());
    assert!(String::from_utf8_lossy(&theirs.stdout).starts_with("not running on port "));

    let nobody = run.labdeck(&["status", "--port", &free_port().to_string()]);
    assert!(!nobody.status.success());
    assert!(String::from_utf8_lossy(&nobody.stdout).starts_with("not running"));
}

#[test]
fn log_file_rotates_at_ten_megabytes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("logs/labdeck.log");
    let old = dir.path().join("logs/labdeck.log.1");
    let mut log = labdeck::supervise::RotatingLog::open(&path).unwrap();
    let line = [b'x'; 1023];
    let write_mb = |log: &mut labdeck::supervise::RotatingLog, megabytes: usize| {
        for _ in 0..megabytes * 1024 {
            log.line(&line).unwrap();
        }
    };
    write_mb(&mut log, 9);
    assert!(!old.exists());
    write_mb(&mut log, 2);
    assert!(old.exists());
    let size = |p: &Path| std::fs::metadata(p).unwrap().len();
    assert!(size(&old) <= 10 * 1024 * 1024 + 1024, "{}", size(&old));
    assert!(size(&path) < 2 * 1024 * 1024);
    // A second turn replaces the old file, so there are never more than two.
    write_mb(&mut log, 20);
    let names: Vec<_> = std::fs::read_dir(dir.path().join("logs")).unwrap().map(|e| e.unwrap().file_name()).collect();
    assert_eq!(names.len(), 2, "{names:?}");
    assert!(size(&old) + size(&path) <= 21 * 1024 * 1024);

    // Opening again continues the same file and still counts what was there.
    drop(log);
    let before = size(&path);
    let mut again = labdeck::supervise::RotatingLog::open(&path).unwrap();
    again.line(b"hello").unwrap();
    assert_eq!(size(&path), before + 6);
}

#[tokio::test]
async fn log_contains_no_secrets() {
    const PASSWORD: &str = "sup3r-secret-pass!";
    const TYPED: &str = "TYPED-IN-TERMINAL-9731";
    const SENT: &str = "MESSAGE-TO-CLAUDE-5512";
    let tmux = TestTmux::start();
    let run = supervise(&tmux, free_port());
    assert!(wait_healthy(&run, Duration::from_secs(10)).await);

    let out = run.labdeck(&["setup-code"]);
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    let code = text.lines().next().unwrap().trim_start_matches("Setup code: ").trim().to_string();
    let client = reqwest::Client::new();
    let origin = format!("http://localhost:{}", run.port);
    let setup = client
        .post(run.url("/api/auth/setup"))
        .header("origin", &origin)
        .json(&json!({"code": code, "password": PASSWORD, "remember": true}))
        .send()
        .await
        .unwrap();
    assert_eq!(setup.status(), 204);
    let cookie = setup.headers()["set-cookie"].to_str().unwrap().split(';').next().unwrap().to_string();
    let token = cookie.split('=').nth(1).unwrap().to_string();
    let key = setup.headers()["x-labdeck-key"].to_str().unwrap().to_string();

    let wrong = client.post(run.url("/api/auth/login")).header("origin", &origin).json(&json!({"password": "wr0ng-guess-pass"})).send().await.unwrap();
    assert_eq!(wrong.status(), 401);
    let login = client.post(run.url("/api/auth/login")).header("origin", &origin).json(&json!({"password": PASSWORD})).send().await.unwrap();
    assert_eq!(login.status(), 204);

    let snapshot: Value = client.get(run.url("/api/tmux")).header("cookie", &cookie).header("x-labdeck-key", &key).send().await.unwrap().json().await.unwrap();
    let pane = snapshot["sessions"][0]["windows"][0]["panes"][0]["id"].as_str().unwrap().to_string();
    let mut request = format!("ws://localhost:{}/ws/term?pane={}&mode=native&key={key}", run.port, pane.replace('%', "%25")).into_client_request().unwrap();
    request.headers_mut().insert("cookie", cookie.parse().unwrap());
    request.headers_mut().insert("origin", origin.parse().unwrap());
    let (mut ws, _) = tokio_tungstenite::connect_async(request).await.unwrap();
    ws.send(Message::Binary(format!("echo {TYPED}\r").into_bytes().into())).await.unwrap();
    let until = Instant::now() + Duration::from_secs(3);
    while !tmux.run(&["capture-pane", "-p", "-t", &pane]).contains(TYPED) {
        assert!(Instant::now() < until, "typed text never reached the pane");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    drop(ws);

    let message = client
        .post(run.url(&format!("/api/panes/{}/message", pane.replace('%', "%25"))))
        .header("cookie", &cookie)
        .header("x-labdeck-key", &key)
        .header("origin", &origin)
        .json(&json!({"text": SENT}))
        .send()
        .await
        .unwrap();
    assert_eq!(message.status(), 409, "no agent in the pane, so the message is refused");
    let _ = client.post(run.url("/api/auth/password")).header("cookie", &cookie).header("x-labdeck-key", &key).header("origin", &origin)
        .json(&json!({"current": PASSWORD, "new": "an0ther-secret-pass"})).send().await.unwrap();

    tokio::time::sleep(Duration::from_millis(300)).await;
    let log = std::fs::read_to_string(run.log()).unwrap();
    assert!(log.contains("listening"), "the log is being written: {log}");
    assert!(log.contains("failed sign-in"), "{log}");
    for secret in [PASSWORD, "wr0ng-guess-pass", "an0ther-secret-pass", token.as_str(), key.as_str(), TYPED, SENT, code.as_str(), &code.replace('-', "")] {
        assert!(!log.contains(secret), "the log contains a secret");
    }
}

/// A tmux client whose output nobody reads any more never ends by itself.
#[tokio::test]
async fn a_killed_server_leaves_no_tmux_clients_behind() {
    let tmux = TestTmux::start();
    tmux.run(&["new-session", "-d", "-s", "busy", "yes 0123456789012345678901234567890123456789"]);
    let mut run = supervise(&tmux, free_port());
    assert!(wait_healthy(&run, Duration::from_secs(10)).await, "never came up");
    let clients = || tmux.run(&["list-clients", "-F", "#{client_pid}"]).lines().map(|pid| pid.parse().unwrap()).collect::<Vec<i32>>();
    let until = Instant::now() + Duration::from_secs(5);
    while clients().len() < 2 && Instant::now() < until {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let before = clients();
    assert_eq!(before.len(), 2);
    // Stopped for a moment first, as on a machine out of memory, so that output is on its way
    // when it ends; and the supervisor before it, so that no other server comes.
    let server = run.pid("serve.pid").unwrap();
    Command::new("kill").args(["-STOP", &server.to_string()]).status().unwrap();
    tokio::time::sleep(Duration::from_millis(500)).await;
    run.child.kill().unwrap();
    Command::new("kill").args(["-9", &server.to_string()]).status().unwrap();
    for pid in before {
        assert!(wait_gone(pid, Duration::from_secs(3)).await, "tmux client {pid} is still there");
    }
}

/// A supervisor that runs an installed copy of labdeck and finds release 99.0.0 there, whose
/// program is `body`.
fn supervise_with_release(tmux: &TestTmux, body: &str, within: &str) -> (Run, PathBuf) {
    use labdeck::update::ASSET;
    use sha2::Digest;
    let dir = tempfile::tempdir().unwrap();
    let (bin, site) = (dir.path().join("bin"), dir.path().join("site"));
    std::fs::create_dir(&bin).unwrap();
    std::fs::create_dir(&site).unwrap();
    // Outside a build folder labdeck would look for Sunlight's releases too.
    std::fs::create_dir_all(dir.path().join(".config/labdeck")).unwrap();
    std::fs::write(dir.path().join(".config/labdeck/config.toml"), "sunlight = false\n").unwrap();
    let program = bin.join("labdeck");
    std::fs::copy(BIN, &program).unwrap();
    std::fs::write(site.join(ASSET), body.replace("{BIN}", BIN)).unwrap();
    let sum = hex::encode(sha2::Sha256::digest(std::fs::read(site.join(ASSET)).unwrap()));
    std::fs::write(site.join(format!("{ASSET}.sha256")), sum).unwrap();
    let link = |name: String| json!({"name": name, "browser_download_url": format!("file://{}/{name}", site.display())});
    let list = json!({"tag_name": "v99.0.0", "assets": [link(ASSET.into()), link(format!("{ASSET}.sha256"))]});
    std::fs::write(site.join("latest.json"), list.to_string()).unwrap();
    let port = free_port();
    let child = Command::new(&program)
        .args(["supervise", "--port", &port.to_string(), "--tmux-socket", &tmux.socket])
        .arg("--tmux").arg(common::tmux_bin())
        .arg("--state-dir").arg(dir.path().join("state"))
        .arg("--claude-dir").arg(dir.path().join("claude"))
        .arg("--proc-dir").arg(dir.path().join("proc"))
        .arg("--log-file").arg(dir.path().join("labdeck.log"))
        .env("HOME", dir.path())
        .env_remove("SUNLIGHT_SITE")
        .env("LABDECK_UPDATE_URL", format!("file://{}/latest.json", site.display()))
        .env("LABDECK_UPDATE_AFTER", "1")
        .env("LABDECK_UPDATE_WITHIN", within)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    (Run { dir, port, child }, program)
}

async fn wait_log(run: &Run, text: &str) -> String {
    let until = Instant::now() + Duration::from_secs(30);
    loop {
        let log = std::fs::read_to_string(run.log()).unwrap_or_default();
        if log.contains(text) {
            return log;
        }
        assert!(Instant::now() < until, "no '{text}' in {log}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[tokio::test]
async fn a_release_that_does_not_come_up_gives_way_to_the_version_before() {
    // One ends at once, the other stays and never answers.
    for (serve, why) in [("exit 3", "it ended"), ("exec sleep 60", "did not answer within 6 seconds")] {
        let tmux = TestTmux::start();
        let body = format!("#!/bin/sh\n[ \"$1\" = --version ] && {{ echo labdeck 99.0.0; exit; }}\n{serve}\n");
        let (mut run, program) = supervise_with_release(&tmux, &body, "6");
        let log = wait_log(&run, "the previous version is back").await;
        assert!(log.contains("took release 99.0.0") && log.contains(why), "{log}");
        assert!(wait_healthy(&run, Duration::from_secs(10)).await, "the old one is not back: {log}");
        assert!(run.child.try_wait().unwrap().is_none(), "the supervisor ended");
        assert_eq!(std::fs::read(&program).unwrap(), std::fs::read(BIN).unwrap());
        assert_eq!(std::fs::read_dir(program.parent().unwrap()).unwrap().count(), 1);
        assert_eq!(labdeck::update::refused(&run.state()).as_deref(), Some("99.0.0"));
    }
}

#[tokio::test]
async fn a_release_that_answers_takes_over_the_supervisor() {
    let tmux = TestTmux::start();
    // The real server under another version; as a supervisor it only says that it was started.
    let body = "#!/bin/sh\ncase \"$1\" in\n--version) echo labdeck 99.0.0;;\nsupervise) touch \"$HOME/over\"; exec sleep 60;;\n*) exec {BIN} \"$@\";;\nesac\n";
    let (mut run, program) = supervise_with_release(&tmux, body, "25");
    let log = wait_log(&run, "handing over to it").await;
    assert!(!log.contains("previous version is back"), "{log}");
    let until = Instant::now() + Duration::from_secs(5);
    while !run.dir.path().join("over").exists() {
        assert!(Instant::now() < until, "the new supervisor was not started");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(run.child.try_wait().unwrap().is_none(), "it runs in the same process");
    assert_eq!(std::fs::read_dir(program.parent().unwrap()).unwrap().count(), 1, "the old program is not kept");
    assert_eq!(labdeck::update::refused(&run.state()), None);
}
