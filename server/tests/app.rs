//! What the desktop apps expect of the server (mac/README.md). An app is updated at another
//! time than the server, so what breaks here breaks apps people already have.

mod common;

use common::{spawn_app, TestApp};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// The whole answer to a request as the app writes it, which reads no chunks and follows nothing.
async fn answer(app: &TestApp, request: &str) -> (u16, String, String) {
    let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", app.port)).await.unwrap();
    let request = format!("{request} HTTP/1.1\r\nHost: localhost:{}\r\nConnection: close\r\n\r\n", app.port);
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut answer = Vec::new();
    tokio::time::timeout(std::time::Duration::from_secs(10), stream.read_to_end(&mut answer)).await.expect("the connection is closed after the answer").unwrap();
    let answer = String::from_utf8_lossy(&answer).into_owned();
    let (head, body) = answer.split_once("\r\n\r\n").unwrap();
    (head.split(' ').nth(1).unwrap().parse().unwrap(), head.to_ascii_lowercase(), body.to_string())
}

#[tokio::test]
async fn an_app_knows_labdeck_by_its_sign_in_state_without_signing_in() {
    let app = spawn_app().await;
    let (status, _, body) = answer(&app, "GET /api/auth/state").await;
    assert_eq!(status, 200);
    let state: serde_json::Value = serde_json::from_str(&body).expect("the body is the JSON itself, not in chunks");
    assert!(state["configured"].is_boolean() && state["authed"].is_boolean(), "{state}");
    // The app reads no more than this.
    assert!(body.len() < 4096);
}

#[tokio::test]
async fn an_app_sees_that_labdeck_is_up_and_opens_its_first_page_there() {
    let app = spawn_app().await;
    assert_eq!(answer(&app, "HEAD /").await.0, 200);
    let (status, head, _) = answer(&app, "GET /").await;
    assert_eq!(status, 200);
    assert!(head.contains("content-type: text/html"), "{head}");
}
