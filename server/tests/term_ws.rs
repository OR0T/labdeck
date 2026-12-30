mod common;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use common::tmux::TestTmux;
use common::{spawn_app_with, TestApp, Ws};
use futures_util::{SinkExt, StreamExt};
use labdeck::tmux::control::{Event, Session};
use labdeck::tmux::ids::PaneId;
use labdeck::tmux::Tmux;
use serde_json::{json, Value};
use tokio_tungstenite::tungstenite::Message;

async fn app_on(tmux: &TestTmux) -> TestApp {
    let socket = tmux.socket.clone();
    let app = spawn_app_with(|config| config.tmux_socket = Some(socket)).await;
    app.login().await;
    app
}

fn term_path(pane: &str, mode: &str) -> String {
    format!("/ws/term?pane={}&mode={mode}", pane.replace('%', "%25"))
}

async fn open(app: &TestApp, pane: &str, mode: &str) -> Ws {
    app.ws(&term_path(pane, mode)).await
}

/// Everything received until the binary data contains `needle`.
struct Seen {
    texts: Vec<Value>,
    bytes: Vec<u8>,
}

async fn read_until(ws: &mut Ws, needle: &str, wait: Duration) -> Seen {
    let mut seen = Seen { texts: Vec::new(), bytes: Vec::new() };
    let deadline = Instant::now() + wait;
    loop {
        if String::from_utf8_lossy(&seen.bytes).contains(needle) {
            return seen;
        }
        let left = deadline.saturating_duration_since(Instant::now());
        match tokio::time::timeout(left, ws.next()).await {
            Ok(Some(Ok(Message::Binary(data)))) => seen.bytes.extend_from_slice(&data),
            Ok(Some(Ok(Message::Text(text)))) => seen.texts.push(serde_json::from_str(&text).unwrap()),
            Ok(Some(Ok(_))) => {}
            other => panic!(
                "no {needle:?} within {wait:?} ({other:?}); texts {:?}, data {:?}",
                seen.texts,
                String::from_utf8_lossy(&seen.bytes)
            ),
        }
    }
}

/// The next text frame of the given type, skipping data.
async fn next_text(ws: &mut Ws, kind: &str, wait: Duration) -> Value {
    let deadline = Instant::now() + wait;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match tokio::time::timeout(left, ws.next()).await {
            Ok(Some(Ok(Message::Text(text)))) => {
                let value: Value = serde_json::from_str(&text).unwrap();
                if value["type"] == kind {
                    return value;
                }
            }
            Ok(Some(Ok(_))) => {}
            other => panic!("no {kind} frame within {wait:?}: {other:?}"),
        }
    }
}

async fn eventually(what: &str, wait: Duration, mut check: impl FnMut() -> bool) {
    let deadline = Instant::now() + wait;
    while Instant::now() < deadline {
        if check() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("never true within {wait:?}: {what}");
}

fn control_clients(tmux: &TestTmux) -> usize {
    tmux.try_run(&["list-clients", "-F", "#{client_control_mode}"]).unwrap_or_default().lines().filter(|l| *l == "1").count()
}

fn window_size(tmux: &TestTmux, target: &str) -> String {
    tmux.run(&["display-message", "-p", "-t", target, "#{window_width}x#{window_height}"])
}

fn zoomed(tmux: &TestTmux, target: &str) -> String {
    tmux.run(&["display-message", "-p", "-t", target, "#{window_zoomed_flag}"])
}

fn pane_of(tmux: &TestTmux, target: &str) -> String {
    tmux.run(&["display-message", "-p", "-t", target, "#{pane_id}"])
}

#[tokio::test]
async fn first_frames_are_reset_then_current_screen() {
    let tmux = TestTmux::start();
    tmux.run(&["send-keys", "-t", "base:", "printf '\\033[31mMARK-1\\033[0m\\n'", "Enter"]);
    tmux.wait_for("base:", "MARK-1");
    let app = app_on(&tmux).await;
    let mut ws = open(&app, &pane_of(&tmux, "base:"), "native").await;
    let first = ws.next().await.unwrap().unwrap();
    let Message::Text(text) = first else { panic!("first frame should be text, got {first:?}") };
    let reset: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(reset, json!({"type": "reset", "cols": 80, "rows": 24, "mode": "native"}));
    let seen = read_until(&mut ws, "MARK-1", Duration::from_secs(2)).await;
    let data = String::from_utf8_lossy(&seen.bytes).to_string();
    assert!(data.contains("\x1b[31mMARK-1"), "colours are kept: {data:?}");
    assert!(!data.contains("\n") || data.contains("\r\n"), "lines end with CR LF");
    assert!(data.ends_with('H'), "ends by placing the cursor: {data:?}");
}

#[tokio::test]
async fn input_bytes_reach_the_pane_and_echo_back() {
    let tmux = TestTmux::start();
    let app = app_on(&tmux).await;
    let pane = pane_of(&tmux, "base:");
    let mut ws = open(&app, &pane, "native").await;
    next_text(&mut ws, "reset", Duration::from_secs(2)).await;
    ws.send(Message::Binary("echo hi-한글-$((40+2))\r".as_bytes().to_vec().into())).await.unwrap();
    read_until(&mut ws, "hi-한글-42", Duration::from_secs(1)).await;
    tmux.wait_for(&pane, "hi-한글-42");
}

#[tokio::test]
async fn large_input_is_delivered_whole() {
    let tmux = TestTmux::start();
    // The pane stays after DONE: what is checked is the input, not the last output of a pane that is closing.
    tmux.run(&["new-session", "-d", "-s", "c", "-n", "c", "-x", "80", "-y", "24", "cat > /dev/null; echo DONE; sleep 30"]);
    let app = app_on(&tmux).await;
    let pane = pane_of(&tmux, "c:");
    let mut ws = open(&app, &pane, "native").await;
    next_text(&mut ws, "reset", Duration::from_secs(2)).await;
    let mut payload = "x".repeat(3000).into_bytes();
    payload.extend_from_slice(b"\r\x04");
    ws.send(Message::Binary(payload.into())).await.unwrap();
    read_until(&mut ws, "DONE", Duration::from_secs(3)).await;
}

#[tokio::test]
async fn fit_mode_resizes_the_window() {
    let tmux = TestTmux::start();
    let app = app_on(&tmux).await;
    let mut ws = open(&app, &pane_of(&tmux, "base:"), "fit").await;
    next_text(&mut ws, "reset", Duration::from_secs(2)).await;
    ws.send(Message::Text(json!({"type": "resize", "cols": 50, "rows": 20}).to_string().into())).await.unwrap();
    let reset = next_text(&mut ws, "reset", Duration::from_secs(2)).await;
    assert_eq!(reset, json!({"type": "reset", "cols": 50, "rows": 20, "mode": "fit"}));
    assert_eq!(window_size(&tmux, "base:"), "50x20");
}

#[tokio::test]
async fn fit_mode_takes_the_size_from_the_address() {
    let tmux = TestTmux::start();
    let app = app_on(&tmux).await;
    let path = format!("{}&cols=60&rows=15", term_path(&pane_of(&tmux, "base:"), "fit"));
    let mut ws = app.ws(&path).await;
    let reset = next_text(&mut ws, "reset", Duration::from_secs(2)).await;
    assert_eq!(reset["cols"], 60);
    assert_eq!(reset["rows"], 15);
    assert_eq!(window_size(&tmux, "base:"), "60x15");
}

#[tokio::test]
async fn fit_mode_leaves_other_windows_at_their_size() {
    let tmux = TestTmux::start();
    tmux.run(&["new-session", "-d", "-s", "big", "-n", "one", "-x", "120", "-y", "40", "/bin/sh"]);
    tmux.run(&["new-window", "-d", "-t", "big:", "-n", "two", "/bin/sh"]);
    assert_eq!(window_size(&tmux, "big:two"), "120x40");
    let app = app_on(&tmux).await;
    let path = format!("{}&cols=50&rows=20", term_path(&pane_of(&tmux, "big:one"), "fit"));
    let mut ws = app.ws(&path).await;
    next_text(&mut ws, "reset", Duration::from_secs(2)).await;
    assert_eq!(window_size(&tmux, "big:one"), "50x20");
    assert_eq!(window_size(&tmux, "big:two"), "120x40");
    drop(ws);
    eventually("the page left", Duration::from_secs(2), || app.state.terminals.viewers() == 0).await;
    eventually("the sizing client went; the session's reader stays", Duration::from_secs(2), || control_clients(&tmux) == 1).await;
    assert_eq!(window_size(&tmux, "big:two"), "120x40");
}

#[tokio::test]
async fn native_mode_never_resizes() {
    let tmux = TestTmux::start();
    let app = app_on(&tmux).await;
    let pane = pane_of(&tmux, "base:");
    let mut ws = open(&app, &pane, "native").await;
    next_text(&mut ws, "reset", Duration::from_secs(2)).await;
    ws.send(Message::Text(json!({"type": "resize", "cols": 50, "rows": 20}).to_string().into())).await.unwrap();
    ws.send(Message::Binary(b"echo still-here\r".to_vec().into())).await.unwrap();
    read_until(&mut ws, "still-here", Duration::from_secs(2)).await;
    assert_eq!(window_size(&tmux, "base:"), "80x24");
}

#[tokio::test]
async fn a_window_resized_by_someone_else_is_drawn_again() {
    let tmux = TestTmux::start();
    let app = app_on(&tmux).await;
    let mut ws = open(&app, &pane_of(&tmux, "base:"), "native").await;
    let first = next_text(&mut ws, "reset", Duration::from_secs(2)).await;
    assert_eq!((first["cols"].as_u64(), first["rows"].as_u64()), (Some(80), Some(24)));
    tmux.run(&["resize-window", "-t", "base:", "-x", "120", "-y", "40"]);
    let second = next_text(&mut ws, "reset", Duration::from_secs(2)).await;
    assert_eq!((second["cols"].as_u64(), second["rows"].as_u64()), (Some(120), Some(40)));
}

#[tokio::test]
async fn out_of_range_sizes_are_ignored() {
    let tmux = TestTmux::start();
    let app = app_on(&tmux).await;
    let mut ws = open(&app, &pane_of(&tmux, "base:"), "fit").await;
    next_text(&mut ws, "reset", Duration::from_secs(2)).await;
    for (cols, rows) in [(5, 20), (5000, 20), (50, 2), (50, 2000)] {
        ws.send(Message::Text(json!({"type": "resize", "cols": cols, "rows": rows}).to_string().into())).await.unwrap();
    }
    ws.send(Message::Text("not json".into())).await.unwrap();
    ws.send(Message::Binary(b"echo fine\r".to_vec().into())).await.unwrap();
    read_until(&mut ws, "fine", Duration::from_secs(2)).await;
    assert_eq!(window_size(&tmux, "base:"), "80x24");
}

#[tokio::test]
async fn fit_mode_zooms_a_split_pane_and_unzooms_on_close() {
    let tmux = TestTmux::start();
    tmux.run(&["split-window", "-d", "-t", "base:", "/bin/sh"]);
    let app = app_on(&tmux).await;
    let mut ws = open(&app, &pane_of(&tmux, "base:"), "fit").await;
    let reset = next_text(&mut ws, "reset", Duration::from_secs(2)).await;
    assert_eq!(zoomed(&tmux, "base:"), "1");
    assert_eq!(reset["rows"], 24, "the zoomed pane fills the window");
    drop(ws);
    eventually("zoom is undone", Duration::from_secs(2), || zoomed(&tmux, "base:") == "0").await;
}

#[tokio::test]
async fn moving_to_the_other_pane_of_a_split_moves_the_zoom() {
    let tmux = TestTmux::start();
    tmux.run(&["split-window", "-d", "-t", "base:", "/bin/sh"]);
    let panes: Vec<String> = tmux.run(&["list-panes", "-t", "base:", "-F", "#{pane_id}"]).lines().map(String::from).collect();
    let app = app_on(&tmux).await;
    let mut first = open(&app, &panes[0], "fit").await;
    next_text(&mut first, "reset", Duration::from_secs(2)).await;
    // The phone opens the second pane before the first socket is gone.
    let mut second = open(&app, &panes[1], "fit").await;
    let reset = next_text(&mut second, "reset", Duration::from_secs(2)).await;
    assert_eq!(reset["rows"], 24, "the second pane is the zoomed one now");
    drop(first);
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(zoomed(&tmux, "base:"), "1", "still zoomed while the second socket is open");
    drop(second);
    eventually("zoom is undone", Duration::from_secs(2), || zoomed(&tmux, "base:") == "0").await;
}

#[tokio::test]
async fn closing_one_pane_while_opening_the_other_still_zooms_the_new_one() {
    let tmux = TestTmux::start();
    tmux.run(&["split-window", "-d", "-t", "base:", "/bin/sh"]);
    let panes: Vec<String> = tmux.run(&["list-panes", "-t", "base:", "-F", "#{pane_id}"]).lines().map(String::from).collect();
    let app = app_on(&tmux).await;
    for round in 0..30 {
        let (from, to) = (&panes[round % 2], &panes[(round + 1) % 2]);
        let mut first = open(&app, from, "fit").await;
        next_text(&mut first, "reset", Duration::from_secs(2)).await;
        // The app swaps panes: the old socket closes in the same instant the new one opens.
        // The app swaps panes: the old socket closes while the new one is opening. The
        // delay walks the close across the moment the new socket looks the pane up.
        let close = async move {
            tokio::time::sleep(Duration::from_millis(round as u64)).await;
            drop(first)
        };
        let (_, mut second) = tokio::join!(close, open(&app, to, "fit"));
        let reset = next_text(&mut second, "reset", Duration::from_secs(2)).await;
        tokio::time::sleep(Duration::from_millis(150)).await;
        assert_eq!(zoomed(&tmux, "base:"), "1", "round {round}");
        assert_eq!(reset["rows"], 24, "round {round}: the new pane fills the window");
        drop(second);
        eventually("zoom is undone", Duration::from_secs(2), || zoomed(&tmux, "base:") == "0").await;
    }
}

#[tokio::test]
async fn user_zoom_is_left_alone() {
    let tmux = TestTmux::start();
    tmux.run(&["split-window", "-d", "-t", "base:", "/bin/sh"]);
    tmux.run(&["resize-pane", "-Z", "-t", "base:"]);
    let app = app_on(&tmux).await;
    let mut ws = open(&app, &pane_of(&tmux, "base:"), "fit").await;
    next_text(&mut ws, "reset", Duration::from_secs(2)).await;
    drop(ws);
    eventually("the page left", Duration::from_secs(2), || app.state.terminals.viewers() == 0).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(zoomed(&tmux, "base:"), "1");
}

#[tokio::test]
async fn native_mode_does_not_zoom() {
    let tmux = TestTmux::start();
    tmux.run(&["split-window", "-d", "-t", "base:", "/bin/sh"]);
    let app = app_on(&tmux).await;
    let mut ws = open(&app, &pane_of(&tmux, "base:"), "native").await;
    next_text(&mut ws, "reset", Duration::from_secs(2)).await;
    assert_eq!(zoomed(&tmux, "base:"), "0");
}

#[tokio::test]
async fn two_sockets_on_one_session_share_one_control_process() {
    let tmux = TestTmux::start();
    tmux.run(&["new-window", "-d", "-t", "base:", "-n", "two", "/bin/sh"]);
    let app = app_on(&tmux).await;
    let mut a = open(&app, &pane_of(&tmux, "base:main"), "native").await;
    let mut b = open(&app, &pane_of(&tmux, "base:two"), "native").await;
    next_text(&mut a, "reset", Duration::from_secs(2)).await;
    next_text(&mut b, "reset", Duration::from_secs(2)).await;
    assert_eq!(control_clients(&tmux), 1);
    // Output of one pane does not leak into the other socket.
    b.send(Message::Binary(b"echo only-in-b\r".to_vec().into())).await.unwrap();
    read_until(&mut b, "only-in-b", Duration::from_secs(2)).await;
    a.send(Message::Binary(b"echo only-in-a\r".to_vec().into())).await.unwrap();
    let seen = read_until(&mut a, "only-in-a", Duration::from_secs(2)).await;
    assert!(!String::from_utf8_lossy(&seen.bytes).contains("only-in-b"));
    drop(a);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(control_clients(&tmux), 1, "still needed by the other socket");
    drop(b);
    eventually("both pages left", Duration::from_secs(2), || app.state.terminals.viewers() == 0).await;
    // The session is read on for the next page, by the same client.
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(control_clients(&tmux), 1);
}

#[tokio::test]
async fn rapid_open_close_leaves_one_reader_and_no_zoom() {
    let tmux = TestTmux::start();
    tmux.run(&["split-window", "-d", "-t", "base:", "/bin/sh"]);
    let app = app_on(&tmux).await;
    let pane = pane_of(&tmux, "base:");
    let cookie = app.session().await;
    for n in 0..20 {
        let (ws, _) = tokio_tungstenite::connect_async(app.ws_request(&term_path(&pane, "fit"), Some(&cookie))).await.unwrap();
        if n % 2 == 0 {
            tokio::time::sleep(Duration::from_millis(15)).await;
        }
        drop(ws);
    }
    eventually("no pages and no zoom left", Duration::from_secs(3), || {
        app.state.terminals.viewers() == 0 && zoomed(&tmux, "base:") == "0"
    })
    .await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(control_clients(&tmux), 1, "one reader for the session, however many pages came and went");
    assert_eq!(zoomed(&tmux, "base:"), "0");
}

#[tokio::test]
async fn pane_exit_sends_closed() {
    let tmux = TestTmux::start();
    tmux.run(&["new-window", "-d", "-t", "base:", "-n", "two", "/bin/sh"]);
    tmux.run(&["split-window", "-d", "-t", "base:two", "/bin/sh"]);
    let app = app_on(&tmux).await;
    // A pane in a split, then the last pane of a window.
    for _ in 0..2 {
        let mut ws = open(&app, &pane_of(&tmux, "base:two"), "native").await;
        next_text(&mut ws, "reset", Duration::from_secs(2)).await;
        ws.send(Message::Binary(b"exit\r".to_vec().into())).await.unwrap();
        let closed = next_text(&mut ws, "closed", Duration::from_secs(3)).await;
        assert_eq!(closed["type"], "closed");
    }
}

#[tokio::test]
async fn last_pane_of_the_session_exiting_sends_closed() {
    let tmux = TestTmux::start();
    tmux.run(&["new-session", "-d", "-s", "solo", "-n", "w", "/bin/sh"]);
    let app = app_on(&tmux).await;
    let mut ws = open(&app, &pane_of(&tmux, "solo:"), "native").await;
    next_text(&mut ws, "reset", Duration::from_secs(2)).await;
    ws.send(Message::Binary(b"exit\r".to_vec().into())).await.unwrap();
    next_text(&mut ws, "closed", Duration::from_secs(3)).await;
}

#[tokio::test]
async fn unknown_pane_sends_closed() {
    let tmux = TestTmux::start();
    let app = app_on(&tmux).await;
    let mut ws = open(&app, "%999", "native").await;
    next_text(&mut ws, "closed", Duration::from_secs(2)).await;
}

#[tokio::test]
async fn a_reader_that_keeps_up_sees_the_end_of_a_burst() {
    let tmux = TestTmux::start();
    let app = app_on(&tmux).await;
    let mut ws = open(&app, &pane_of(&tmux, "base:"), "native").await;
    next_text(&mut ws, "reset", Duration::from_secs(2)).await;
    ws.send(Message::Binary(b"seq 1 20000; echo BURST-$((1+1))-END\r".to_vec().into())).await.unwrap();
    read_until(&mut ws, "BURST-2-END", Duration::from_secs(10)).await;
}

#[tokio::test]
async fn unauthenticated_upgrade_is_401() {
    let tmux = TestTmux::start();
    let app = app_on(&tmux).await;
    let result = tokio_tungstenite::connect_async(app.ws_request(&term_path("%0", "native"), None)).await;
    assert!(format!("{result:?}").contains("401"), "{result:?}");
}

#[tokio::test]
async fn foreign_origin_upgrade_is_403() {
    let tmux = TestTmux::start();
    let app = app_on(&tmux).await;
    let cookie = app.session().await;
    let mut request = app.ws_request(&term_path("%0", "native"), Some(&cookie));
    request.headers_mut().insert("origin", "http://evil.example".parse().unwrap());
    let result = tokio_tungstenite::connect_async(request).await;
    assert!(format!("{result:?}").contains("403"), "{result:?}");
}

#[tokio::test]
async fn malformed_pane_or_mode_is_400() {
    let tmux = TestTmux::start();
    let app = app_on(&tmux).await;
    let cookie = app.session().await;
    for path in ["/ws/term?pane=0&mode=fit", "/ws/term?pane=%250&mode=huge", "/ws/term?mode=fit", "/ws/term?pane=%250;kill-server&mode=fit"] {
        let result = tokio_tungstenite::connect_async(app.ws_request(path, Some(&cookie))).await;
        assert!(format!("{result:?}").contains("400"), "{path}: {result:?}");
    }
    assert!(tmux.alive());
}

#[tokio::test]
async fn a_pane_nobody_watches_keeps_running() {
    let tmux = TestTmux::start();
    tmux.run(&["new-window", "-d", "-t", "base:", "-n", "job", "/bin/sh"]);
    let app = app_on(&tmux).await;
    let mut ws = open(&app, &pane_of(&tmux, "base:main"), "native").await;
    next_text(&mut ws, "reset", Duration::from_secs(2)).await;
    // More output than a terminal buffer holds, in a pane of the same session that is not open.
    tmux.run(&["send-keys", "-t", "base:job", "yes | head -c 5000000 > /dev/null; seq 1 200000 | tail -1", "Enter"]);
    eventually("the job in the other window finishes", Duration::from_secs(20), || {
        tmux.screen("base:job").lines().any(|l| l == "200000")
    })
    .await;
    tmux.run(&["send-keys", "-t", "base:job", "seq 1 300000", "Enter"]);
    eventually("output printed to the unwatched pane is consumed", Duration::from_secs(20), || {
        tmux.screen("base:job").lines().any(|l| l == "300000")
    })
    .await;
}

#[tokio::test]
async fn tile_mode_sizes_the_window_and_keeps_its_split() {
    let tmux = TestTmux::start();
    tmux.run(&["split-window", "-h", "-t", "base:"]);
    let (left, right) = (pane_of(&tmux, "base:.0"), pane_of(&tmux, "base:.1"));
    let app = app_on(&tmux).await;
    // The window is shown as tmux lays it out: one socket per pane, and none of them zooms.
    let mut first = app.ws(&format!("{}&cols=101&rows=31", term_path(&left, "tile"))).await;
    let reset = next_text(&mut first, "reset", Duration::from_secs(3)).await;
    assert_eq!(zoomed(&tmux, "base:"), "0");
    assert_eq!(window_size(&tmux, "base:"), "101x31");
    let half = |reset: &Value, whole: u64| reset["cols"].as_u64().unwrap().abs_diff(whole / 2) <= 1;
    assert!(half(&reset, 101), "the pane keeps its half of the window: {reset}");
    let mut second = open(&app, &right, "tile").await;
    let reset = next_text(&mut second, "reset", Duration::from_secs(3)).await;
    assert!(half(&reset, 101), "{reset}");
    assert_eq!(window_size(&tmux, "base:"), "101x31", "a tile that names no size leaves the window as it is");

    // The window is sized again through one tile; every tile is drawn again at its new size.
    first.send(Message::Text(json!({"type": "resize", "cols": 81, "rows": 25}).to_string().into())).await.unwrap();
    assert!(half(&next_text(&mut first, "reset", Duration::from_secs(3)).await, 81));
    assert!(half(&next_text(&mut second, "reset", Duration::from_secs(3)).await, 81));
    assert_eq!(zoomed(&tmux, "base:"), "0");
}

/// Prints, in the pane, a picture as Claude Code sends it from inside tmux (kitty graphics,
/// wrapped for passthrough) followed by a line of text.
fn print_picture(tmux: &TestTmux, pane: &str, mark: &str) {
    const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAIAAAD91JpzAAAAEklEQVR4nGP4z8DAAMIg4j8DAB7wA/1vQZA5AAAAAElFTkSuQmCC";
    let command = format!(
        "printf '\\033Ptmux;\\033\\033_Ga=T,U=1,q=2,f=100,i=42,c=3,r=2;{PNG}\\033\\033\\134\\033\\134'; echo {mark}-$((1+1))"
    );
    tmux.run(&["send-keys", "-t", pane, &command, "Enter"]);
}

#[tokio::test]
async fn a_picture_reaches_the_page_on_its_own_and_comes_back_after_a_redraw() {
    let tmux = TestTmux::start();
    let app = app_on(&tmux).await;
    let pane = pane_of(&tmux, "base:");
    let mut ws = open(&app, &pane, "fit").await;
    next_text(&mut ws, "reset", Duration::from_secs(2)).await;
    print_picture(&tmux, &pane, "PICTURE");
    let seen = read_until(&mut ws, "PICTURE-2", Duration::from_secs(3)).await;
    let image = seen.texts.iter().find(|t| t["type"] == "image").unwrap_or_else(|| panic!("no image frame in {:?}", seen.texts));
    assert_eq!((image["id"].as_u64(), image["cols"].as_u64(), image["rows"].as_u64()), (Some(42), Some(3), Some(2)));
    assert!(image["png"].as_str().unwrap().starts_with("iVBORw0KGgo"));
    // Its size in pixels, which the page counts against what it draws at once.
    assert_eq!((image["width"].as_u64(), image["height"].as_u64()), (Some(2), Some(2)));
    let data = String::from_utf8_lossy(&seen.bytes).to_string();
    // The typed command line echoes the text of the command, but not the command itself.
    assert!(!data.contains("\x1b_G") && !data.contains("\x1bPtmux;"), "the command is not written to the terminal: {data:?}");

    // A screen drawn again names the pane's pictures; this socket has the bytes already, so
    // only the size comes again.
    ws.send(Message::Text(json!({"type": "resize", "cols": 60, "rows": 20}).to_string().into())).await.unwrap();
    next_text(&mut ws, "reset", Duration::from_secs(2)).await;
    assert_eq!(next_text(&mut ws, "images", Duration::from_secs(2)).await["ids"], json!([42]));
    let mut after = Vec::new();
    while let Ok(Some(Ok(Message::Text(text)))) = tokio::time::timeout(Duration::from_millis(300), ws.next()).await {
        after.push(serde_json::from_str::<Value>(&text).unwrap());
    }
    assert!(after.iter().all(|frame| frame["type"] != "image"), "the bytes again: {after:?}");
    assert!(after.iter().any(|frame| frame["type"] == "image-place" && frame["id"] == 42), "{after:?}");

    // A viewer that comes later gets it as well.
    let mut late = open(&app, &pane, "native").await;
    next_text(&mut late, "reset", Duration::from_secs(2)).await;
    assert_eq!(next_text(&mut late, "image", Duration::from_secs(2)).await["id"], 42);
}

#[tokio::test]
async fn a_picture_is_still_there_for_a_viewer_who_left_and_came_back() {
    let tmux = TestTmux::start();
    let app = app_on(&tmux).await;
    let pane = pane_of(&tmux, "base:");
    let mut ws = open(&app, &pane, "native").await;
    next_text(&mut ws, "reset", Duration::from_secs(2)).await;
    print_picture(&tmux, &pane, "SHOWN");
    read_until(&mut ws, "SHOWN-2", Duration::from_secs(3)).await;
    // The page reloads: its only viewer goes; the session's reader stays.
    drop(ws);
    eventually("the page left", Duration::from_secs(3), || app.state.terminals.viewers() == 0).await;
    assert_eq!(control_clients(&tmux), 1);
    let mut again = open(&app, &pane, "native").await;
    next_text(&mut again, "reset", Duration::from_secs(2)).await;
    assert_eq!(next_text(&mut again, "image", Duration::from_secs(2)).await["id"], 42);
}

#[tokio::test]
async fn placements_send_the_size_and_never_the_picture_again() {
    let tmux = TestTmux::start();
    let app = app_on(&tmux).await;
    let pane = pane_of(&tmux, "base:");
    let mut ws = open(&app, &pane, "native").await;
    next_text(&mut ws, "reset", Duration::from_secs(2)).await;
    print_picture(&tmux, &pane, "FIRST");
    read_until(&mut ws, "FIRST-2", Duration::from_secs(3)).await;
    // A thousand placements of a few bytes each.
    let command = "i=0; while [ $i -lt 1000 ]; do printf '\\033_Ga=p,U=1,i=42,c=4,r=3\\033\\134'; i=$((i+1)); done; echo PLACED-$((1+1))";
    tmux.run(&["send-keys", "-t", &pane, command, "Enter"]);
    let seen = read_until(&mut ws, "PLACED-2", Duration::from_secs(10)).await;
    let pictures = seen.texts.iter().filter(|t| t["type"] == "image").count();
    let places: Vec<&Value> = seen.texts.iter().filter(|t| t["type"] == "image-place").collect();
    assert_eq!(pictures, 0, "the picture's bytes went once, before");
    assert!(!places.is_empty() && places.len() <= 1000, "{} placement frames", places.len());
    assert!(places.iter().all(|p| p.to_string().len() < 100 && p["cols"] == 4 && p["rows"] == 3));
    let text: usize = seen.texts.iter().map(|t| t.to_string().len()).sum();
    assert!(text < 100_000, "{text} bytes of frames");
}

/// tmux gives a window that two sessions share to the readers of both.
#[tokio::test]
async fn a_pane_shared_with_another_session_goes_on_showing() {
    let tmux = TestTmux::start();
    let app = app_on(&tmux).await;
    tokio::spawn(app.state.terminals.clone().keep_reading());
    let pane = pane_of(&tmux, "base:");
    let mut ws = open(&app, &pane, "native").await;
    next_text(&mut ws, "reset", Duration::from_secs(2)).await;
    // As `tmux new-session -t base` in another terminal does.
    tmux.run(&["new-session", "-d", "-t", "base", "-s", "twin"]);
    eventually("both sessions have a reader", Duration::from_secs(3), || control_clients(&tmux) == 2).await;
    for n in 0..3 {
        tmux.run(&["send-keys", "-t", &pane, &format!("printf '\\033[31mred-%s\\033[0m\\n' {n}"), "Enter"]);
        read_until(&mut ws, &format!("red-{n}"), Duration::from_secs(3)).await;
    }
    print_picture(&tmux, &pane, "SHARED-END");
    let seen = read_until(&mut ws, "SHARED-END-2", Duration::from_secs(3)).await;
    assert!(seen.texts.iter().any(|t| t["type"] == "image"), "{:?}", seen.texts);
    assert!(!String::from_utf8_lossy(&seen.bytes).contains("\x1b_G"), "the picture's bytes are not shown as text");
    // The other session goes: this one's reader keeps the pictures again.
    tmux.run(&["kill-session", "-t", "twin"]);
    eventually("one reader is left", Duration::from_secs(3), || control_clients(&tmux) == 1).await;
    app.state.terminals.pictures().retain(|_| false);
    print_picture(&tmux, &pane, "ALONE-END");
    read_until(&mut ws, "ALONE-END-2", Duration::from_secs(3)).await;
    assert_eq!(app.state.terminals.pictures().images(&pane.parse().unwrap()).len(), 1);
}

#[tokio::test]
async fn a_pane_moved_to_another_session_goes_on_showing() {
    let tmux = TestTmux::start();
    tmux.run(&["new-window", "-d", "-t", "base:", "-n", "moving", "/bin/sh"]);
    tmux.run(&["new-session", "-d", "-s", "other", "-n", "main", "/bin/sh"]);
    let app = app_on(&tmux).await;
    let pane = pane_of(&tmux, "base:moving");
    let mut ws = open(&app, &pane, "native").await;
    next_text(&mut ws, "reset", Duration::from_secs(2)).await;
    tmux.run(&["move-window", "-s", "base:moving", "-t", "other:"]);
    tokio::time::sleep(Duration::from_millis(500)).await;
    tmux.run(&["send-keys", "-t", &pane, "echo moved-$((40+2))", "Enter"]);
    let seen = read_until(&mut ws, "moved-42", Duration::from_secs(3)).await;
    assert!(seen.texts.iter().all(|t| t["type"] != "closed"), "{:?}", seen.texts);
}

#[tokio::test]
async fn a_pane_broken_out_into_a_window_of_its_own_is_the_one_that_is_sized() {
    let tmux = TestTmux::start();
    tmux.run(&["split-window", "-d", "-t", "base:", "/bin/sh"]);
    let app = app_on(&tmux).await;
    let pane = pane_of(&tmux, "base:.1");
    let mut ws = open(&app, &pane, "fit").await;
    next_text(&mut ws, "reset", Duration::from_secs(2)).await;
    // As prefix ! does.
    tmux.run(&["break-pane", "-d", "-s", &pane]);
    tokio::time::sleep(Duration::from_millis(500)).await;
    ws.send(Message::Text(json!({"type": "resize", "cols": 61, "rows": 17}).to_string().into())).await.unwrap();
    eventually("the pane's own window has the size", Duration::from_secs(3), || window_size(&tmux, &pane) == "61x17").await;
}

/// A terminal attached to the session may have left the pane scrolled back, which the page does not show.
#[tokio::test]
async fn what_is_typed_reaches_the_program_though_the_pane_is_scrolled_back_in_a_terminal() {
    let tmux = TestTmux::start();
    let app = app_on(&tmux).await;
    let pane = pane_of(&tmux, "base:");
    let mut ws = open(&app, &pane, "native").await;
    next_text(&mut ws, "reset", Duration::from_secs(2)).await;
    tmux.run(&["copy-mode", "-t", &pane]);
    ws.send(Message::Binary(b"echo typed-$((40+2))\r".to_vec().into())).await.unwrap();
    read_until(&mut ws, "typed-42", Duration::from_secs(3)).await;
}

/// tmux may read more of the pane between two commands, so the cursor and the screen have to be
/// asked for in one go.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_cursor_belongs_to_the_screen_it_comes_with() {
    let tmux = TestTmux::start();
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("rows.py");
    std::fs::write(&script, "import os\nn = 0\nwhile True:\n    n = n % 20 + 1\n    os.write(1, b'\\x1b[2J\\x1b[%d;1H@' % n)\n").unwrap();
    tmux.run(&["new-window", "-d", "-t", "base:", "-n", "rows", &format!("python3 {}", script.display())]);
    let pane: PaneId = pane_of(&tmux, "base:rows").parse().unwrap();
    let server = Tmux { bin: common::tmux_bin(), socket: Some(tmux.socket.clone()) };
    let reader = Session::start(&server, tmux.run(&["display-message", "-p", "-t", "base:", "#{session_id}"]).parse().unwrap(), Default::default(), Default::default()).unwrap();
    let (mut looked, mut wrong) = (0, Vec::new());
    // On a busy computer fewer of them are whole.
    for _ in 0..10_000 {
        if looked == 600 {
            break;
        }
        let mut viewer = reader.subscribe(&pane);
        let Some(Event::Screen { data, .. }) = viewer.events.recv().await else { panic!("the screen comes first") };
        reader.unsubscribe(&pane, viewer.id);
        let screen = String::from_utf8_lossy(&data).into_owned();
        let lines: Vec<&str> = screen.split("\r\n").collect();
        let Some(at) = lines[lines.len() - 24..].iter().position(|line| line.starts_with('@')) else { continue };
        let cursor: usize = screen.rsplit("\x1b[").next().unwrap().split(';').next().unwrap().parse().unwrap();
        looked += 1;
        if cursor != at + 1 {
            wrong.push((at + 1, cursor));
        }
    }
    assert!(looked == 600, "{looked} screens were whole");
    assert!(wrong.is_empty(), "of {looked} screens {} had the cursor elsewhere (row, cursor): {:?}", wrong.len(), &wrong[..wrong.len().min(9)]);
}

/// The queue to a slow page may be full to the brim when the window changes size.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_viewer_with_no_room_for_a_new_screen_is_told_to_ask_again() {
    let tmux = TestTmux::start();
    // The terminal itself echoes here, and nothing is drawn again for another size.
    tmux.run(&["new-window", "-t", "base:", "-n", "echo", "cat"]);
    let pane: PaneId = pane_of(&tmux, "base:").parse().unwrap();
    let server = Tmux { bin: common::tmux_bin(), socket: Some(tmux.socket.clone()) };
    let reader = Session::start(&server, tmux.run(&["display-message", "-p", "-t", "base:", "#{session_id}"]).parse().unwrap(), Default::default(), Default::default()).unwrap();
    let mut viewer = reader.subscribe(&pane);
    let room = viewer.events.max_capacity();
    while viewer.events.len() < room {
        let before = viewer.events.len();
        reader.input(&pane, b"x");
        eventually("the letter is echoed", Duration::from_secs(3), || viewer.events.len() > before).await;
    }
    assert!(!viewer.flags.lagged.load(Ordering::SeqCst));
    tmux.run(&["resize-window", "-t", "base:", "-x", "60", "-y", "20"]);
    tokio::time::sleep(Duration::from_millis(500)).await;
    let mut sizes = Vec::new();
    while let Ok(event) = viewer.events.try_recv() {
        if let Event::Screen { cols, rows, .. } = event {
            sizes.push((cols, rows));
        }
    }
    assert!(viewer.flags.lagged.load(Ordering::SeqCst) || sizes.last() == Some(&(60, 20)), "it goes on with a screen of the old size: {sizes:?}");
}
