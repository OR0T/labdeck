//! Outside, a tool gets a tunnel of its own: the first one carries only the app's own name.
//! A stand-in plays `cloudflared` here.

mod common;

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use axum::routing::any;
use axum::Router;
use common::{spawn_app_with, TestApp};
use reqwest::header::{HOST, ORIGIN};
use serde_json::{json, Value};

const APP: &str = "four-made-up-words.trycloudflare.com";
const TOOL: &str = "words-for-the-tool.trycloudflare.com";

/// Notes what each run was started with, the settings file it was given with its mode, and
/// its pid; prints a name like `cloudflared`, and stays.
fn stand_in(dir: &Path) -> PathBuf {
    let script = dir.join("cloudflared");
    let body = format!(
        "#!/bin/sh\nhere=\"$(dirname \"$0\")\"\nconfig=\"\"\nnext=\"\"\nfor word in \"$@\"; do [ \"$next\" ] && config=\"$word\"; next=\"\"; [ \"$word\" = --config ] && next=1; done\n\
case \"$*\" in *http-host-header*|*--config*) name={TOOL}; echo \"$@\" >> \"$here/tool-asked\"; echo $$ >> \"$here/tool-pids\";; *) name={APP};; esac\n\
if [ \"$config\" ]; then echo \"$config\" > \"$here/tool-config-path\"; stat -c %a \"$config\" > \"$here/tool-config-mode\"; cat \"$config\" > \"$here/tool-config\"; fi\n\
echo \"INF |  https://$name  |\" >&2\necho \"INF Registered tunnel connection connIndex=0\" >&2\nexec sleep 1000\n"
    );
    std::fs::write(&script, body).unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    script
}

fn put(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// A tool of the user's listening on `port`, in the made-up /proc.
fn running(app: &TestApp, port: u16) {
    let me = unsafe { libc::getuid() };
    let proc_dir = app.proc_dir.path();
    put(&proc_dir.join("100/stat"), "100 (sunlight) S 1 100 100 0 -1 0 0 0 0 0 0 0 0 0 20 0 1 0 100 1000000 10 0 0\n");
    put(&proc_dir.join("100/status"), &format!("Name:\tsunlight\nUid:\t{me}\t{me}\t{me}\t{me}\n"));
    std::fs::create_dir_all(proc_dir.join("100/fd")).unwrap();
    let _ = std::os::unix::fs::symlink("socket:[11]", proc_dir.join("100/fd/3"));
    let line = format!("   0: 0100007F:{port:04X} 00000000:0000 0A 00000000:00000000 00:00000000 00000000  {me}        0 11 1 0000000000000000 100 0 0 10 0\n");
    put(&proc_dir.join("net/tcp"), &format!("head\n{line}"));
}

async fn tool() -> u16 {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move { axum::serve(listener, Router::new().route("/seen", any(|| async { "the tool" }))).await.unwrap() });
    port
}

/// An app whose door outside is open, a signed-in device and a running tool.
async fn outside(dir: &Path) -> (TestApp, reqwest::Client, u16) {
    outside_with(dir, Duration::ZERO).await
}

async fn outside_with(dir: &Path, door_wait: Duration) -> (TestApp, reqwest::Client, u16) {
    let program = stand_in(dir);
    let app = spawn_app_with(|config| {
        config.cloudflared = Some(program);
        config.door_wait = door_wait;
    })
    .await;
    let me = app.login().await;
    app.state.store.set_meta("totp_secret", &hex::encode(b"a key for the tests!")).unwrap();
    assert_eq!(me.post(app.url("/api/outside")).json(&json!({"on": true})).send().await.unwrap().status(), 200);
    for _ in 0..100 {
        if app.state.outside.name().is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let port = tool().await;
    running(&app, port);
    (app, me, port)
}

/// Asks for the tool as a page under the outside name does.
async fn ask(app: &TestApp, me: &reqwest::Client, port: u16) -> (u16, Value) {
    let answer = me.post(app.url("/api/relay/open")).header(HOST, APP).header(ORIGIN, format!("https://{APP}")).json(&json!({"port": port})).send().await.unwrap();
    (answer.status().as_u16(), answer.json().await.unwrap_or(Value::Null))
}

async fn opened(app: &TestApp, me: &reqwest::Client, port: u16) -> Value {
    for _ in 0..100 {
        let (status, answer) = ask(app, me, port).await;
        assert_eq!(status, 200, "{answer}");
        if answer["state"] == "on" {
            return answer;
        }
        assert_eq!(answer, json!({"state": "starting"}));
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the tool's tunnel never came up");
}

fn alive(dir: &Path) -> Vec<bool> {
    let pids = std::fs::read_to_string(dir.join("tool-pids")).unwrap_or_default();
    pids.lines().map(|pid| Path::new("/proc").join(pid.trim()).exists()).collect()
}

#[tokio::test]
async fn outside_a_tool_gets_a_tunnel_of_its_own_that_ends_at_its_relay_name() {
    let dir = tempfile::tempdir().unwrap();
    let (app, me, port) = outside(dir.path()).await;
    assert_eq!(opened(&app, &me, port).await, json!({"state": "on", "url": format!("https://{TOOL}")}));
    // Asked again, the same one is told; no second program is started.
    opened(&app, &me, port).await;
    assert_eq!(alive(dir.path()), [true]);

    // The tunnel hands every request to labdeck's own port under the tool's relay name. The name
    // holds the pass, and every account can read a program's command line: it is in a file
    // only the user can read, gone once the program has read it.
    let asked = std::fs::read_to_string(dir.path().join("tool-asked")).unwrap();
    assert!(!asked.contains(&format!("p{port}-")) && !asked.contains("labdeck.localhost"), "{asked}");
    let read = |name: &str| std::fs::read_to_string(dir.path().join(name)).unwrap_or_default();
    assert_eq!(read("tool-config-mode").trim(), "600");
    let config = read("tool-config");
    let host = config.lines().find_map(|line| line.strip_prefix("http-host-header: ")).unwrap_or_default().trim_matches('"').to_string();
    let host = host.as_str();
    assert!(host.starts_with(&format!("p{port}-")) && host.ends_with(&format!(".labdeck.localhost:{}", app.port)), "{config}");
    assert!(config.contains(&format!("url: \"http://127.0.0.1:{}\"", app.port)), "{config}");
    assert!(!Path::new(read("tool-config-path").trim()).exists(), "the file is taken away once read");

    // What comes through it: the relay name as Host, the tunnel's name as the page's origin.
    let bare = reqwest::Client::new();
    let through = |origin: &'static str| bare.post(app.url("/seen")).header(HOST, host).header(ORIGIN, origin).send();
    let own = through(Box::leak(format!("https://{TOOL}").into_boxed_str())).await.unwrap();
    assert_eq!((own.status().as_u16(), own.text().await.unwrap()), (200, "the tool".to_string()));
    assert_eq!(through("https://evil.example").await.unwrap().status(), 403);
    assert_eq!(through(Box::leak(format!("https://{APP}").into_boxed_str())).await.unwrap().status(), 403);

    // On the machine itself nothing changes: the relay name is told and no tunnel is made.
    let local: Value = me.post(app.url("/api/relay/open")).json(&json!({"port": port})).send().await.unwrap().json().await.unwrap();
    assert!(local["name"].as_str().is_some_and(|name| host.starts_with(name)), "{local}");
}

#[tokio::test]
async fn the_address_is_not_told_before_the_name_can_be_found() {
    // A browser that asks for a name too early is told there is none and remembers that for
    // a minute, showing an empty frame. So the server waits until the name is published; one
    // that never is (the stand-in's) is told after the longest wait.
    let dir = tempfile::tempdir().unwrap();
    let (app, me, port) = outside_with(dir.path(), Duration::from_millis(1200)).await;
    let asked = std::time::Instant::now();
    assert_eq!(ask(&app, &me, port).await.1, json!({"state": "starting"}));
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert_eq!(ask(&app, &me, port).await.1, json!({"state": "starting"}));
    opened(&app, &me, port).await;
    assert!(asked.elapsed() >= Duration::from_millis(1200), "{:?}", asked.elapsed());
}

#[tokio::test]
async fn a_tools_tunnel_ends_with_the_door_and_with_the_sign_in() {
    let dir = tempfile::tempdir().unwrap();
    let (app, me, port) = outside(dir.path()).await;
    opened(&app, &me, port).await;
    assert_eq!(me.post(app.url("/api/outside")).json(&json!({"on": false})).send().await.unwrap().status(), 200);
    for _ in 0..100 {
        if alive(dir.path()) == [false] {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(alive(dir.path()), [false]);
}

#[tokio::test]
async fn only_a_running_tool_of_a_signed_in_device_gets_one() {
    let dir = tempfile::tempdir().unwrap();
    let (app, me, port) = outside(dir.path()).await;
    assert_eq!(ask(&app, &me, port + 1).await.0, 404);
    let stranger = reqwest::Client::new();
    assert_eq!(ask(&app, &stranger, port).await.0, 401);
    assert!(!dir.path().join("tool-pids").exists());
}

#[tokio::test]
async fn a_tool_opens_though_tunnels_made_ahead_for_listed_tools_took_every_place() {
    let dir = tempfile::tempdir().unwrap();
    let (app, me, _) = outside(dir.path()).await;
    let mut ports = Vec::new();
    for _ in 0..6 {
        ports.push(tool().await);
    }
    let me_id = unsafe { libc::getuid() };
    let mut table = "head\n".to_string();
    for (n, port) in ports.iter().enumerate() {
        let inode = 20 + n;
        let _ = std::os::unix::fs::symlink(format!("socket:[{inode}]"), app.proc_dir.path().join(format!("100/fd/{inode}")));
        table += &format!("   0: 0100007F:{port:04X} 00000000:0000 0A 00000000:00000000 00:00000000 00000000  {me_id}        0 {inode} 1 0000000000000000 100 0 0 10 0\n");
    }
    put(&app.proc_dir.path().join("net/tcp"), &table);
    let ahead = |port: u16| me.post(app.url("/api/relay/open")).header(HOST, APP).header(ORIGIN, format!("https://{APP}")).json(&json!({"port": port, "ahead": true})).send();

    // The first is opened; the list asks for the others ahead, and there is no place for the fifth.
    opened(&app, &me, ports[0]).await;
    for port in &ports[1..4] {
        assert_eq!(ahead(*port).await.unwrap().status(), 200);
    }
    assert_eq!(ahead(ports[4]).await.unwrap().status(), 409);
    // Opened, it takes the place of one that was never opened.
    opened(&app, &me, ports[4]).await;
    opened(&app, &me, ports[5]).await;
    for _ in 0..100 {
        if alive(dir.path()).iter().filter(|alive| **alive).count() == 4 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let alive = alive(dir.path());
    assert!(alive.len() == 6 && alive[0] && alive.iter().filter(|alive| **alive).count() == 4, "{alive:?}");
}
