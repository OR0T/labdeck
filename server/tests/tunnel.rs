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
