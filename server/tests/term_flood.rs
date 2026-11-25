//! Alone in its own file: it measures this process's memory, and tests in one
//! file share a process.
mod common;
use std::time::{Duration, Instant};

use common::tmux::TestTmux;
use common::{spawn_app_with, Ws};
use futures_util::{SinkExt, StreamExt};
use serde_json::Value;
use tokio_tungstenite::tungstenite::Message;

fn pane_of(tmux: &TestTmux, target: &str) -> String {
    tmux.run(&["display-message", "-p", "-t", target, "#{pane_id}"])
}

async fn until_reset(ws: &mut Ws) {
    loop {
        if let Some(Ok(Message::Text(text))) = ws.next().await {
            if serde_json::from_str::<Value>(&text).unwrap()["type"] == "reset" {
                return;
            }
        }
    }
}

async fn until_data(ws: &mut Ws, needle: &str) {
    let mut bytes = Vec::new();
    while !String::from_utf8_lossy(&bytes).contains(needle) {
        match tokio::time::timeout(Duration::from_secs(2), ws.next()).await {
            Ok(Some(Ok(Message::Binary(data)))) => bytes.extend_from_slice(&data),
            Ok(Some(Ok(_))) => {}
            other => panic!("no {needle:?}: {other:?}"),
        }
    }
}

fn rss_mb() -> f64 {
    let statm = std::fs::read_to_string("/proc/self/statm").unwrap();
    let pages: f64 = statm.split_whitespace().nth(1).unwrap().parse().unwrap();
    pages * 4096.0 / 1_048_576.0
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn flood_does_not_grow_memory_or_block_others() {
    let tmux = TestTmux::start();
    tmux.run(&["new-window", "-d", "-t", "base:", "-n", "quiet", "/bin/sh"]);
    let socket = tmux.socket.clone();
    let app = spawn_app_with(|config| config.tmux_socket = Some(socket)).await;
    app.login().await;
    let open = |pane: String| {
        let path = format!("/ws/term?pane={}&mode=native", pane.replace('%', "%25"));
        let app = &app;
        async move { app.ws(&path).await }
    };
    let noisy = pane_of(&tmux, "base:main");
    // This socket never reads, like a phone on a bad connection.
    let mut stalled = open(noisy.clone()).await;
    until_reset(&mut stalled).await;
    let mut quiet = open(pane_of(&tmux, "base:quiet")).await;
    until_reset(&mut quiet).await;
    quiet.send(Message::Binary(b"echo warm-up\r".to_vec().into())).await.unwrap();
    until_data(&mut quiet, "warm-up").await;

    let before = rss_mb();
    stalled.send(Message::Binary(b"yes 0123456789012345678901234567890123456789 | head -c 50000000; echo; echo FLOOD-END\r".to_vec().into())).await.unwrap();
    let mut worst = Duration::ZERO;
    for n in 0..10 {
        tokio::time::sleep(Duration::from_millis(100)).await;
        let started = Instant::now();
        quiet.send(Message::Binary(format!("echo ping-{n}\r").into_bytes().into())).await.unwrap();
        until_data(&mut quiet, &format!("ping-{n}")).await;
        worst = worst.max(started.elapsed());
    }
    // The program must be able to finish even though nobody reads its output.
    let flood_started = Instant::now();
    while !tmux.screen(&noisy).lines().any(|l| l == "FLOOD-END") {
        assert!(flood_started.elapsed() < Duration::from_secs(30), "the flood never ended");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    eprintln!("flood took {:?} after the pings, slowest echo {worst:?}", flood_started.elapsed());
    let grown = rss_mb() - before;
    assert!(worst < Duration::from_millis(200), "slowest echo took {worst:?}");
    assert!(grown < 30.0, "memory grew by {grown:.1} MB");
}

