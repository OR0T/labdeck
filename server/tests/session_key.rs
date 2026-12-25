//! A browser sends a `localhost` cookie to every port of `localhost`, so any program listening
//! on another port of the machine, another account's included, is handed it when the browser
//! opens one of its pages. The cookie alone must open nothing: each request also carries the
//! key the page keeps for its own origin, which no other port can read.

mod common;
use common::{client, spawn_app, Session, TestApp, KEY_HEADER, PASSWORD};
use reqwest::header::SET_COOKIE;
use serde_json::{json, Value};

/// Signs a new device in and returns the cookie pair as the browser holds it, and what the
/// server gave the page besides, if anything.
async fn sign_in(app: &TestApp, remember: bool) -> (String, Option<String>) {
    let response = client().post(app.url("/api/auth/login")).json(&json!({"password": PASSWORD, "remember": remember})).send().await.unwrap();
    assert_eq!(response.status(), 204);
    let cookie = response.headers()[SET_COOKIE].to_str().unwrap().split(';').next().unwrap().to_string();
    let key = response.headers().get(KEY_HEADER).map(|v| v.to_str().unwrap().to_string());
    (cookie, key)
}

async fn get(app: &TestApp, path: &str, cookie: Option<&str>, key: Option<&str>) -> reqwest::Response {
    let mut request = client().get(app.url(path));
    if let Some(cookie) = cookie {
        request = request.header("cookie", cookie);
    }
    if let Some(key) = key {
        request = request.header(KEY_HEADER, key);
    }
    request.send().await.unwrap()
}

#[tokio::test]
async fn a_leaked_cookie_alone_reaches_no_protected_api() {
    let app = spawn_app().await;
    app.login().await;
    let (cookie, key) = sign_in(&app, true).await;
    // What another port of localhost is sent: the cookie and nothing else.
    for path in ["/api/auth/devices", "/api/tmux", "/api/files/content?path=/etc/hostname"] {
        assert_eq!(get(&app, path, Some(&cookie), None).await.status(), 401, "{path}");
    }
    let state: Value = get(&app, "/api/auth/state", Some(&cookie), None).await.json().await.unwrap();
    assert_eq!(state["authed"], false);

    let key = key.expect("the page is given a key of its own");
    assert_eq!(get(&app, "/api/auth/devices", Some(&cookie), Some(&key)).await.status(), 200);
    // The key follows from nothing another port is sent.
    let token = cookie.trim_start_matches("labdeck_session=");
    assert_ne!(key, token);
    for guess in [token.to_string(), labdeck::auth::sha256_hex(token)] {
        assert_eq!(get(&app, "/api/auth/devices", Some(&cookie), Some(&guess)).await.status(), 401, "{guess}");
    }
    // The key without the cookie, or with another device's, is nothing either.
    assert_eq!(get(&app, "/api/auth/devices", None, Some(&key)).await.status(), 401);
    let (other, _) = sign_in(&app, false).await;
    assert_eq!(get(&app, "/api/auth/devices", Some(&other), Some(&key)).await.status(), 401);
    assert_eq!(get(&app, "/api/auth/devices", Some(&cookie), Some("")).await.status(), 401);
}

#[tokio::test]
async fn a_leaked_cookie_alone_opens_no_socket() {
    let app = spawn_app().await;
    app.login().await;
    let (cookie, key) = sign_in(&app, false).await;
    let leaked = Session { cookie: cookie.clone(), key: String::new() };
    for path in ["/ws/term?pane=%250&mode=native", "/ws/events"] {
        let refused = tokio_tungstenite::connect_async(app.ws_request(path, Some(&leaked))).await;
        assert!(format!("{refused:?}").contains("401"), "{path}: {refused:?}");
    }
    let key = key.expect("the page is given a key of its own");
    let opened = tokio_tungstenite::connect_async(app.ws_request("/ws/events", Some(&Session { cookie, key }))).await;
    assert!(opened.is_ok(), "{opened:?}");
}

#[tokio::test]
async fn a_remembered_device_stays_signed_in_with_its_key() {
    let app = spawn_app().await;
    app.login().await;
    let (cookie, key) = sign_in(&app, true).await;
    let key = key.expect("the page is given a key of its own");
    app.clock.advance(30 * 24 * 3600);
    let state: Value = get(&app, "/api/auth/state", Some(&cookie), Some(&key)).await.json().await.unwrap();
    assert_eq!(state["authed"], true);
}

#[tokio::test]
async fn logout_with_the_key_ends_the_device() {
    let app = spawn_app().await;
    app.login().await;
    let (cookie, key) = sign_in(&app, false).await;
    let key = key.expect("the page is given a key of its own");
    // The cookie alone cannot sign the device out either.
    client().post(app.url("/api/auth/logout")).header("cookie", &cookie).send().await.unwrap();
    assert_eq!(get(&app, "/api/auth/devices", Some(&cookie), Some(&key)).await.status(), 200);
    client().post(app.url("/api/auth/logout")).header("cookie", &cookie).header(KEY_HEADER, &key).send().await.unwrap();
    assert_eq!(get(&app, "/api/auth/devices", Some(&cookie), Some(&key)).await.status(), 401);
}

#[test]
fn devices_signed_in_before_the_key_sign_in_once_more() {
    let dir = tempfile::tempdir().unwrap();
    {
        // The database as an earlier labdeck left it: a device found by its cookie alone.
        let conn = rusqlite::Connection::open(dir.path().join("labdeck.db")).unwrap();
        conn.execute_batch(
            "CREATE TABLE devices (id INTEGER PRIMARY KEY AUTOINCREMENT, token_hash TEXT NOT NULL UNIQUE,
                 label TEXT NOT NULL, created INTEGER NOT NULL, seen INTEGER NOT NULL, ttl INTEGER NOT NULL);
             INSERT INTO devices (token_hash, label, created, seen, ttl) VALUES ('old', 'Mac · Safari', 1, 1, 99999999999);
             CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
             INSERT INTO meta VALUES ('password_hash', 'kept');",
        )
        .unwrap();
    }
    let store = labdeck::store::Store::open(dir.path()).unwrap();
    assert!(store.devices(2).unwrap().is_empty(), "a device of before is signed out");
    assert_eq!(store.meta("password_hash").unwrap().as_deref(), Some("kept"), "the password stays, so the owner signs in again");
    store.add_device(&labdeck::auth::session_hash("cookie", "key"), "iPad · Safari", 2, 100).unwrap();
    // An earlier server still running (`labdeck setup-code` of the new one may open the store
    // first) can sign a device in the old way after that: it goes at the next start too.
    store.add_device("late", "Mac · Chrome", 2, 100).unwrap();
    drop(store);
    let store = labdeck::store::Store::open(dir.path()).unwrap();
    let left: Vec<String> = store.devices(3).unwrap().into_iter().map(|device| device.label).collect();
    assert_eq!(left, ["iPad · Safari"], "a device with a key stays");
}

#[tokio::test]
async fn the_key_goes_in_the_address_only_where_a_header_cannot() {
    let app = spawn_app().await;
    app.login().await;
    let (cookie, key) = sign_in(&app, false).await;
    let key = key.expect("the page is given a key of its own");
    let file = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(file.path(), "seen").unwrap();
    // A picture, a video, a file's content: what the browser asks for itself, by its address.
    let content = format!("/api/files/content?path={}&key={key}", file.path().display());
    assert_eq!(get(&app, &content, Some(&cookie), None).await.status(), 200);
    assert_eq!(get(&app, &format!("/api/wallpaper?key={key}"), Some(&cookie), None).await.status(), 404, "signed in, no picture yet");
    // Anywhere else the address is no place for it.
    assert_eq!(get(&app, &format!("/api/auth/devices?key={key}"), Some(&cookie), None).await.status(), 401);
    let state: Value = get(&app, &format!("/api/auth/state?key={key}"), Some(&cookie), None).await.json().await.unwrap();
    assert_eq!(state["authed"], false);
    let put = client().put(app.url(&content)).header("cookie", &cookie).body("changed").send().await.unwrap();
    assert_eq!(put.status(), 401, "only asking, never changing");
}

#[tokio::test]
async fn a_download_goes_by_a_ticket_good_once_and_never_by_the_key() {
    let app = spawn_app().await;
    app.login().await;
    let (cookie, key) = sign_in(&app, false).await;
    let key = key.expect("the page is given a key of its own");
    let dir = tempfile::tempdir().unwrap();
    let (file, other) = (dir.path().join("weights.pt"), dir.path().join("other.pt"));
    std::fs::write(&file, "weights").unwrap();
    std::fs::write(&other, "other").unwrap();
    let ticket = || async {
        let response = client().post(app.url("/api/files/ticket")).header("cookie", &cookie).header(KEY_HEADER, &key).json(&json!({"path": file})).send().await.unwrap();
        assert_eq!(response.status(), 200);
        response.json::<Value>().await.unwrap()["ticket"].as_str().unwrap().to_string()
    };
    let fetch = |path: &std::path::Path, query: String, cookie: Option<&str>| {
        let address = format!("/api/files/content?path={}&download=1&{query}", path.display());
        let cookie = cookie.map(str::to_string);
        let app = &app;
        async move { get(app, &address, cookie.as_deref(), None).await }
    };
    // A download is a page of its own, whose address is kept in the browser's list: it holds
    // a ticket that is spent by the download, not the key.
    let one = ticket().await;
    let got = fetch(&file, format!("ticket={one}"), Some(&cookie)).await;
    assert_eq!(got.status(), 200);
    assert!(got.headers()["content-disposition"].to_str().unwrap().starts_with("attachment"));
    assert_eq!(fetch(&file, format!("ticket={one}"), Some(&cookie)).await.status(), 401, "good once");
    // It goes with the cookie of the device that asked for it, for that file, for a minute.
    let two = ticket().await;
    assert_eq!(fetch(&file, format!("ticket={two}"), None).await.status(), 401);
    assert_eq!(fetch(&other, format!("ticket={}", ticket().await), Some(&cookie)).await.status(), 401);
    let late = ticket().await;
    app.clock.advance(61);
    assert_eq!(fetch(&file, format!("ticket={late}"), Some(&cookie)).await.status(), 401);
    let shown = ticket().await;
    let address = format!("/api/files/content?path={}&ticket={shown}", file.display());
    assert_eq!(get(&app, &address, Some(&cookie), None).await.status(), 401, "only for a download");
    // And a download never goes by the key in its address.
    assert_eq!(fetch(&file, format!("key={key}"), Some(&cookie)).await.status(), 401);
}

#[tokio::test]
async fn a_ticket_goes_only_with_the_asking_devices_cookie_and_the_table_stays_small() {
    let app = spawn_app().await;
    app.login().await;
    let (cookie, key) = sign_in(&app, false).await;
    let key = key.expect("the page is given a key of its own");
    let (other, _) = sign_in(&app, false).await;
    let file = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(file.path(), "weights").unwrap();
    let ticket = || async {
        let response = client().post(app.url("/api/files/ticket")).header("cookie", &cookie).header(KEY_HEADER, &key).json(&json!({"path": file.path()})).send().await.unwrap();
        response.json::<Value>().await.unwrap()["ticket"].as_str().unwrap().to_string()
    };
    let download = |ticket: String, cookie: String| {
        let address = format!("/api/files/content?path={}&download=1&ticket={ticket}", file.path().display());
        let app = &app;
        async move { get(app, &address, Some(&cookie), None).await.status() }
    };
    assert_eq!(download(ticket().await, other.clone()).await, 401, "another device's cookie");
    // The oldest give way once there are many: asking cannot grow the server without end.
    let first = ticket().await;
    for _ in 0..256 {
        ticket().await;
    }
    assert_eq!(download(first, cookie.clone()).await, 401);
    assert_eq!(download(ticket().await, cookie.clone()).await, 200);
    // A download asked for as `download` alone is a download too: never by the key.
    let bare = format!("/api/files/content?path={}&download&key={key}", file.path().display());
    assert_eq!(get(&app, &bare, Some(&cookie), None).await.status(), 401);
}
