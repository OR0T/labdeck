//! One `tmux -C` client per tmux session.
//!
//! tmux control mode sends everything a session's panes print as text lines
//! (`%output %<pane> <data>`), and takes ordinary tmux commands on stdin.
//! Replies come back in the order the commands were sent, each wrapped in
//! `%begin` … `%end`, which is what keeps a screen capture exactly in step
//! with the output that follows it.

use std::collections::{HashMap, HashSet, VecDeque};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::Child;
use tokio::sync::{mpsc, oneshot};

use super::ids::{PaneId, SessionId, WindowId};
use super::Tmux;

/// How many output chunks may wait for one viewer before it is cut off and redrawn.
const QUEUE: usize = 256;
/// Lines of scrollback sent when a pane is opened.
const HISTORY: u32 = 2000;

pub fn decode_output(line: &[u8]) -> Option<(PaneId, Vec<u8>)> {
    let (rest, extended) = match line.strip_prefix(b"%output ") {
        Some(rest) => (rest, false),
        None => (line.strip_prefix(b"%extended-output ")?, true),
    };
    let space = rest.iter().position(|b| *b == b' ')?;
    let pane: PaneId = std::str::from_utf8(&rest[..space]).ok()?.parse().ok()?;
    let mut data = &rest[space + 1..];
    if extended {
        // "<age> ... : <data>"
        let colon = data.windows(3).position(|w| w == b" : ")?;
        data = &data[colon + 3..];
    }
    Some((pane, unescape(data)))
}

/// tmux writes bytes below space and the backslash as `\ooo`.
fn unescape(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    let mut i = 0;
    while i < data.len() {
        let octal = |b: u8| (b'0'..=b'7').contains(&b);
        if data[i] == b'\\' && i + 3 < data.len() && octal(data[i + 1]) && octal(data[i + 2]) && octal(data[i + 3]) {
            let value = (data[i + 1] - b'0') as u32 * 64 + (data[i + 2] - b'0') as u32 * 8 + (data[i + 3] - b'0') as u32;
            if value < 256 {
                out.push(value as u8);
                i += 4;
                continue;
            }
        }
        out.push(data[i]);
        i += 1;
    }
    out
}

pub enum Event {
    /// The pane's current contents; the viewer clears its screen and draws this.
    Screen { cols: u32, rows: u32, data: Vec<u8> },
    Output(Vec<u8>),
}

#[derive(Default)]
pub struct Flags {
    /// The viewer was too slow and has been cut off; it should subscribe again.
    pub lagged: AtomicBool,
    /// The pane or the whole session is gone.
    pub closed: AtomicBool,
}

pub struct Subscription {
    pub id: u64,
    pub events: mpsc::Receiver<Event>,
    pub flags: Arc<Flags>,
}

struct Viewer {
    id: u64,
    sender: mpsc::Sender<Event>,
    flags: Arc<Flags>,
    /// False until the screen capture has been delivered.
    live: bool,
    info: Option<Info>,
}

#[derive(Clone, Copy)]
struct Info {
    cursor_x: u32,
    cursor_y: u32,
    cols: u32,
    rows: u32,
    /// What the program in the pane has asked of the terminal so far.
    modes: Modes,
}

/// The terminal modes a program set before anyone looked: they are not in what tmux shows
/// of the screen, and a terminal that does not know them scrolls its own empty history
/// where the program expects the wheel, and sends the wrong arrow keys.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
struct Modes {
    alternate: bool,
    mouse: bool,
    mouse_button: bool,
    mouse_all: bool,
    mouse_sgr: bool,
    cursor_keys: bool,
}

/// The format `Modes::read` understands. A flag an older tmux does not know is empty.
const MODES: &str = "m#{alternate_on},#{mouse_any_flag},#{mouse_button_flag},#{mouse_all_flag},#{mouse_sgr_flag},#{keypad_cursor_flag}";

impl Modes {
    fn read(word: &str) -> Modes {
        let mut flags = word.trim_start_matches('m').split(',').map(|flag| flag == "1");
        let mut next = || flags.next().unwrap_or(false);
        Modes { alternate: next(), mouse: next(), mouse_button: next(), mouse_all: next(), mouse_sgr: next(), cursor_keys: next() }
    }
}

type Reply = Result<Vec<u8>, String>;

enum Pending {
    Ignore,
    Reply(oneshot::Sender<Reply>),
    Info { pane: PaneId, viewer: u64 },
    Capture { pane: PaneId, viewer: u64 },
    /// The panes that still exist and their sizes, asked for after a layout change.
    Panes,
}

#[derive(Default)]
struct Shared {
    pending: VecDeque<Pending>,
    viewers: HashMap<PaneId, Vec<Viewer>>,
    /// Windows whose size this client has set.
    sized: HashSet<WindowId>,
    next_viewer: u64,
}

pub struct Session {
    pub id: SessionId,
    commands: mpsc::UnboundedSender<(String, Pending)>,
    shared: Mutex<Shared>,
    alive: AtomicBool,
    child: Mutex<Option<Child>>,
}

impl Session {
    pub fn start(tmux: &Tmux, id: SessionId) -> std::io::Result<Arc<Session>> {
        let mut child = tmux
            .command()
            .args(["-C", "attach-session", "-t", id.as_str()])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()?;
        let mut stdin = child.stdin.take().expect("piped stdin");
        let stdout = child.stdout.take().expect("piped stdout");
        let (commands, mut queue) = mpsc::unbounded_channel::<(String, Pending)>();
        let session = Arc::new(Session {
            id,
            commands,
            shared: Mutex::new(Shared::default()),
            alive: AtomicBool::new(true),
            child: Mutex::new(Some(child)),
        });

        // One writer, so the order of `pending` always matches the order tmux reads commands in.
        let writer = Arc::downgrade(&session);
        tokio::spawn(async move {
            while let Some((line, pending)) = queue.recv().await {
                let Some(session) = writer.upgrade() else { break };
                session.shared().pending.push_back(pending);
                drop(session);
                if stdin.write_all(line.as_bytes()).await.is_err() || stdin.write_all(b"\n").await.is_err() {
                    break;
                }
            }
        });

        let reader = session.clone();
        tokio::spawn(async move {
            reader.read(BufReader::with_capacity(64 * 1024, stdout)).await;
            reader.ended();
        });
        Ok(session)
    }

    fn shared(&self) -> MutexGuard<'_, Shared> {
        self.shared.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub fn alive(&self) -> bool {
        self.alive.load(Ordering::SeqCst)
    }

    pub fn viewers(&self) -> usize {
        self.shared().viewers.values().map(Vec::len).sum()
    }

    /// Ends the tmux client. The session itself and its panes are untouched.
    pub fn stop(&self) {
        self.alive.store(false, Ordering::SeqCst);
        if let Some(mut child) = self.child.lock().unwrap_or_else(|p| p.into_inner()).take() {
            let _ = child.start_kill();
            tokio::spawn(async move {
                let _ = child.wait().await;
            });
        }
    }

    fn send(&self, line: String, pending: Pending) {
        let _ = self.commands.send((line, pending));
    }

    /// Runs a tmux command and waits for what it printed.
    pub async fn request(&self, line: String) -> Result<String, String> {
        let (sender, receiver) = oneshot::channel();
        self.send(line, Pending::Reply(sender));
        match tokio::time::timeout(Duration::from_secs(5), receiver).await {
            Ok(Ok(reply)) => reply.map(|bytes| String::from_utf8_lossy(&bytes).into_owned()),
            Ok(Err(_)) => Err("the tmux client ended".into()),
            Err(_) => Err("tmux did not answer".into()),
        }
    }

    /// Starts watching a pane. The first event is its current screen.
    pub fn subscribe(&self, pane: &PaneId) -> Subscription {
        let (sender, events) = mpsc::channel(QUEUE);
        let flags = Arc::new(Flags::default());
        let id = {
            let mut shared = self.shared();
            shared.next_viewer += 1;
            let id = shared.next_viewer;
            shared.viewers.entry(pane.clone()).or_default().push(Viewer {
                id,
                sender,
                flags: flags.clone(),
                live: false,
                info: None,
            });
            id
        };
        self.snapshot(pane, id);
        if !self.alive() {
            flags.closed.store(true, Ordering::SeqCst);
            self.remove_viewer(pane, id);
        }
        Subscription { id, events, flags }
    }

    /// Asks for the pane's screen. The viewer gets it as its next `Event::Screen`.
    fn snapshot(&self, pane: &PaneId, viewer: u64) {
        self.send(
            format!("display-message -p -t {pane} '#{{cursor_x}} #{{cursor_y}} #{{pane_width}} #{{pane_height}} {MODES}'"),
            Pending::Info { pane: pane.clone(), viewer },
        );
        self.send(format!("capture-pane -p -e -J -S -{HISTORY} -t {pane}"), Pending::Capture { pane: pane.clone(), viewer });
    }

    pub fn unsubscribe(&self, pane: &PaneId, viewer: u64) {
        self.remove_viewer(pane, viewer);
    }

    fn remove_viewer(&self, pane: &PaneId, viewer: u64) {
        let mut shared = self.shared();
        if let Some(list) = shared.viewers.get_mut(pane) {
            list.retain(|v| v.id != viewer);
            if list.is_empty() {
                shared.viewers.remove(pane);
            }
        }
    }

    /// Types bytes into a pane.
    pub fn input(&self, pane: &PaneId, bytes: &[u8]) {
        for chunk in bytes.chunks(512) {
            let mut line = String::with_capacity(24 + chunk.len() * 3);
            line.push_str("send-keys -t ");
            line.push_str(pane.as_str());
            line.push_str(" -H");
            for byte in chunk {
                line.push_str(&format!(" {byte:02x}"));
            }
            self.send(line, Pending::Ignore);
        }
    }

    /// Makes one window `cols` × `rows` for as long as this client stays attached.
    pub async fn resize(&self, window: &WindowId, cols: u32, rows: u32) {
        // A client that has sized one window counts as 80×24 for the session's other
        // windows when it is the only client. Pin those to the size they already have.
        let clients = self.request(format!("list-clients -t {} -F '#{{client_control_mode}}'", self.id)).await;
        let alone = clients.is_ok_and(|text| text.lines().all(|l| l.trim() == "1"));
        if alone {
            let format = "#{window_id} #{window_width} #{window_height}";
            if let Ok(windows) = self.request(format!("list-windows -t {} -F '{format}'", self.id)).await {
                for line in windows.lines() {
                    let mut parts = line.split(' ');
                    let (Some(Ok(other)), Some(w), Some(h)) =
                        (parts.next().map(str::parse::<WindowId>), parts.next(), parts.next())
                    else {
                        continue;
                    };
                    if &other != window && self.shared().sized.insert(other.clone()) {
                        self.send(format!("refresh-client -C {other}:{w}x{h}"), Pending::Ignore);
                    }
                }
            }
        }
        self.shared().sized.insert(window.clone());
        if let Err(error) = self.request(format!("refresh-client -C {window}:{cols}x{rows}")).await {
            // tmux before 3.4 only knows one size for the whole client.
            tracing::warn!(%error, "per-window size was refused; sizing the whole client");
            let _ = self.request(format!("refresh-client -C {cols}x{rows}")).await;
        }
    }

    async fn read(&self, mut stdout: BufReader<tokio::process::ChildStdout>) {
        struct Block {
            tag: Vec<u8>,
            ours: bool,
            data: Vec<u8>,
        }
        let mut block: Option<Block> = None;
        let mut line = Vec::with_capacity(8 * 1024);
        loop {
            line.clear();
            if line.capacity() > 64 * 1024 {
                line.shrink_to(8 * 1024);
            }
            match stdout.read_until(b'\n', &mut line).await {
                Ok(0) | Err(_) => return,
                Ok(_) => {}
            }
            if line.last() == Some(&b'\n') {
                line.pop();
            }
            if let Some(current) = &mut block {
                let end = line.strip_prefix(b"%end ").map(|rest| (rest, true));
                let end = end.or_else(|| line.strip_prefix(b"%error ").map(|rest| (rest, false)));
                match end {
                    Some((rest, ok)) if rest == current.tag.as_slice() => {
                        let finished = block.take().expect("checked above");
                        if finished.ours {
                            self.finish(finished.data, ok);
                        }
                    }
                    _ => {
                        current.data.extend_from_slice(&line);
                        current.data.push(b'\n');
                    }
                }
                continue;
            }
            if let Some(tag) = line.strip_prefix(b"%begin ") {
                // The last field is 1 for commands this client sent on stdin.
                block = Some(Block { tag: tag.to_vec(), ours: tag.ends_with(b" 1"), data: Vec::new() });
            } else if line.starts_with(b"%output ") || line.starts_with(b"%extended-output ") {
                if let Some((pane, data)) = decode_output(&line) {
                    self.deliver(&pane, data);
                }
            } else if line.starts_with(b"%exit") {
                return;
            } else if line.starts_with(b"%layout-change")
                || line.starts_with(b"%window-close")
                || line.starts_with(b"%unlinked-window-close")
            {
                // A pane may have gone or changed size; find out about the watched ones.
                if !self.shared().viewers.is_empty() {
                    let format = "#{pane_id} #{pane_width} #{pane_height}";
                    self.send(format!("list-panes -s -t {} -F '{format}'", self.id), Pending::Panes);
                }
            }
        }
    }

    fn deliver(&self, pane: &PaneId, data: Vec<u8>) {
        let mut shared = self.shared();
        // Output of panes nobody watches is dropped here. Asking tmux not to send it
        // (`refresh-client -A pane:off`) would make tmux stop reading the pane, which
        // freezes whatever program is printing in it.
        let Some(list) = shared.viewers.get_mut(pane) else { return };
        let last = list.len().saturating_sub(1);
        let mut data = Some(data);
        let mut lagging = false;
        for (index, viewer) in list.iter().enumerate() {
            if !viewer.live {
                continue; // its screen capture, still on the way, already contains this output
            }
            let chunk = if index == last { data.take().unwrap_or_default() } else { data.clone().unwrap_or_default() };
            if viewer.sender.try_send(Event::Output(chunk)).is_err() {
                viewer.flags.lagged.store(true, Ordering::SeqCst);
                lagging = true;
            }
        }
        if lagging {
            list.retain(|v| !v.flags.lagged.load(Ordering::SeqCst));
            if list.is_empty() {
                shared.viewers.remove(pane);
            }
        }
    }

    fn close_viewer(shared: &mut Shared, pane: &PaneId, viewer: u64) {
        if let Some(list) = shared.viewers.get_mut(pane) {
            for v in list.iter().filter(|v| v.id == viewer) {
                v.flags.closed.store(true, Ordering::SeqCst);
            }
            list.retain(|v| v.id != viewer);
            if list.is_empty() {
                shared.viewers.remove(pane);
            }
        }
    }

    /// Handles the reply to the oldest command still waiting for one.
    fn finish(&self, data: Vec<u8>, ok: bool) {
        let mut shared = self.shared();
        let Some(pending) = shared.pending.pop_front() else { return };
        match pending {
            Pending::Ignore => {}
            Pending::Reply(sender) => {
                let reply = if ok { Ok(data) } else { Err(String::from_utf8_lossy(&data).trim().to_string()) };
                let _ = sender.send(reply);
            }
            Pending::Info { pane, viewer } => {
                let text = String::from_utf8_lossy(&data);
                let numbers: Vec<u32> = text.split_whitespace().take(4).filter_map(|n| n.parse().ok()).collect();
                let modes = text.split_whitespace().nth(4).map(Modes::read).unwrap_or_default();
                if !ok || numbers.len() != 4 {
                    Self::close_viewer(&mut shared, &pane, viewer);
                    return;
                }
                if let Some(v) = shared.viewers.get_mut(&pane).and_then(|l| l.iter_mut().find(|v| v.id == viewer)) {
                    v.info = Some(Info { cursor_x: numbers[0], cursor_y: numbers[1], cols: numbers[2], rows: numbers[3], modes });
                }
            }
            Pending::Capture { pane, viewer } => {
                let found = shared.viewers.get_mut(&pane).and_then(|l| l.iter_mut().find(|v| v.id == viewer));
                let Some(v) = found else { return };
                let (true, Some(info)) = (ok, v.info) else {
                    Self::close_viewer(&mut shared, &pane, viewer);
                    return;
                };
                v.live = true;
                let _ = v.sender.try_send(Event::Screen { cols: info.cols, rows: info.rows, data: screen(&data, info) });
            }
            Pending::Panes => {
                if !ok {
                    return;
                }
                let text = String::from_utf8_lossy(&data);
                let present: HashMap<&str, (u32, u32)> = text
                    .lines()
                    .filter_map(|line| {
                        let mut parts = line.split_whitespace();
                        Some((parts.next()?, (parts.next()?.parse().ok()?, parts.next()?.parse().ok()?)))
                    })
                    .collect();
                let gone: Vec<PaneId> =
                    shared.viewers.keys().filter(|p| !present.contains_key(p.as_str())).cloned().collect();
                for pane in gone {
                    if let Some(list) = shared.viewers.remove(&pane) {
                        for v in list {
                            v.flags.closed.store(true, Ordering::SeqCst);
                        }
                    }
                }
                // What a viewer has drawn was laid out for the old size, so it draws again.
                for (pane, list) in shared.viewers.iter_mut() {
                    let size = present[pane.as_str()];
                    for v in list.iter_mut().filter(|v| v.live) {
                        if v.info.is_some_and(|info| (info.cols, info.rows) != size) {
                            v.live = false;
                            v.info = None;
                            self.snapshot(pane, v.id);
                        }
                    }
                }
            }
        }
    }

    /// The tmux client is gone: the session ended, or tmux itself did.
    fn ended(&self) {
        self.alive.store(false, Ordering::SeqCst);
        let mut shared = self.shared();
        for (_, list) in shared.viewers.drain() {
            for v in list {
                v.flags.closed.store(true, Ordering::SeqCst);
            }
        }
        shared.pending.clear();
        drop(shared);
        if let Some(mut child) = self.child.lock().unwrap_or_else(|p| p.into_inner()).take() {
            tokio::spawn(async move {
                let _ = child.wait().await;
            });
        }
    }
}

/// Turns `capture-pane` text into bytes a terminal can draw from an empty screen.
fn screen(capture: &[u8], info: Info) -> Vec<u8> {
    let body = capture.strip_suffix(b"\n").unwrap_or(capture);
    let mut out = Vec::with_capacity(body.len() + body.len() / 40 + 64);
    // A program that has the whole screen is drawn on that screen, not into the history.
    if info.modes.alternate {
        out.extend_from_slice(b"\x1b[?1049h");
    }
    for byte in body {
        if *byte == b'\n' {
            out.push(b'\r');
        }
        out.push(*byte);
    }
    // The capture's last `rows` lines are what is on screen, so the cursor goes there.
    out.extend_from_slice(format!("\x1b[0m\x1b[{};{}H", info.cursor_y + 1, info.cursor_x + 1).as_bytes());
    let modes = info.modes;
    let asked = [
        (modes.mouse_all, "\x1b[?1003h"),
        (modes.mouse_button && !modes.mouse_all, "\x1b[?1002h"),
        (modes.mouse && !modes.mouse_button && !modes.mouse_all, "\x1b[?1000h"),
        (modes.mouse_sgr, "\x1b[?1006h"),
        (modes.cursor_keys, "\x1b[?1h"),
    ];
    for (_, sequence) in asked.iter().filter(|(set, _)| *set) {
        out.extend_from_slice(sequence.as_bytes());
    }
    out
}
