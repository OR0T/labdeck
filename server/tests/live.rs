//! What keeps an open WebSocket honest: the device stays signed in and the other end answers.
mod common;
use std::time::Duration;

use common::tmux::TestTmux;
use common::{spawn_app_with, TestApp, Ws};
use futures_util::StreamExt;
use serde_json::Value;
use tokio_tungstenite::tungstenite::Message;

async fn app_on(tmux: &TestTmux, ping: Duration) -> TestApp {
    let socket = tmux.socket.clone();
    let app = spawn_app_with(|config| {
        config.tmux_socket = Some(socket);
        config.ping = ping;
    })
    .await;
    app.login().await;
    app
}

async fn open(app: &TestApp, path: &str, cookie: &str) -> Ws {
    tokio_tungstenite::connect_async(app.ws_request(path, Some(cookie))).await.unwrap().0
}

fn paths(tmux: &TestTmux) -> [String; 2] {
    let pane = tmux.run(&["display-message", "-p", "-t", "base:", "#{pane_id}"]).trim().replace('%', "%25");
    ["/ws/events".to_string(), format!("/ws/term?pane={pane}&mode=native")]
}

/// The close code the server gave, or 0 when the socket ended without one. None if it stayed open.
async fn ended(ws: &mut Ws, wait: Duration) -> Option<u16> {
    let end = tokio::time::Instant::now() + wait;
    loop {
        match tokio::time::timeout_at(end, ws.next()).await {
            Err(_) => return None,
            Ok(Some(Ok(Message::Close(frame)))) => return Some(frame.map_or(0, |f| f.code.into())),
            Ok(Some(Ok(_))) => continue,
            Ok(Some(Err(_))) | Ok(None) => return Some(0),
        }
    }
}

async fn pings(ws: &mut Ws, wait: Duration) -> usize {
    let end = tokio::time::Instant::now() + wait;
    let mut count = 0;
    loop {
        match tokio::time::timeout_at(end, ws.next()).await {
            Err(_) => return count,
            Ok(Some(Ok(Message::Text(text)))) => {
                if serde_json::from_str::<Value>(&text).unwrap()["type"] == "ping" {
                    count += 1;
                }
            }
            Ok(Some(Ok(_))) => {}
            Ok(other) => panic!("socket ended: {other:?}"),
        }
    }
}

#[tokio::test]
async fn signing_a_device_out_closes_its_sockets_at_once() {
    let tmux = TestTmux::start();
    let app = app_on(&tmux, Duration::from_secs(15)).await;
    for path in paths(&tmux) {
        let cookie = app.cookie().await;
        let mut ws = open(&app, &path, &cookie).await;
        let mut other = open(&app, &path, &app.cookie().await).await;
        let logout = common::client().post(app.url("/api/auth/logout")).header("cookie", &cookie).send().await.unwrap();
        assert_eq!(logout.status(), 204);
        assert_eq!(ended(&mut ws, Duration::from_secs(1)).await, Some(4401), "{path}");
        assert_eq!(ended(&mut other, Duration::from_millis(300)).await, None, "{path}: another device stays connected");
    }
}

#[tokio::test]
async fn signing_every_device_out_closes_every_socket() {
    let tmux = TestTmux::start();
    let app = app_on(&tmux, Duration::from_secs(15)).await;
    for path in paths(&tmux) {
        let client = app.login_again().await;
        let mut ws = open(&app, &path, &app.cookie().await).await;
        let all = client.delete(app.url("/api/auth/devices/all")).send().await.unwrap();
        assert_eq!(all.status(), 204, "{path}");
        assert_eq!(ended(&mut ws, Duration::from_secs(1)).await, Some(4401), "{path}");
    }
}

#[tokio::test]
async fn open_sockets_get_a_ping_frame_every_period() {
    let tmux = TestTmux::start();
    let app = app_on(&tmux, Duration::from_millis(100)).await;
    for path in paths(&tmux) {
        let mut ws = open(&app, &path, &app.cookie().await).await;
        let seen = pings(&mut ws, Duration::from_millis(1050)).await;
        assert!((7..=11).contains(&seen), "{path}: {seen} pings in a second, and it stayed open");
    }
}

#[tokio::test]
async fn a_socket_that_stops_answering_is_dropped() {
    let tmux = TestTmux::start();
    let app = app_on(&tmux, Duration::from_millis(100)).await;
    for path in paths(&tmux) {
        let mut ws = open(&app, &path, &app.cookie().await).await;
        assert_eq!(pings(&mut ws, Duration::from_millis(250)).await.min(1), 1, "{path}");
        // Not reading means not answering: the client library sends pongs only while it is polled.
        tokio::time::sleep(Duration::from_millis(700)).await;
        assert_eq!(ended(&mut ws, Duration::from_secs(1)).await, Some(0), "{path}");
    }
}

#[tokio::test]
async fn an_open_socket_counts_as_using_the_session() {
    let tmux = TestTmux::start();
    let app = app_on(&tmux, Duration::from_millis(100)).await;
    let cookie = app.cookie().await; // without "remember": ends after twelve idle hours
    let mut ws = open(&app, "/ws/events", &cookie).await;
    for _ in 0..3 {
        app.clock.advance(8 * 3600);
        assert!(pings(&mut ws, Duration::from_millis(350)).await > 0);
    }
    let state: Value =
        common::client().get(app.url("/api/auth/state")).header("cookie", &cookie).send().await.unwrap().json().await.unwrap();
    assert_eq!(state["authed"], true);
}

#[tokio::test]
async fn a_ping_from_the_page_is_answered_at_once() {
    use futures_util::SinkExt;
    let tmux = TestTmux::start();
    // The server's own pings are far off, so what comes back is the answer.
    let app = app_on(&tmux, Duration::from_secs(15)).await;
    for path in paths(&tmux) {
        let mut ws = open(&app, &path, &app.cookie().await).await;
        ws.send(Message::Text(r#"{"type":"ping"}"#.into())).await.unwrap();
        let answered = tokio::time::timeout(Duration::from_secs(1), async {
            while let Some(Ok(frame)) = ws.next().await {
                if let Message::Text(text) = frame {
                    if serde_json::from_str::<Value>(&text).unwrap()["type"] == "pong" {
                        return true;
                    }
                }
            }
            false
        })
        .await;
        assert_eq!(answered, Ok(true), "{path}");
    }
}
