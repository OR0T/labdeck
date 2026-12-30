//! Every tmux session is read while labdeck runs, so the pictures Claude Code draws while no
//! page looks are there when one opens; and pictures drawn before labdeck read the pane are
//! asked for again.

mod common;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use common::tmux::TestTmux;
use common::{spawn_app_with, tmux_bin, TestApp, Ws};
use futures_util::{SinkExt, StreamExt};
use labdeck::tmux::ids::PaneId;
use serde_json::{json, Value};
use tokio_tungstenite::tungstenite::Message;

/// A 2×2 PNG, as base64.
const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAIAAAD91JpzAAAAEklEQVR4nGP4z8DAAMIg4j8DAB7wA/1vQZA5AAAAAElFTkSuQmCC";

/// A labdeck server on the private tmux, with its readers, as the server run from the command line has them.
async fn app_on(tmux: &TestTmux) -> TestApp {
    let socket = tmux.socket.clone();
    let app = spawn_app_with(|config| config.tmux_socket = Some(socket)).await;
    app.login().await;
    tokio::spawn(app.state.terminals.clone().keep_reading());
    app
}

async fn open(app: &TestApp, pane: &str, mode: &str) -> Ws {
    app.ws(&format!("/ws/term?pane={}&mode={mode}", pane.replace('%', "%25"))).await
}

async fn open_sized(app: &TestApp, pane: &str, mode: &str, cols: u32, rows: u32) -> Ws {
    app.ws(&format!("/ws/term?pane={}&mode={mode}&cols={cols}&rows={rows}", pane.replace('%', "%25"))).await
}

/// Text frames and data received until the data contains `needle`.
async fn read_until(ws: &mut Ws, needle: &str, wait: Duration) -> (Vec<Value>, Vec<u8>) {
    let (mut texts, mut bytes) = (Vec::new(), Vec::new());
    let deadline = Instant::now() + wait;
    loop {
        if String::from_utf8_lossy(&bytes).contains(needle) {
            return (texts, bytes);
        }
        let left = deadline.saturating_duration_since(Instant::now());
        match tokio::time::timeout(left, ws.next()).await {
            Ok(Some(Ok(Message::Binary(data)))) => bytes.extend_from_slice(&data),
            Ok(Some(Ok(Message::Text(text)))) => texts.push(serde_json::from_str(&text).unwrap()),
            Ok(Some(Ok(_))) => {}
            other => panic!("no {needle:?} within {wait:?} ({other:?}); texts {texts:?}, data {:?}", String::from_utf8_lossy(&bytes)),
        }
    }
}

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

/// The text frames that come within `wait`.
async fn texts_within(ws: &mut Ws, wait: Duration) -> Vec<Value> {
    let mut texts = Vec::new();
    let deadline = Instant::now() + wait;
    while let Ok(Some(Ok(message))) = tokio::time::timeout(deadline.saturating_duration_since(Instant::now()), ws.next()).await {
        if let Message::Text(text) = message {
            texts.push(serde_json::from_str(&text).unwrap());
        }
    }
    texts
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

fn pane_of(tmux: &TestTmux, target: &str) -> String {
    tmux.run(&["display-message", "-p", "-t", target, "#{pane_id}"])
}

fn kept(app: &TestApp, pane: &str) -> Vec<u32> {
    app.state.terminals.pictures().images(&pane.parse::<PaneId>().unwrap()).iter().map(|image| image.id).collect()
}

/// A picture as Claude Code sends it (a bare kitty graphics command), its two placeholder cells
/// in the picture's colour, and a line `mark`.
fn picture_bytes(id: u32, mark: &str) -> String {
    format!(
        "\x1b_Ga=T,U=1,q=2,f=100,i={id},c=2,r=1;{PNG}\x1b\\\x1b[38;5;{id}m\u{10EEEE}\u{0305}\u{0305}\u{10EEEE}\u{0305}\u{030D}\x1b[39m\r\n{mark}\r\n"
    )
}

/// Writes `bytes` to a file and prints it in the pane; waits until the pane shows `mark`.
fn print_in(tmux: &TestTmux, dir: &Path, pane: &str, bytes: &str, mark: &str) {
    let file = dir.join(format!("out-{}", mark.to_lowercase()));
    std::fs::write(&file, bytes).unwrap();
    tmux.run(&["send-keys", "-t", pane, &format!("cat {}", file.display()), "Enter"]);
    tmux.wait_for(pane, mark);
}

#[tokio::test]
async fn a_picture_drawn_while_no_page_looks_is_there_when_one_opens() {
    let tmux = TestTmux::start();
    let dir = tempfile::tempdir().unwrap();
    let app = app_on(&tmux).await;
    eventually("the session has a reader", Duration::from_secs(3), || control_clients(&tmux) == 1).await;
    let pane = pane_of(&tmux, "base:");
    print_in(&tmux, dir.path(), &pane, &picture_bytes(42, "UNSEEN-END"), "UNSEEN-END");
    eventually("the picture is kept", Duration::from_secs(3), || kept(&app, &pane) == vec![42]).await;
    let mut ws = open(&app, &pane, "native").await;
    next_text(&mut ws, "reset", Duration::from_secs(2)).await;
    assert_eq!(next_text(&mut ws, "images", Duration::from_secs(2)).await["ids"], json!([42]));
    let image = next_text(&mut ws, "image", Duration::from_secs(2)).await;
    assert_eq!((image["id"].as_u64(), image["cols"].as_u64()), (Some(42), Some(2)));
}

#[tokio::test]
async fn a_session_made_outside_labdeck_is_read_from_when_it_appears() {
    let tmux = TestTmux::start();
    let dir = tempfile::tempdir().unwrap();
    let app = app_on(&tmux).await;
    eventually("the first session has a reader", Duration::from_secs(3), || control_clients(&tmux) == 1).await;
    tmux.run(&["new-session", "-d", "-s", "outside", "-n", "main", "/bin/sh"]);
    eventually("the new session has a reader", Duration::from_secs(3), || control_clients(&tmux) == 2).await;
    let pane = pane_of(&tmux, "outside:");
    print_in(&tmux, dir.path(), &pane, &picture_bytes(5, "OUTSIDE-END"), "OUTSIDE-END");
    eventually("the picture is kept", Duration::from_secs(3), || kept(&app, &pane) == vec![5]).await;
    assert_eq!(app.state.terminals.readers(), 2);
}

#[tokio::test]
async fn a_session_made_through_labdeck_is_read_even_as_the_first_of_a_tmux_server() {
    let tmux = TestTmux::unstarted();
    let app = app_on(&tmux).await;
    let dir = tempfile::tempdir().unwrap();
    let client = app.login().await;
    let response = client
        .post(app.url("/api/tmux/sessions"))
        .json(&json!({"name": "made", "path": dir.path().to_str().unwrap()}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 201, "{:?}", response.text().await);
    // Sooner than labdeck looks for a server on its own.
    eventually("the session has a reader", Duration::from_secs(2), || control_clients(&tmux) == 1).await;
}

#[tokio::test]
async fn a_reader_that_is_killed_is_started_again_and_the_page_goes_on() {
    let tmux = TestTmux::start();
    let dir = tempfile::tempdir().unwrap();
    let app = app_on(&tmux).await;
    eventually("the session has a reader", Duration::from_secs(3), || control_clients(&tmux) == 1).await;
    let pane = pane_of(&tmux, "base:");
    let mut ws = open(&app, &pane, "native").await;
    next_text(&mut ws, "reset", Duration::from_secs(2)).await;
    let reader = tmux.run(&["list-clients", "-F", "#{client_pid}"]);
    Command::new("kill").args(["-9", reader.trim()]).status().unwrap();
    eventually("another reader", Duration::from_secs(3), || {
        control_clients(&tmux) == 1 && tmux.run(&["list-clients", "-F", "#{client_pid}"]) != reader
    })
    .await;
    // The page is drawn again from the new reader, and is not told the pane is gone.
    let reset = next_text(&mut ws, "reset", Duration::from_secs(5)).await;
    assert_eq!(reset["type"], "reset");
    print_in(&tmux, dir.path(), &pane, &picture_bytes(8, "AFTER-END"), "AFTER-END");
    let (texts, _) = read_until(&mut ws, "AFTER-END", Duration::from_secs(3)).await;
    assert!(texts.iter().any(|t| t["type"] == "image" && t["id"] == 8), "{texts:?}");
    assert!(texts.iter().all(|t| t["type"] != "closed"), "{texts:?}");
}

#[tokio::test]
async fn a_picture_cut_off_by_a_reader_restart_shows_no_text_and_the_next_is_kept() {
    let tmux = TestTmux::start();
    let dir = tempfile::tempdir().unwrap();
    let app = app_on(&tmux).await;
    eventually("the session has a reader", Duration::from_secs(3), || control_clients(&tmux) == 1).await;
    let pane = pane_of(&tmux, "base:");
    let mut ws = open(&app, &pane, "native").await;
    next_text(&mut ws, "reset", Duration::from_secs(2)).await;
    let (head, tail) = PNG.split_at(40);
    print_in(&tmux, dir.path(), &pane, &format!("\x1b_Ga=T,U=1,q=2,f=100,i=129,c=2,r=1,m=1;{head}\x1b\\HEAD-END\r\n"), "HEAD-END");
    read_until(&mut ws, "HEAD-END", Duration::from_secs(3)).await;
    let reader = tmux.run(&["list-clients", "-F", "#{client_name}"]);
    tmux.run(&["detach-client", "-t", reader.trim()]);
    eventually("another reader", Duration::from_secs(3), || {
        control_clients(&tmux) == 1 && tmux.run(&["list-clients", "-F", "#{client_name}"]) != reader
    })
    .await;
    next_text(&mut ws, "reset", Duration::from_secs(5)).await;
    let rest = format!("\x1b_Gm=0,q=2;{tail}\x1b\\\x1b_Ga=p,U=1,q=2,i=129,c=2,r=1\x1b\\TAIL-END\r\n");
    print_in(&tmux, dir.path(), &pane, &rest, "TAIL-END");
    let (texts, bytes) = read_until(&mut ws, "TAIL-END", Duration::from_secs(3)).await;
    let data = String::from_utf8_lossy(&bytes);
    assert!(!data.contains(tail) && !data.contains("\x1b_G"), "no part of the picture is shown: {data:?}");
    assert!(texts.iter().all(|t| t["type"] != "image"), "{texts:?}");
    print_in(&tmux, dir.path(), &pane, &picture_bytes(130, "WHOLE-END"), "WHOLE-END");
    let (texts, _) = read_until(&mut ws, "WHOLE-END", Duration::from_secs(3)).await;
    assert!(texts.iter().any(|t| t["type"] == "image" && t["id"] == 130), "{texts:?}");
}

#[tokio::test]
async fn a_killed_session_loses_its_reader_and_its_pictures_and_a_renamed_one_keeps_both() {
    let tmux = TestTmux::start();
    let dir = tempfile::tempdir().unwrap();
    tmux.run(&["new-session", "-d", "-s", "doomed", "-n", "main", "/bin/sh"]);
    let app = app_on(&tmux).await;
    eventually("both sessions have a reader", Duration::from_secs(3), || control_clients(&tmux) == 2).await;
    let doomed = pane_of(&tmux, "doomed:");
    let base = pane_of(&tmux, "base:");
    print_in(&tmux, dir.path(), &doomed, &picture_bytes(3, "DOOMED-END"), "DOOMED-END");
    eventually("its picture is kept", Duration::from_secs(3), || kept(&app, &doomed) == vec![3]).await;
    tmux.run(&["kill-session", "-t", "doomed"]);
    eventually("its reader went", Duration::from_secs(3), || control_clients(&tmux) == 1 && app.state.terminals.readers() == 1).await;
    eventually("its pictures went", Duration::from_secs(3), || kept(&app, &doomed).is_empty()).await;

    tmux.run(&["rename-session", "-t", "base", "renamed"]);
    print_in(&tmux, dir.path(), &base, &picture_bytes(4, "RENAMED-END"), "RENAMED-END");
    eventually("the renamed session is still read", Duration::from_secs(3), || kept(&app, &base) == vec![4]).await;
    assert_eq!(control_clients(&tmux), 1);
}

#[tokio::test]
async fn a_reader_moved_to_another_session_by_tmux_leaves() {
    let tmux = TestTmux::start();
    tmux.run(&["set-option", "-g", "detach-on-destroy", "off"]);
    tmux.run(&["new-session", "-d", "-s", "doomed", "-n", "main", "/bin/sh"]);
    let _app = app_on(&tmux).await;
    eventually("both sessions have a reader", Duration::from_secs(3), || control_clients(&tmux) == 2).await;
    tmux.run(&["kill-session", "-t", "doomed"]);
    eventually("one reader, on the session left", Duration::from_secs(3), || {
        let clients = tmux.run(&["list-clients", "-F", "#{client_control_mode} #{session_name}"]);
        clients.lines().count() == 1 && clients.trim() == "1 base"
    })
    .await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(control_clients(&tmux), 1);
}

#[tokio::test]
async fn two_pages_on_one_pane_both_get_the_picture() {
    let tmux = TestTmux::start();
    let dir = tempfile::tempdir().unwrap();
    let app = app_on(&tmux).await;
    let pane = pane_of(&tmux, "base:");
    let mut one = open(&app, &pane, "native").await;
    let mut two = open(&app, &pane, "fit").await;
    next_text(&mut one, "reset", Duration::from_secs(2)).await;
    next_text(&mut two, "reset", Duration::from_secs(2)).await;
    print_in(&tmux, dir.path(), &pane, &picture_bytes(11, "BOTH-END"), "BOTH-END");
    for ws in [&mut one, &mut two] {
        let (texts, _) = read_until(ws, "BOTH-END", Duration::from_secs(3)).await;
        assert!(texts.iter().any(|t| t["type"] == "image" && t["id"] == 11), "{texts:?}");
    }
    assert_eq!(app.state.terminals.readers(), 1, "one reader for both");
}

/// CPU time, in clock ticks, of a process so far: `/proc/<pid>/stat` utime + stime.
fn cpu_ticks(pid: &str) -> u64 {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap();
    let after = &stat[stat.rfind(')').unwrap() + 2..];
    let fields: Vec<&str> = after.split(' ').collect();
    fields[11].parse::<u64>().unwrap() + fields[12].parse::<u64>().unwrap()
}

#[tokio::test]
async fn fifty_idle_sessions_are_read_at_no_cost() {
    let tmux = TestTmux::start();
    for n in 0..49 {
        tmux.run(&["new-session", "-d", "-s", &format!("idle{n}"), "-n", "main", "/bin/sh"]);
    }
    let app = app_on(&tmux).await;
    eventually("fifty readers", Duration::from_secs(10), || control_clients(&tmux) == 50).await;
    assert_eq!(app.state.terminals.readers(), 50);
    tokio::time::sleep(Duration::from_secs(1)).await;
    let server = tmux.run(&["display-message", "-p", "#{pid}"]);
    let readers: Vec<String> = tmux.run(&["list-clients", "-F", "#{client_pid}"]).lines().map(str::to_string).collect();
    let before = (cpu_ticks(&server), readers.iter().map(|p| cpu_ticks(p)).sum::<u64>());
    tokio::time::sleep(Duration::from_secs(3)).await;
    let after = (cpu_ticks(&server), readers.iter().map(|p| cpu_ticks(p)).sum::<u64>());
    // A clock tick is 10 ms. Any command labdeck sent would cost the tmux server some.
    assert!(after.0 - before.0 <= 2, "the tmux server spent {} ticks", after.0 - before.0);
    assert!(after.1 - before.1 <= 2, "the readers spent {} ticks", after.1 - before.1);
    assert_eq!(control_clients(&tmux), 50);
}

#[tokio::test]
async fn a_picture_after_a_flood_of_output_is_kept_and_the_flood_is_not_held_up() {
    let tmux = TestTmux::start();
    let dir = tempfile::tempdir().unwrap();
    let app = app_on(&tmux).await;
    eventually("the session has a reader", Duration::from_secs(3), || control_clients(&tmux) == 1).await;
    let pane = pane_of(&tmux, "base:");
    let picture = dir.path().join("picture");
    std::fs::write(&picture, picture_bytes(21, "FLOOD-END")).unwrap();
    // Twenty megabytes of coloured lines, as a build log prints them, then the picture.
    let command = format!(
        "yes \"$(printf '\\033[31mred\\033[0m and some more text to make a line')\" | head -c 20000000; cat {}",
        picture.display()
    );
    let started = Instant::now();
    tmux.run(&["send-keys", "-t", &pane, &command, "Enter"]);
    eventually("the flood ended", Duration::from_secs(60), || tmux.screen(&pane).contains("FLOOD-END")).await;
    let took = started.elapsed();
    eventually("the picture is kept", Duration::from_secs(3), || kept(&app, &pane) == vec![21]).await;
    assert!(took < Duration::from_secs(45), "the flood took {took:?}");
    assert_eq!(control_clients(&tmux), 1);
}

#[tokio::test]
async fn a_restarted_tmux_server_is_read_again_and_its_reused_pane_ids_have_no_old_pictures() {
    let tmux = TestTmux::start();
    let dir = tempfile::tempdir().unwrap();
    let app = app_on(&tmux).await;
    eventually("the session has a reader", Duration::from_secs(3), || control_clients(&tmux) == 1).await;
    let pane = pane_of(&tmux, "base:");
    print_in(&tmux, dir.path(), &pane, &picture_bytes(42, "OLD-END"), "OLD-END");
    eventually("the picture is kept", Duration::from_secs(3), || kept(&app, &pane) == vec![42]).await;
    tmux.run(&["kill-server"]);
    // The old server may still be closing, and turns this one away.
    eventually("a new server starts", Duration::from_secs(3), || {
        tmux.try_run(&["new-session", "-d", "-s", "base", "-n", "main", "-x", "80", "-y", "24", "/bin/sh"]).is_ok()
    })
    .await;
    assert_eq!(pane_of(&tmux, "base:"), pane, "the new server numbers its panes from the start again");
    eventually("the new server is read", Duration::from_secs(8), || control_clients(&tmux) == 1).await;
    eventually("the old pictures went", Duration::from_secs(3), || kept(&app, &pane).is_empty()).await;
    let mut ws = open(&app, &pane, "native").await;
    next_text(&mut ws, "reset", Duration::from_secs(2)).await;
    assert_eq!(next_text(&mut ws, "images", Duration::from_secs(2)).await["ids"], json!([]));
    print_in(&tmux, dir.path(), &pane, &picture_bytes(42, "NEW-END"), "NEW-END");
    let (texts, _) = read_until(&mut ws, "NEW-END", Duration::from_secs(3)).await;
    assert!(texts.iter().any(|t| t["type"] == "image" && t["id"] == 42), "{texts:?}");
}

/// A terminal attached to the session through a real pty, as the owner's own tmux client is.
struct Terminal {
    child: Child,
    tmux: String,
}

impl Terminal {
    fn attach(tmux: &TestTmux, session: &str) -> Terminal {
        let before = Self::ttys(tmux);
        let command = format!("{} -L {} -f /dev/null attach -t {session}", tmux_bin().display(), tmux.socket);
        let child = Command::new("script")
            .args(["-q", "-c", &command, "/dev/null"])
            .env("TERM", "xterm")
            .env_remove("TMUX")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let mut terminal = Terminal { child, tmux: String::new() };
        for _ in 0..50 {
            if let Some(found) = Self::ttys(tmux).into_iter().find(|t| !before.contains(t)) {
                terminal.tmux = found;
                return terminal;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        panic!("the terminal never attached");
    }

    /// The non-control clients: "<tty> <pid>".
    fn ttys(tmux: &TestTmux) -> Vec<String> {
        let clients = tmux.try_run(&["list-clients", "-F", "#{client_control_mode} #{client_tty} #{client_pid}"]).unwrap_or_default();
        clients.lines().filter_map(|l| l.strip_prefix("0 ")).map(str::to_string).collect()
    }

    /// Sets the terminal's size, as a window manager resizing it would.
    fn resize(&self, cols: u32, rows: u32) {
        let (tty, pid) = self.tmux.split_once(' ').unwrap();
        assert!(Command::new("stty").args(["-F", tty, "cols", &cols.to_string(), "rows", &rows.to_string()]).status().unwrap().success());
        Command::new("kill").args(["-WINCH", pid]).status().unwrap();
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[tokio::test]
async fn the_reader_leaves_every_window_the_size_the_terminal_gives_it() {
    let tmux = TestTmux::start();
    let terminal = Terminal::attach(&tmux, "base");
    terminal.resize(100, 30);
    // A status line takes a row of the terminal.
    eventually("the terminal sized the window", Duration::from_secs(3), || window_size(&tmux, "base:") == "100x29").await;
    let _app = app_on(&tmux).await;
    eventually("the session has a reader", Duration::from_secs(3), || control_clients(&tmux) == 1).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(window_size(&tmux, "base:"), "100x29", "the reader attached and changed nothing");
    terminal.resize(90, 25);
    eventually("the window follows the terminal", Duration::from_secs(3), || window_size(&tmux, "base:") == "90x24").await;
    // The terminal goes; the reader stays, and the window keeps its size.
    drop(terminal);
    eventually("the terminal went", Duration::from_secs(3), || Terminal::ttys(&tmux).is_empty()).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(control_clients(&tmux), 1);
    assert_eq!(window_size(&tmux, "base:"), "90x24");
}

#[tokio::test]
async fn a_terminal_that_attaches_after_the_reader_sizes_the_window() {
    let tmux = TestTmux::start();
    let _app = app_on(&tmux).await;
    eventually("the session has a reader", Duration::from_secs(3), || control_clients(&tmux) == 1).await;
    assert_eq!(window_size(&tmux, "base:"), "80x24", "a reader alone sizes nothing");
    let terminal = Terminal::attach(&tmux, "base");
    terminal.resize(120, 35);
    eventually("the terminal sized the window", Duration::from_secs(3), || window_size(&tmux, "base:") == "120x34").await;
}

#[tokio::test]
async fn a_page_sizes_the_window_while_it_looks_and_then_the_terminal_has_it_back() {
    let tmux = TestTmux::start();
    let terminal = Terminal::attach(&tmux, "base");
    terminal.resize(100, 30);
    eventually("the terminal sized the window", Duration::from_secs(3), || window_size(&tmux, "base:") == "100x29").await;
    let app = app_on(&tmux).await;
    eventually("the session has a reader", Duration::from_secs(3), || control_clients(&tmux) == 1).await;
    let pane = pane_of(&tmux, "base:");
    let mut ws = open_sized(&app, &pane, "fit", 120, 40).await;
    next_text(&mut ws, "reset", Duration::from_secs(2)).await;
    eventually("the page sized the window", Duration::from_secs(3), || window_size(&tmux, "base:") == "120x40").await;
    ws.send(Message::Text(json!({"type": "resize", "cols": 110, "rows": 35}).to_string().into())).await.unwrap();
    eventually("the page sized it again", Duration::from_secs(3), || window_size(&tmux, "base:") == "110x35").await;
    ws.close(None).await.unwrap();
    drop(ws);
    eventually("the terminal has it back", Duration::from_secs(3), || window_size(&tmux, "base:") == "100x29").await;
    eventually("the sizing client went and the reader stays", Duration::from_secs(3), || control_clients(&tmux) == 1).await;
    terminal.resize(90, 25);
    eventually("and the window follows the terminal again", Duration::from_secs(3), || window_size(&tmux, "base:") == "90x24").await;
    // A page that does not size windows changes nothing.
    let mut native = open(&app, &pane, "native").await;
    next_text(&mut native, "reset", Duration::from_secs(2)).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(window_size(&tmux, "base:"), "90x24");
}

/// A stand-in for Claude Code: it draws a picture when it starts and, on Ctrl-L, draws the screen
/// again, sending the picture again unless `never`; `late`, it shows the picture's cells only from
/// the first key on. It notes every byte it is sent, with the time.
struct Fake {
    dir: tempfile::TempDir,
}

impl Fake {
    fn new() -> Fake {
        let dir = tempfile::tempdir().unwrap();
        let python = String::from_utf8(Command::new("sh").args(["-c", "readlink -f \"$(command -v python3)\""]).output().unwrap().stdout).unwrap();
        // tmux names the program by the file it was started as: links to python called `claude` and `agy`.
        std::os::unix::fs::symlink(python.trim(), dir.path().join("claude")).unwrap();
        std::os::unix::fs::symlink(python.trim(), dir.path().join("agy")).unwrap();
        std::fs::write(
            dir.path().join("fake.py"),
            format!(
                r#"
import os, sys, time, tty
never = sys.argv[1] == "never"
late = sys.argv[1] == "late"
bg = sys.argv[1] == "bg"
on_second = sys.argv[1] == "second"
redraws_seen = 0
shown = not late
log = open(sys.argv[2], "a", buffering=1)
picture = b"\x1b_Ga=T,U=1,q=2,f=100,i=77,c=2,r=1;{PNG}\x1b\\"
cells = "\x1b[38;5;77m\U0010EEEE̅̅\U0010EEEE̅̍\x1b[39m".encode()
def draw(send):
    os.write(1, (picture if send else b"") + b"\x1b[H\x1b[2J" + (cells if shown else b"") + b"\r\nFAKE-READY\r\n")
if bg:
    draw(True)
    while True:
        time.sleep(60)
tty.setraw(0)
draw(True)
while True:
    data = os.read(0, 1024)
    if not data:
        break
    log.write("%f %s\n" % (time.time(), data.hex()))
    if b"\x0c" in data:
        redraws_seen += 1
        if on_second:
            draw(redraws_seen >= 2)
        else:
            draw(not never)
    elif not shown:
        # Its placeholders come on screen with the first key, the picture itself long sent.
        shown = True
        draw(False)
"#
            ),
        )
        .unwrap();
        Fake { dir }
    }

    /// The command that runs it under `name` (a link to python made here, or another).
    fn command(&self, name: &str, mode: &str) -> String {
        let program: PathBuf = if name == "claude" || name == "agy" { self.dir.path().join(name) } else { PathBuf::from(name) };
        format!("{} -I {} {mode} {}", program.display(), self.dir.path().join("fake.py").display(), self.log().display())
    }

    fn log(&self) -> PathBuf {
        self.dir.path().join("log")
    }

    /// When it was sent each Ctrl-L, and when each other key.
    fn received(&self) -> (Vec<f64>, Vec<f64>) {
        let text = std::fs::read_to_string(self.log()).unwrap_or_default();
        let (mut redraws, mut keys) = (Vec::new(), Vec::new());
        for line in text.lines() {
            let (when, hex) = line.split_once(' ').unwrap();
            let when: f64 = when.parse().unwrap();
            if hex.contains("0c") {
                redraws.push(when);
            } else {
                keys.push(when);
            }
        }
        (redraws, keys)
    }
}

/// Starts the fake in its own window, before labdeck reads the session; gives its pane.
fn start_fake(tmux: &TestTmux, fake: &Fake, name: &str, mode: &str) -> String {
    tmux.run(&["new-window", "-d", "-t", "base:", "-n", "fake", &fake.command(name, mode)]);
    let pane = pane_of(tmux, "base:fake");
    tmux.wait_for(&pane, "FAKE-READY");
    pane
}

#[tokio::test]
async fn a_picture_drawn_before_labdeck_read_the_pane_is_asked_for_again() {
    let tmux = TestTmux::start();
    let fake = Fake::new();
    let pane = start_fake(&tmux, &fake, "claude", "resend");
    let app = app_on(&tmux).await;
    eventually("the session has a reader", Duration::from_secs(3), || control_clients(&tmux) == 1).await;
    assert!(kept(&app, &pane).is_empty(), "drawn before labdeck read it");
    let mut ws = open(&app, &pane, "native").await;
    next_text(&mut ws, "reset", Duration::from_secs(2)).await;
    assert_eq!(next_text(&mut ws, "images", Duration::from_secs(2)).await["ids"], json!([]));
    let image = next_text(&mut ws, "image", Duration::from_secs(5)).await;
    assert_eq!(image["id"], 77);
    assert_eq!(fake.received().0.len(), 1, "asked once");
}

#[tokio::test]
async fn a_pane_whose_pictures_labdeck_has_is_not_asked() {
    let tmux = TestTmux::start();
    let app = app_on(&tmux).await;
    eventually("the session has a reader", Duration::from_secs(3), || control_clients(&tmux) == 1).await;
    let fake = Fake::new();
    let pane = start_fake(&tmux, &fake, "claude", "resend");
    eventually("the picture is kept", Duration::from_secs(3), || kept(&app, &pane) == vec![77]).await;
    let mut ws = open(&app, &pane, "native").await;
    next_text(&mut ws, "reset", Duration::from_secs(2)).await;
    assert_eq!(next_text(&mut ws, "image", Duration::from_secs(2)).await["id"], 77);
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert!(fake.received().0.is_empty(), "no Ctrl-L");
}

#[tokio::test]
async fn only_claude_code_is_asked_to_draw_again() {
    let tmux = TestTmux::start();
    let fake = Fake::new();
    let python = String::from_utf8(Command::new("sh").args(["-c", "command -v python3"]).output().unwrap().stdout).unwrap();
    let pane = start_fake(&tmux, &fake, python.trim(), "resend");
    let app = app_on(&tmux).await;
    eventually("the session has a reader", Duration::from_secs(3), || control_clients(&tmux) == 1).await;
    let mut ws = open(&app, &pane, "native").await;
    next_text(&mut ws, "reset", Duration::from_secs(2)).await;
    let texts = texts_within(&mut ws, Duration::from_secs(2)).await;
    assert!(texts.iter().all(|t| t["type"] != "image"), "{texts:?}");
    assert!(fake.received().0.is_empty(), "no Ctrl-L for another program");
}

#[tokio::test]
async fn a_pane_is_asked_once_however_often_it_is_opened() {
    let tmux = TestTmux::start();
    let fake = Fake::new();
    let pane = start_fake(&tmux, &fake, "claude", "never");
    let app = app_on(&tmux).await;
    eventually("the session has a reader", Duration::from_secs(3), || control_clients(&tmux) == 1).await;
    // Not for so long that the second try comes, which a page that still looks gets.
    let began = Instant::now();
    for n in 0..4 {
        if n > 1 && began.elapsed() > labdeck::tmux::control::RETRY_PAUSE / 2 {
            break;
        }
        let mut ws = open(&app, &pane, "native").await;
        next_text(&mut ws, "reset", Duration::from_secs(2)).await;
        tokio::time::sleep(Duration::from_millis(400)).await;
    }
    eventually("asked", Duration::from_secs(4), || !fake.received().0.is_empty()).await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(fake.received().0.len(), 1, "asked once in {:?}", labdeck::tmux::control::ASK_AGAIN);
}

#[tokio::test]
async fn ctrl_l_waits_until_nothing_has_been_typed_for_a_while() {
    let tmux = TestTmux::start();
    let fake = Fake::new();
    let pane = start_fake(&tmux, &fake, "claude", "late");
    let app = app_on(&tmux).await;
    eventually("the session has a reader", Duration::from_secs(3), || control_clients(&tmux) == 1).await;
    let mut typing = open(&app, &pane, "native").await;
    next_text(&mut typing, "reset", Duration::from_secs(2)).await;
    // Typed through one page the whole time another opens the pane, and for three seconds after.
    for n in 0..10 {
        typing.send(Message::Binary(b"x".to_vec().into())).await.unwrap();
        tokio::time::sleep(Duration::from_millis(300)).await;
        if n == 1 {
            let mut other = open(&app, &pane, "native").await;
            next_text(&mut other, "reset", Duration::from_secs(2)).await;
        }
    }
    eventually("asked", Duration::from_secs(6), || !fake.received().0.is_empty()).await;
    let (redraws, keys) = fake.received();
    let last_key = keys.iter().cloned().fold(0.0, f64::max);
    let quiet = labdeck::tmux::control::QUIET.as_secs_f64();
    assert!(redraws[0] - last_key >= quiet - 0.1, "Ctrl-L {:.2}s after the last key", redraws[0] - last_key);
    assert_eq!(keys.len(), 10);
    let image = next_text(&mut typing, "image", Duration::from_secs(3)).await;
    assert_eq!(image["id"], 77);
}

#[tokio::test]
async fn ctrl_l_waits_for_a_terminal_that_types_too() {
    let tmux = TestTmux::start();
    let fake = Fake::new();
    let pane = start_fake(&tmux, &fake, "claude", "late");
    tmux.run(&["select-window", "-t", "base:fake"]);
    let mut terminal = Terminal::attach(&tmux, "base");
    let app = app_on(&tmux).await;
    eventually("the session has a reader", Duration::from_secs(3), || control_clients(&tmux) == 1).await;
    // The owner types in a terminal while a page opens the pane, however long that takes.
    use std::io::Write;
    let mut input = terminal.child.stdin.take().unwrap();
    let typing = std::thread::spawn(move || {
        for _ in 0..12 {
            input.write_all(b"y").unwrap();
            input.flush().unwrap();
            std::thread::sleep(Duration::from_millis(300));
        }
        input
    });
    tokio::time::sleep(Duration::from_millis(600)).await;
    let mut ws = open(&app, &pane, "native").await;
    next_text(&mut ws, "reset", Duration::from_secs(2)).await;
    eventually("asked", Duration::from_secs(8), || !fake.received().0.is_empty()).await;
    let _input = typing.join().unwrap();
    let (redraws, keys) = fake.received();
    let last_key = keys.iter().cloned().fold(0.0, f64::max);
    assert!(!keys.is_empty(), "the terminal's keys reached the program");
    // tmux keeps a terminal's last key in whole seconds.
    assert!(redraws[0] - last_key >= 1.0, "Ctrl-L {:.2}s after the terminal's last key", redraws[0] - last_key);
}

#[tokio::test]
async fn a_session_killed_while_a_picture_streams_closes_its_page_and_frees_its_state() {
    let tmux = TestTmux::start();
    let dir = tempfile::tempdir().unwrap();
    tmux.run(&["new-session", "-d", "-s", "stream", "-n", "main", "/bin/sh"]);
    let app = app_on(&tmux).await;
    eventually("both sessions have a reader", Duration::from_secs(3), || control_clients(&tmux) == 2).await;
    let stream_pane = pane_of(&tmux, "stream:");
    let base_pane = pane_of(&tmux, "base:");
    let mut ws = open(&app, &stream_pane, "fit").await;
    next_text(&mut ws, "reset", Duration::from_secs(2)).await;
    // Start a chunked picture and leave it unfinished (holding bytes in `Kept`).
    let (head, _) = PNG.split_at(40);
    print_in(&tmux, dir.path(), &stream_pane, &format!("\x1b_Ga=T,U=1,q=2,f=100,i=55,c=2,r=1,m=1;{head}\x1b\\MID-STREAM\r\n"), "MID-STREAM");
    read_until(&mut ws, "MID-STREAM", Duration::from_secs(3)).await;
    let parsed: PaneId = stream_pane.parse().unwrap();
    assert!(app.state.terminals.pictures().held(&parsed) > 0, "unfinished picture bytes are held");

    // Kill the session while the picture is mid-stream.
    tmux.run(&["kill-session", "-t", "stream"]);
    let closed = next_text(&mut ws, "closed", Duration::from_secs(5)).await;
    assert_eq!(closed["reason"], "gone");
    drop(ws);
    eventually("killed session's reader and held state are cleaned up", Duration::from_secs(3), || {
        control_clients(&tmux) == 1
            && app.state.terminals.readers() == 1
            && kept(&app, &stream_pane).is_empty()
            && app.state.terminals.pictures().held(&parsed) == 0
    })
    .await;

    // The surviving session keeps reading new pictures normally.
    print_in(&tmux, dir.path(), &base_pane, &picture_bytes(66, "SURVIVED-END"), "SURVIVED-END");
    eventually("surviving session keeps its picture", Duration::from_secs(3), || kept(&app, &base_pane) == vec![66]).await;
}

#[tokio::test]
async fn two_panes_reusing_one_picture_id_keep_their_own_pictures() {
    // Another 1×1 PNG, distinct from `PNG`.
    const OTHER: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";
    let tmux = TestTmux::start();
    let dir = tempfile::tempdir().unwrap();
    tmux.run(&["new-window", "-d", "-t", "base:", "-n", "second", "/bin/sh"]);
    let app = app_on(&tmux).await;
    eventually("the session has a reader", Duration::from_secs(3), || control_clients(&tmux) == 1).await;
    let first = pane_of(&tmux, "base:main");
    let second = pane_of(&tmux, "base:second");
    let cells = "\x1b[38;5;42m\u{10EEEE}\u{0305}\u{0305}\u{10EEEE}\u{0305}\u{030D}\x1b[39m\r\n";
    print_in(&tmux, dir.path(), &first, &format!("\x1b_Ga=T,U=1,q=2,f=100,i=42,c=2,r=1;{PNG}\x1b\\{cells}ONE-END\r\n"), "ONE-END");
    print_in(&tmux, dir.path(), &second, &format!("\x1b_Ga=T,U=1,q=2,f=100,i=42,c=3,r=2;{OTHER}\x1b\\{cells}TWO-END\r\n"), "TWO-END");
    eventually("both panes have id 42", Duration::from_secs(3), || kept(&app, &first) == vec![42] && kept(&app, &second) == vec![42]).await;

    let mut ws1 = open(&app, &first, "native").await;
    let mut ws2 = open(&app, &second, "native").await;
    next_text(&mut ws1, "reset", Duration::from_secs(2)).await;
    next_text(&mut ws2, "reset", Duration::from_secs(2)).await;
    let img1 = next_text(&mut ws1, "image", Duration::from_secs(2)).await;
    let img2 = next_text(&mut ws2, "image", Duration::from_secs(2)).await;
    assert_eq!((img1["id"].as_u64(), img1["png"].as_str()), (Some(42), Some(PNG)));
    assert_eq!((img2["id"].as_u64(), img2["png"].as_str()), (Some(42), Some(OTHER)));

    // Deleting id 42 in the first pane leaves the second pane's picture untouched.
    print_in(&tmux, dir.path(), &first, "\x1b_Ga=d,d=i,i=42,q=2\x1b\\DEL-END\r\n", "DEL-END");
    eventually("first pane deleted id 42", Duration::from_secs(3), || kept(&app, &first).is_empty()).await;
    assert_eq!(kept(&app, &second), vec![42]);
}

#[tokio::test]
async fn two_pages_on_one_pane_ask_claude_once_and_both_get_the_picture() {
    let tmux = TestTmux::start();
    let fake = Fake::new();
    let pane = start_fake(&tmux, &fake, "claude", "resend");
    let app = app_on(&tmux).await;
    eventually("the session has a reader", Duration::from_secs(3), || control_clients(&tmux) == 1).await;
    let (mut one, mut two) = tokio::join!(open(&app, &pane, "native"), open(&app, &pane, "native"));
    next_text(&mut one, "reset", Duration::from_secs(2)).await;
    next_text(&mut two, "reset", Duration::from_secs(2)).await;
    assert_eq!(next_text(&mut one, "image", Duration::from_secs(5)).await["id"], 77);
    assert_eq!(next_text(&mut two, "image", Duration::from_secs(5)).await["id"], 77);
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(fake.received().0.len(), 1, "two pages together still ask once");
}

#[tokio::test]
async fn two_pages_both_recover_when_the_reader_restarts_mid_picture() {
    let tmux = TestTmux::start();
    let dir = tempfile::tempdir().unwrap();
    let app = app_on(&tmux).await;
    eventually("the session has a reader", Duration::from_secs(3), || control_clients(&tmux) == 1).await;
    let pane = pane_of(&tmux, "base:");
    let mut one = open(&app, &pane, "native").await;
    let mut two = open(&app, &pane, "native").await;
    next_text(&mut one, "reset", Duration::from_secs(2)).await;
    next_text(&mut two, "reset", Duration::from_secs(2)).await;

    let (head, _) = PNG.split_at(40);
    print_in(&tmux, dir.path(), &pane, &format!("\x1b_Ga=T,U=1,q=2,f=100,i=88,c=2,r=1,m=1;{head}\x1b\\HALF-END\r\n"), "HALF-END");
    read_until(&mut one, "HALF-END", Duration::from_secs(3)).await;
    read_until(&mut two, "HALF-END", Duration::from_secs(3)).await;

    let reader = tmux.run(&["list-clients", "-F", "#{client_pid}"]);
    Command::new("kill").args(["-9", reader.trim()]).status().unwrap();
    next_text(&mut one, "reset", Duration::from_secs(5)).await;
    next_text(&mut two, "reset", Duration::from_secs(5)).await;

    print_in(&tmux, dir.path(), &pane, &picture_bytes(89, "RECOVERED-END"), "RECOVERED-END");
    for ws in [&mut one, &mut two] {
        let (texts, _) = read_until(ws, "RECOVERED-END", Duration::from_secs(3)).await;
        assert!(texts.iter().any(|t| t["type"] == "image" && t["id"] == 89), "{texts:?}");
        assert!(texts.iter().all(|t| t["type"] != "closed"), "{texts:?}");
    }
}

#[tokio::test]
async fn ctrl_l_is_skipped_when_the_picture_arrives_while_waiting_for_quiet() {
    let tmux = TestTmux::start();
    let fake = Fake::new();
    let pane = start_fake(&tmux, &fake, "claude", "late");
    let app = app_on(&tmux).await;
    eventually("the session has a reader", Duration::from_secs(3), || control_clients(&tmux) == 1).await;
    let mut typing = open(&app, &pane, "native").await;
    next_text(&mut typing, "reset", Duration::from_secs(2)).await;
    // Type so placeholders appear (missing id 77) and keep typing so `redraw` waits for `QUIET`.
    for n in 0..4 {
        typing.send(Message::Binary(b"x".to_vec().into())).await.unwrap();
        tokio::time::sleep(Duration::from_millis(300)).await;
        if n == 1 {
            let mut other = open(&app, &pane, "native").await;
            next_text(&mut other, "reset", Duration::from_secs(2)).await;
        }
    }
    // While `redraw` is waiting for quiet, the picture itself arrives (e.g. a resize or manual redraw).
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("arrived");
    std::fs::write(&file, format!("\x1b_Ga=T,U=1,q=2,f=100,i=77,c=2,r=1;{PNG}\x1b\\")).unwrap();
    // Write straight to the pane's tty so the fake process is not sent any key.
    let tty = tmux.run(&["display-message", "-p", "-t", &pane, "#{pane_tty}"]);
    let bytes = std::fs::read(&file).unwrap();
    std::fs::write(tty.trim(), bytes).unwrap();
    eventually("picture 77 is now kept", Duration::from_secs(3), || kept(&app, &pane) == vec![77]).await;
    // Wait past QUIET: since id 77 already arrived, no Ctrl-L is sent.
    tokio::time::sleep(labdeck::tmux::control::QUIET + Duration::from_secs(1)).await;
    assert!(fake.received().0.is_empty(), "no Ctrl-L once the missing picture arrived");
}

#[tokio::test]
async fn the_reader_never_resizes_a_real_terminal_under_smallest_or_largest_window_size() {
    let tmux = TestTmux::start();
    // An unattached custom-size session keeps its size too.
    tmux.run(&["new-session", "-d", "-s", "custom", "-n", "main", "-x", "200", "-y", "50", "/bin/sh"]);
    for mode in ["smallest", "largest"] {
        tmux.run(&["set-option", "-g", "window-size", mode]);
        let terminal = Terminal::attach(&tmux, "base");
        // Larger than 80×24, then smaller than 80×24: the reader must never clamp either way.
        terminal.resize(132, 40);
        eventually("terminal set 132x39", Duration::from_secs(3), || window_size(&tmux, "base:") == "132x39").await;
        let app = app_on(&tmux).await;
        eventually("both sessions have readers", Duration::from_secs(3), || control_clients(&tmux) == 2).await;
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert_eq!(window_size(&tmux, "base:"), "132x39", "mode={mode}: reader kept 132x39");
        assert_eq!(window_size(&tmux, "custom:"), "200x50", "mode={mode}: reader kept unattached 200x50");
        terminal.resize(60, 18);
        eventually("terminal set 60x17", Duration::from_secs(3), || window_size(&tmux, "base:") == "60x17").await;
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert_eq!(window_size(&tmux, "base:"), "60x17", "mode={mode}: reader kept 60x17");
        app.state.terminals.shutdown().await;
        eventually("readers stopped", Duration::from_secs(3), || control_clients(&tmux) == 0).await;
        drop(terminal);
        eventually("terminal detached", Duration::from_secs(3), || Terminal::ttys(&tmux).is_empty()).await;
    }
}

#[tokio::test]
async fn a_wrapped_claude_behind_bash_is_asked_once() {
    let tmux = TestTmux::start();
    let fake = Fake::new();
    // A trailing command stops bash from replacing itself with `exec`, mirroring a bash function wrapper.
    // `exec` takes the place of the shell tmux starts, which dash would leave in front of bash.
    let wrapped = format!("exec bash -c '{}; status=$?; exit $status'", fake.command("claude", "resend"));
    tmux.run(&["new-window", "-d", "-t", "base:", "-n", "wrapped", &wrapped]);
    let pane = pane_of(&tmux, "base:wrapped");
    tmux.wait_for(&pane, "FAKE-READY");
    assert_eq!(
        tmux.run(&["display-message", "-p", "-t", &pane, "#{pane_current_command}"]),
        "bash",
        "tmux reports the wrapper bash rather than claude"
    );
    let app = app_on(&tmux).await;
    eventually("the session has a reader", Duration::from_secs(3), || control_clients(&tmux) == 1).await;
    assert!(kept(&app, &pane).is_empty(), "drawn before labdeck read it");

    let mut ws = open(&app, &pane, "native").await;
    next_text(&mut ws, "reset", Duration::from_secs(2)).await;
    assert_eq!(next_text(&mut ws, "images", Duration::from_secs(2)).await["ids"], json!([]));
    let image = next_text(&mut ws, "image", Duration::from_secs(5)).await;
    assert_eq!(image["id"], 77);

    // Reopening the pane does not trigger a second Ctrl-L.
    let mut second = open(&app, &pane, "native").await;
    next_text(&mut second, "reset", Duration::from_secs(2)).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(fake.received().0.len(), 1, "wrapped claude asked once");
}

#[tokio::test]
async fn plain_bash_does_not_get_ctrl_l() {
    let tmux = TestTmux::start();
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("ctrl-l.log");
    tmux.run(&["new-window", "-d", "-t", "base:", "-n", "shell", "bash --norc --noprofile -i"]);
    let pane = pane_of(&tmux, "base:shell");
    let setup = format!(
        "bind -x '\"\\C-l\": echo GOT-CTRL-L >> {}'; printf '\\033[38;5;77m\\U10EEEE\\u0305\\u0305\\U10EEEE\\u0305\\u030D\\033[39m\\nBASH-%s\\n' READY",
        log.display()
    );
    tmux.run(&["send-keys", "-t", &pane, &setup, "Enter"]);
    tmux.wait_for(&pane, "BASH-READY");
    assert_eq!(tmux.run(&["display-message", "-p", "-t", &pane, "#{pane_current_command}"]), "bash");

    let app = app_on(&tmux).await;
    eventually("the session has a reader", Duration::from_secs(3), || control_clients(&tmux) == 1).await;
    let mut ws = open(&app, &pane, "native").await;
    next_text(&mut ws, "reset", Duration::from_secs(2)).await;
    let texts = texts_within(&mut ws, labdeck::tmux::control::QUIET + Duration::from_secs(1)).await;
    assert!(texts.iter().all(|t| t["type"] != "image"), "{texts:?}");
    let recorded = std::fs::read_to_string(&log).unwrap_or_default();
    assert!(recorded.is_empty(), "plain bash must never receive Ctrl-L, got: {recorded:?}");
}

#[tokio::test]
async fn a_background_claude_with_bash_in_front_does_not_get_ctrl_l() {
    let tmux = TestTmux::start();
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("ctrl-l.log");
    let fake = Fake::new();
    tmux.run(&["new-window", "-d", "-t", "base:", "-n", "bg", "bash --norc --noprofile -i"]);
    let pane = pane_of(&tmux, "base:bg");
    let setup = format!(
        "bind -x '\"\\C-l\": echo GOT-CTRL-L >> {}'; {} </dev/null &",
        log.display(),
        fake.command("claude", "bg")
    );
    tmux.run(&["send-keys", "-t", &pane, &setup, "Enter"]);
    tmux.wait_for(&pane, "FAKE-READY");
    // Return bash to a clean prompt so it is unambiguously in the foreground.
    tmux.run(&["send-keys", "-t", &pane, "Enter"]);
    assert_eq!(tmux.run(&["display-message", "-p", "-t", &pane, "#{pane_current_command}"]), "bash");
    // Confirm the background `claude` is live on this tty without `+`, while `bash` has `+`.
    let tty = tmux.run(&["display-message", "-p", "-t", &pane, "#{pane_tty}"]);
    let ps = String::from_utf8(
        Command::new("ps").args(["-t", tty.trim(), "-o", "stat=,comm="]).output().unwrap().stdout,
    )
    .unwrap();
    assert!(
        ps.lines().any(|l| {
            let mut parts = l.split_whitespace();
            matches!((parts.next(), parts.next()), (Some(stat), Some("claude")) if !stat.contains('+'))
        }),
        "expected a background claude without '+' on {tty}, got:\n{ps}"
    );
    assert!(
        ps.lines().any(|l| {
            let mut parts = l.split_whitespace();
            matches!((parts.next(), parts.next()), (Some(stat), Some("bash")) if stat.contains('+'))
        }),
        "expected foreground bash with '+' on {tty}, got:\n{ps}"
    );

    let app = app_on(&tmux).await;
    eventually("the session has a reader", Duration::from_secs(3), || control_clients(&tmux) == 1).await;
    let mut ws = open(&app, &pane, "native").await;
    next_text(&mut ws, "reset", Duration::from_secs(2)).await;
    let texts = texts_within(&mut ws, labdeck::tmux::control::QUIET + Duration::from_secs(1)).await;
    assert!(texts.iter().all(|t| t["type"] != "image"), "{texts:?}");
    let recorded = std::fs::read_to_string(&log).unwrap_or_default();
    assert!(recorded.is_empty(), "foreground bash must not receive Ctrl-L, got: {recorded:?}");
    assert!(fake.received().0.is_empty(), "background claude must not receive Ctrl-L");
}

#[tokio::test]
async fn another_program_behind_bash_does_not_get_ctrl_l() {
    let tmux = TestTmux::start();
    let fake = Fake::new();
    let wrapped = format!("exec bash -c '{}; status=$?; exit $status'", fake.command("agy", "resend"));
    tmux.run(&["new-window", "-d", "-t", "base:", "-n", "other", &wrapped]);
    let pane = pane_of(&tmux, "base:other");
    tmux.wait_for(&pane, "FAKE-READY");
    assert_eq!(tmux.run(&["display-message", "-p", "-t", &pane, "#{pane_current_command}"]), "bash");

    let app = app_on(&tmux).await;
    eventually("the session has a reader", Duration::from_secs(3), || control_clients(&tmux) == 1).await;
    let mut ws = open(&app, &pane, "native").await;
    next_text(&mut ws, "reset", Duration::from_secs(2)).await;
    let texts = texts_within(&mut ws, labdeck::tmux::control::QUIET + Duration::from_secs(1)).await;
    assert!(texts.iter().all(|t| t["type"] != "image"), "{texts:?}");
    assert!(fake.received().0.is_empty(), "another program behind bash must never receive Ctrl-L");
}

#[tokio::test]
async fn a_single_passthrough_chunked_picture_drawn_while_no_page_looks_is_kept() {
    let tmux = TestTmux::start();
    tmux.run(&["set-option", "-g", "allow-passthrough", "on"]);
    let dir = tempfile::tempdir().unwrap();
    let app = app_on(&tmux).await;
    eventually("the session has a reader", Duration::from_secs(3), || control_clients(&tmux) == 1).await;
    let pane = pane_of(&tmux, "base:");
    let (a, rest) = PNG.split_at(40);
    let (b, c) = rest.split_at(20);
    // Exact real Claude Code 2.1.354 format: all chunks and placement inside one ESC P tmux; … ESC \.
    let stream = format!(
        "\x1bPtmux;\x1b\x1b_Ga=T,U=1,q=2,f=100,i=241,c=25,r=8,p=1,m=1;{a}\x1b\x1b\\\x1b\x1b_Gm=1,q=2;{b}\x1b\x1b\\\x1b\x1b_Gm=0,q=2;{c}\x1b\x1b\\\x1b\x1b_Ga=p,U=1,q=2,i=241,c=25,r=8,p=1\x1b\x1b\\\x1b\\\x1b[38;5;241m\u{10EEEE}\u{0305}\u{0305}\x1b[39m\r\nCHUNKED-END\r\n"
    );
    print_in(&tmux, dir.path(), &pane, &stream, "CHUNKED-END");
    eventually("chunked picture is kept", Duration::from_secs(3), || kept(&app, &pane) == vec![241]).await;
    let mut ws = open(&app, &pane, "native").await;
    next_text(&mut ws, "reset", Duration::from_secs(2)).await;
    assert_eq!(next_text(&mut ws, "images", Duration::from_secs(2)).await["ids"], json!([241]));
    let image = next_text(&mut ws, "image", Duration::from_secs(2)).await;
    assert_eq!((image["id"].as_u64(), image["cols"].as_u64(), image["rows"].as_u64()), (Some(241), Some(25), Some(8)));
}

#[tokio::test]
async fn a_pane_still_missing_pictures_retries_and_recovers_after_a_missed_ctrl_l() {
    let tmux = TestTmux::start();
    let fake = Fake::new();
    let pane = start_fake(&tmux, &fake, "claude", "second");
    let app = app_on(&tmux).await;
    eventually("the session has a reader", Duration::from_secs(3), || control_clients(&tmux) == 1).await;
    let mut ws = open(&app, &pane, "native").await;
    next_text(&mut ws, "reset", Duration::from_secs(2)).await;
    assert_eq!(next_text(&mut ws, "images", Duration::from_secs(2)).await["ids"], json!([]));
    // First Ctrl-L yields no picture; after a pause it asks again and recovers.
    let image = next_text(&mut ws, "image", Duration::from_secs(10)).await;
    assert_eq!(image["id"], 77);
    assert_eq!(fake.received().0.len(), 2, "asked twice, then stopped once picture arrived");
    tokio::time::sleep(Duration::from_secs(4)).await;
    assert_eq!(fake.received().0.len(), 2, "no third ask after recovery");
}

#[tokio::test]
async fn a_pane_never_sending_pictures_is_asked_at_most_three_times_per_page_opening() {
    let tmux = TestTmux::start();
    let fake = Fake::new();
    let pane = start_fake(&tmux, &fake, "claude", "never");
    let app = app_on(&tmux).await;
    eventually("the session has a reader", Duration::from_secs(3), || control_clients(&tmux) == 1).await;
    let mut ws = open(&app, &pane, "native").await;
    next_text(&mut ws, "reset", Duration::from_secs(2)).await;
    eventually("asked 3 times", Duration::from_secs(12), || fake.received().0.len() == 3).await;
    tokio::time::sleep(Duration::from_secs(4)).await;
    assert_eq!(fake.received().0.len(), 3, "capped at 3 automatic asks per page opening");
}

#[tokio::test]
async fn a_user_redraw_request_asks_claude_at_once_and_never_sends_ctrl_l_to_bash() {
    let tmux = TestTmux::start();
    let fake = Fake::new();
    let pane = start_fake(&tmux, &fake, "claude", "second");
    let app = app_on(&tmux).await;
    eventually("the session has a reader", Duration::from_secs(3), || control_clients(&tmux) == 1).await;
    let mut ws = open(&app, &pane, "native").await;
    next_text(&mut ws, "reset", Duration::from_secs(2)).await;
    eventually("initial ask happened", Duration::from_secs(3), || fake.received().0.len() == 1).await;
    // Clicking the missing frame asks right away without waiting for RETRY_PAUSE or ASK_AGAIN.
    let started = Instant::now();
    ws.send(Message::Text(json!({"type": "redraw"}).to_string().into())).await.unwrap();
    let image = next_text(&mut ws, "image", Duration::from_secs(2)).await;
    assert_eq!(image["id"], 77);
    assert!(started.elapsed() < Duration::from_secs(2), "user click asked at once, took {:?}", started.elapsed());

    // On plain bash, a user redraw request still never sends Ctrl-L.
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("bash-redraw.log");
    tmux.run(&["new-window", "-d", "-t", "base:", "-n", "plain", "bash --norc --noprofile -i"]);
    let bash_pane = pane_of(&tmux, "base:plain");
    let setup = format!("bind -x '\"\\C-l\": echo GOT >> {}'; echo READY-BASH", log.display());
    tmux.run(&["send-keys", "-t", &bash_pane, &setup, "Enter"]);
    tmux.wait_for(&bash_pane, "READY-BASH");
    let mut bws = open(&app, &bash_pane, "native").await;
    next_text(&mut bws, "reset", Duration::from_secs(2)).await;
    bws.send(Message::Text(json!({"type": "redraw"}).to_string().into())).await.unwrap();
    tokio::time::sleep(Duration::from_millis(800)).await;
    assert!(std::fs::read_to_string(&log).unwrap_or_default().is_empty(), "plain bash must not get Ctrl-L on click");
}

#[tokio::test]
async fn a_tmux_server_that_goes_on_without_sessions_has_its_next_one_read() {
    let tmux = TestTmux::start();
    tmux.run(&["set-option", "-s", "exit-empty", "off"]);
    let app = app_on(&tmux).await;
    eventually("the session has a reader", Duration::from_secs(3), || control_clients(&tmux) == 1).await;
    tmux.run(&["kill-session", "-t", "base"]);
    eventually("its reader is gone", Duration::from_secs(3), || app.state.terminals.readers() == 0).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    tmux.run(&["new-session", "-d", "-s", "next", "-n", "main", "/bin/sh"]);
    eventually("the new session has a reader", Duration::from_secs(7), || control_clients(&tmux) == 1).await;
}
