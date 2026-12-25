//! An address outside for as long as the owner wants one: a quick tunnel of `cloudflared`,
//! started and stopped from the settings. A stand-in plays `cloudflared` here.

mod common;

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use common::{spawn_app_with, TestApp};
use reqwest::header::HOST;
use serde_json::{json, Value};

const NAME: &str = "four-made-up-words.trycloudflare.com";

/// Says what it was started with and who it is, prints what `cloudflared` prints, and stays.
fn stand_in(dir: &Path, says: &str) -> PathBuf {
    let script = dir.join("cloudflared");
    let body = format!("#!/bin/sh\necho \"$@\" > \"$(dirname \"$0\")/asked\"\necho $$ > \"$(dirname \"$0\")/pid\"\n{says}\n");
    std::fs::write(&script, body).unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    script
}

fn running(dir: &Path) -> String {
    stand_in(dir, &format!("echo '2027-01-01T00:00:00Z INF |  https://{NAME}  |' >&2\nexec sleep 1000"))
        .to_string_lossy()
        .into_owned()
}

async fn app_with(program: Option<PathBuf>, app_added: bool) -> (TestApp, reqwest::Client) {
    let app = spawn_app_with(|config| config.cloudflared = program).await;
    let me = app.login().await;
    if app_added {
        app.state.store.set_meta("totp_secret", &hex::encode(b"a key for the tests!")).unwrap();
    }
    (app, me)
}

async fn outside(app: &TestApp, me: &reqwest::Client) -> Value {
    me.get(app.url("/api/outside")).send().await.unwrap().json().await.unwrap()
}

async fn turn(app: &TestApp, me: &reqwest::Client, on: bool) -> reqwest::Response {
    me.post(app.url("/api/outside")).json(&json!({"on": on})).send().await.unwrap()
}

async fn until(app: &TestApp, me: &reqwest::Client, state: &str) -> Value {
    for _ in 0..100 {
        let now = outside(app, me).await;
        if now["state"] == state {
            return now;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("never {state}: {}", outside(app, me).await);
}

fn alive(dir: &Path) -> bool {
    let pid = std::fs::read_to_string(dir.join("pid")).unwrap();
    Path::new("/proc").join(pid.trim()).exists()
}

async fn health(app: &TestApp, host: &str) -> u16 {
    app.client.get(app.url("/api/health")).header(HOST, host).send().await.unwrap().status().as_u16()
}

#[tokio::test]
async fn the_door_outside_is_closed_until_the_owner_opens_it() {
    let dir = tempfile::tempdir().unwrap();
    let (app, me) = app_with(Some(PathBuf::from(running(dir.path()))), false).await;
    assert_eq!(app.client.get(app.url("/api/outside")).send().await.unwrap().status(), 401);
    assert_eq!(outside(&app, &me).await, json!({"available": true, "state": "off", "address": null}));
    // Without an authenticator app nobody could sign in there: it does not open.
    let refused = turn(&app, &me, true).await;
    assert_eq!(refused.status(), 409);
    assert_eq!(refused.json::<Value>().await.unwrap()["error"], "code_not_set");
    assert!(!dir.path().join("asked").exists());

    // Where there is no `cloudflared` the screen says so.
    let (bare, me) = app_with(None, true).await;
    assert_eq!(outside(&bare, &me).await["available"], false);
    assert_eq!(turn(&bare, &me, true).await.status(), 409);
}

#[tokio::test]
async fn opened_the_server_answers_under_the_name_it_was_given_and_closed_no_more() {
    let dir = tempfile::tempdir().unwrap();
    let (app, me) = app_with(Some(PathBuf::from(running(dir.path()))), true).await;
    assert_eq!(health(&app, NAME).await, 403);
    assert_eq!(turn(&app, &me, true).await.status(), 200);
    let open = until(&app, &me, "on").await;
    assert_eq!(open["address"], format!("https://{NAME}"));
    // `labdeck status` reads the address from here, for someone on the server's terminal.
    let noted = app.state_dir.path().join("outside-address");
    assert_eq!(std::fs::read_to_string(&noted).unwrap().trim(), format!("https://{NAME}"));
    assert_eq!(health(&app, NAME).await, 200);
    assert_eq!(health(&app, "other-made-up-words.trycloudflare.com").await, 403);
    let asked = std::fs::read_to_string(dir.path().join("asked")).unwrap();
    assert_eq!(asked.trim(), format!("tunnel --no-autoupdate --url http://127.0.0.1:{}", app.port));
    // Asked again it is the same door, not a second one.
    assert_eq!(turn(&app, &me, true).await.json::<Value>().await.unwrap()["address"], format!("https://{NAME}"));
    assert!(alive(dir.path()));

    // Someone signed in outside may close it behind them, and it is closed at once.
    let closed = me.post(app.url("/api/outside")).json(&json!({"on": false})).send().await.unwrap();
    assert_eq!(closed.json::<Value>().await.unwrap(), json!({"available": true, "state": "off", "address": null}));
    assert_eq!(health(&app, NAME).await, 403);
    assert!(!noted.exists());
    for _ in 0..100 {
        if !alive(dir.path()) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the tunnel was left running");
}

#[tokio::test]
async fn a_tunnel_that_ends_closes_the_door_and_says_so() {
    let dir = tempfile::tempdir().unwrap();
    let program = stand_in(dir.path(), &format!("echo 'INF |  https://{NAME}  |' >&2\nsleep 0.3\necho 'ERR no way out' >&2\nexit 1"));
    let (app, me) = app_with(Some(program), true).await;
    turn(&app, &me, true).await;
    until(&app, &me, "on").await;
    let ended = until(&app, &me, "failed").await;
    assert_eq!(ended["address"], Value::Null);
    assert!(!app.state_dir.path().join("outside-address").exists());
    assert_eq!(health(&app, NAME).await, 403);
    // What the program said is not handed on: it may name things on this machine.
    assert!(!ended.to_string().contains("no way out"));

    // One that never gets an address is given up on.
    let dir = tempfile::tempdir().unwrap();
    let (app, me) = app_with(Some(stand_in(dir.path(), "echo 'ERR cannot connect' >&2\nexit 1")), true).await;
    turn(&app, &me, true).await;
    until(&app, &me, "failed").await;
}

#[tokio::test]
async fn a_name_set_for_good_leaves_no_tunnel_to_start() {
    let dir = tempfile::tempdir().unwrap();
    let program = PathBuf::from(running(dir.path()));
    let app = spawn_app_with(|config| {
        config.cloudflared = Some(program);
        config.public_host = Some("deck.example.com".into());
    })
    .await;
    let me = app.login().await;
    assert_eq!(outside(&app, &me).await, json!({"available": false, "state": "fixed", "address": "https://deck.example.com"}));
    assert_eq!(turn(&app, &me, true).await.status(), 409);
}

/// A stand-in that notes every start in `starts`, gets its name and stays.
fn counted(dir: &Path) -> PathBuf {
    stand_in(dir, &format!("echo $$ >> \"$(dirname \"$0\")/starts\"\necho 'INF |  https://{NAME}  |' >&2\nexec sleep 1000"))
}

fn starts(dir: &Path) -> Vec<i32> {
    std::fs::read_to_string(dir.join("starts")).unwrap_or_default().lines().filter_map(|line| line.trim().parse().ok()).collect()
}

/// The same server again, on the same state: as labdeck is after a restart. Nobody has signed in
/// to it yet.
async fn again(program: &Path, state_dir: &Path) -> TestApp {
    let (program, state_dir) = (program.to_path_buf(), state_dir.to_path_buf());
    spawn_app_with(|config| {
        config.cloudflared = Some(program);
        config.state_dir = state_dir;
    })
    .await
}

/// The door's state as the server has it, asked of nobody signed in.
async fn by_itself(app: &TestApp, state: &str) -> Option<String> {
    for _ in 0..100 {
        let (phase, address) = app.state.outside.report();
        if phase == state {
            return address;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("never {state}: {:?}", app.state.outside.report());
}

#[tokio::test]
async fn a_door_left_open_opens_again_with_the_next_server_and_one_closed_does_not() {
    let dir = tempfile::tempdir().unwrap();
    let program = counted(dir.path());
    let (first, me) = app_with(Some(program.clone()), true).await;
    turn(&first, &me, true).await;
    until(&first, &me, "on").await;
    assert_eq!(starts(dir.path()).len(), 1);

    // The next one opens the door by itself, before anyone signs in.
    let second = again(&program, first.state_dir.path()).await;
    assert_eq!(by_itself(&second, "on").await, Some(format!("https://{NAME}")));
    assert_eq!(starts(dir.path()).len(), 2);
    let noted = first.state_dir.path().join("outside-address");
    assert_eq!(std::fs::read_to_string(&noted).unwrap().trim(), format!("https://{NAME}"));

    // Closed by the owner, it stays closed.
    let me = second.login_again().await;
    turn(&second, &me, false).await;
    let third = again(&program, first.state_dir.path()).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(third.state.outside.report().0, "off");
    assert_eq!(starts(dir.path()).len(), 2);

    // Without an authenticator app it is not opened again either: nobody could sign in there.
    let me = third.login_again().await;
    assert_eq!(turn(&third, &me, true).await.status(), 200);
    by_itself(&third, "on").await;
    third.state.store.delete_meta("totp_secret").unwrap();
    let fourth = again(&program, first.state_dir.path()).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(fourth.state.outside.report().0, "off");
    assert_eq!(starts(dir.path()).len(), 3);
}

const BIN: &str = env!("CARGO_BIN_EXE_labdeck");

/// `labdeck serve` run as the supervisor runs it, in a home of its own.
struct Serve {
    child: std::process::Child,
    log: PathBuf,
}

impl Serve {
    fn start(home: &Path, program: &Path, socket: &str, n: u32) -> Serve {
        let log = home.join(format!("serve-{n}.log"));
        let child = std::process::Command::new(BIN)
            .args(["serve", "--port", "0", "--tmux-socket", socket])
            .arg("--tmux").arg(common::tmux_bin())
            .arg("--state-dir").arg(home.join("state"))
            .arg("--claude-dir").arg(home.join("claude"))
            .env("HOME", home)
            .env("LABDECK_CLOUDFLARED", program)
            .env_remove("SUNLIGHT_SITE")
            .env_remove("LABDECK_CONFIG")
            .env_remove("LABDECK_PUBLIC_HOST")
            .stdout(std::process::Stdio::null())
            .stderr(std::fs::File::create(&log).unwrap())
            .spawn()
            .unwrap();
        Serve { child, log }
    }

    fn said(&self) -> String {
        std::fs::read_to_string(&self.log).unwrap_or_default()
    }

    async fn wait_to_say(&self, text: &str) {
        for _ in 0..200 {
            if self.said().contains(text) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("never said '{text}': {}", self.said());
    }

    async fn stop(mut self, signal: &str) {
        std::process::Command::new("kill").args([signal, &self.child.id().to_string()]).status().unwrap();
        let _ = self.child.wait();
    }
}

impl Drop for Serve {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

async fn started(dir: &Path, count: usize) {
    for _ in 0..200 {
        if starts(dir).len() >= count {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("started {} times, not {count}", starts(dir).len());
}

fn still_up(pid: i32) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|stat| !stat.rsplit(')').next().unwrap_or("").trim_start().starts_with('Z'))
}

/// Ends the stand-ins this test started that still run.
struct Stand(PathBuf);

impl Drop for Stand {
    fn drop(&mut self) {
        for pid in starts(&self.0) {
            if std::fs::read_to_string(format!("/proc/{pid}/comm")).is_ok_and(|comm| comm.trim() == "sleep") {
                let _ = std::process::Command::new("kill").arg(pid.to_string()).stderr(std::process::Stdio::null()).status();
            }
        }
    }
}

#[tokio::test]
async fn labdeck_serve_opens_the_door_again_however_the_last_one_stopped() {
    let dir = tempfile::tempdir().unwrap();
    let _stand = Stand(dir.path().to_path_buf());
    let program = counted(dir.path());
    let home = tempfile::tempdir().unwrap();
    let socket = common::tmux::TestTmux::unstarted();
    // The owner opens the door from the page of the server that runs before.
    let state_dir = home.path().join("state");
    let before = spawn_app_with(|config| {
        config.cloudflared = Some(program.clone());
        config.state_dir = state_dir;
    })
    .await;
    let me = before.login().await;
    before.state.store.set_meta("totp_secret", &hex::encode(b"a key for the tests!")).unwrap();
    assert_eq!(turn(&before, &me, true).await.status(), 200);
    started(dir.path(), 1).await;
    // That server is gone, and its tunnel with it; it takes its note away before the next starts.
    std::process::Command::new("kill").arg(starts(dir.path())[0].to_string()).status().unwrap();
    for _ in 0..100 {
        if before.state.outside.report().0 == "failed" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(before.state.outside.report().0, "failed");

    let serve = Serve::start(home.path(), &program, &socket.socket, 1);
    started(dir.path(), 2).await;
    serve.wait_to_say("access from outside was open when labdeck stopped; opened it again").await;
    let note = home.path().join("state/outside-address");
    for _ in 0..100 {
        if note.exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(std::fs::read_to_string(&note).unwrap().trim(), format!("https://{NAME}"));

    // Stopped as the supervisor stops it, its tunnel ends with it, and the next opens one again.
    serve.stop("-TERM").await;
    let gone = starts(dir.path())[1];
    for _ in 0..100 {
        if !still_up(gone) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(!still_up(gone), "the tunnel outlived its server");
    let serve = Serve::start(home.path(), &program, &socket.socket, 2);
    started(dir.path(), 3).await;

    // So after a crash.
    serve.stop("-KILL").await;
    let serve = Serve::start(home.path(), &program, &socket.socket, 3);
    started(dir.path(), 4).await;
    serve.stop("-TERM").await;

    // Closed by the owner, it stays closed.
    assert_eq!(turn(&before, &me, false).await.status(), 200);
    let serve = Serve::start(home.path(), &program, &socket.socket, 4);
    serve.wait_to_say("listening on 127.0.0.1").await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(starts(dir.path()).len(), 4);
    assert!(!serve.said().contains("opened it again"));
}

/// A state where the owner left the door open, with an authenticator app added.
fn left_open() -> tempfile::TempDir {
    let state = tempfile::tempdir().unwrap();
    let store = labdeck::store::Store::open(state.path()).unwrap();
    store.set_meta("totp_secret", &hex::encode(b"a key for the tests!")).unwrap();
    labdeck::outside::want(&store, true).unwrap();
    state
}

/// A stand-in that cannot get out the first `fails` times it is started.
fn failing(dir: &Path, fails: u32) -> PathBuf {
    let starts = dir.join("starts");
    stand_in(
        dir,
        &format!(
            "echo $$ >> '{s}'\nif [ $(wc -l < '{s}') -le {fails} ]; then echo 'ERR no network' >&2; exit 1; fi\necho 'INF |  https://{NAME}  |' >&2\nexec sleep 1000",
            s = starts.display()
        ),
    )
}

#[tokio::test]
async fn a_door_that_cannot_open_at_the_start_is_tried_again_until_it_does() {
    let dir = tempfile::tempdir().unwrap();
    let _stand = Stand(dir.path().to_path_buf());
    let state = left_open();
    let app = again(&failing(dir.path(), 2), state.path()).await;
    assert_eq!(by_itself(&app, "on").await, Some(format!("https://{NAME}")));
    assert_eq!(starts(dir.path()).len(), 3);
}

#[tokio::test]
async fn closing_from_the_page_ends_the_tries_at_the_start() {
    let dir = tempfile::tempdir().unwrap();
    let _stand = Stand(dir.path().to_path_buf());
    let state = left_open();
    let app = again(&failing(dir.path(), 1000), state.path()).await;
    started(dir.path(), 2).await;
    let me = app.login().await;
    assert_eq!(turn(&app, &me, false).await.status(), 200);
    let tried = starts(dir.path()).len();
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert!(starts(dir.path()).len() <= tried + 1, "still tried after the close");
    let after = starts(dir.path()).len();
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert_eq!(starts(dir.path()).len(), after);
    assert_eq!(app.state.outside.report().0, "off");
}

#[tokio::test]
async fn a_wish_left_from_before_a_fixed_name_or_without_cloudflared_opens_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let state = left_open();
    let program = counted(dir.path());
    let fixed = spawn_app_with(|config| {
        config.cloudflared = Some(program.clone());
        config.public_host = Some("deck.example.com".into());
        config.state_dir = state.path().to_path_buf();
    })
    .await;
    let bare = spawn_app_with(|config| {
        config.cloudflared = None;
        config.state_dir = state.path().to_path_buf();
    })
    .await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(starts(dir.path()).is_empty());
    assert_eq!(bare.state.outside.report().0, "off");
    // The wish is kept: it is the owner's, and the page shows the door closed.
    assert!(labdeck::outside::wanted(&fixed.state.store).unwrap());
}

#[tokio::test]
async fn a_door_from_the_page_that_cannot_start_is_not_wished_for() {
    let dir = tempfile::tempdir().unwrap();
    let (app, me) = app_with(Some(dir.path().join("no-such-program")), true).await;
    assert_eq!(turn(&app, &me, true).await.status(), 500);
    assert!(!labdeck::outside::wanted(&app.state.store).unwrap());
}

#[tokio::test]
async fn a_close_that_cannot_forget_the_wish_still_shuts_the_door_and_says_so() {
    let dir = tempfile::tempdir().unwrap();
    let _stand = Stand(dir.path().to_path_buf());
    let (app, me) = app_with(Some(counted(dir.path())), true).await;
    turn(&app, &me, true).await;
    until(&app, &me, "on").await;
    let db = rusqlite::Connection::open(app.state_dir.path().join("labdeck.db")).unwrap();
    db.execute_batch("CREATE TRIGGER keep_wish BEFORE DELETE ON meta WHEN old.key = 'outside_wanted' BEGIN SELECT RAISE(ABORT, 'no'); END;").unwrap();
    let closed = turn(&app, &me, false).await;
    assert_eq!(closed.status(), 500);
    assert!(closed.json::<Value>().await.unwrap().to_string().contains("다시 닫아"));
    assert_eq!(outside(&app, &me).await["state"], "off");
    assert_eq!(health(&app, NAME).await, 403);
    let pid = starts(dir.path())[0];
    for _ in 0..100 {
        if !still_up(pid) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the tunnel was left running");
}
