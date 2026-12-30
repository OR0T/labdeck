//! One `tmux -C` client per tmux session.
//!
//! tmux control mode sends everything a session's panes print as text lines
//! (`%output %<pane> <data>`), and takes ordinary tmux commands on stdin.
//! Replies come back in the order the commands were sent, each wrapped in
//! `%begin` … `%end`, which is what keeps a screen capture exactly in step
//! with the output that follows it.

use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
#[cfg(target_os = "linux")]
use std::path::Path;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};

use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::Child;
use tokio::sync::{mpsc, oneshot, Notify};

use super::graphics::{placeholder_ids, Found, Graphics, Image, Kept};
use super::ids::{PaneId, SessionId, WindowId};
use super::Tmux;

/// How many output chunks may wait for one viewer before it is cut off and redrawn.
const QUEUE: usize = 256;
/// Lines of scrollback sent when a pane is opened.
const HISTORY: u32 = 2000;
/// The program that is asked to draw its pictures again when a page opens a pane that shows
/// pictures labdeck never read: Claude Code sends them all again on Ctrl-L, and keeps what is typed.
const REDRAWS: &str = "claude";
/// How long nothing may have been typed into the pane, here or in a terminal, before Ctrl-L goes.
pub const QUIET: Duration = Duration::from_millis(1500);
/// How long a pane is not asked again for the same pictures, and at all.
pub const ASK_AGAIN: Duration = Duration::from_secs(30);
pub const ASK_GAP: Duration = Duration::from_secs(5);
/// Pause before retrying a pane that still has missing pictures while a page is open.
pub const RETRY_PAUSE: Duration = Duration::from_secs(3);
/// Maximum automatic redraw asks per page opening.
pub const MAX_REDRAW_ATTEMPTS: u32 = 3;

static CLIENTS: AtomicU64 = AtomicU64::new(0);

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
    /// The pane's current contents; the viewer clears its screen and draws this, and then
    /// has the pictures that the screen's placeholders show.
    Screen { cols: u32, rows: u32, data: Vec<u8>, images: Vec<Arc<Image>> },
    Output(Vec<u8>),
    /// A picture the program sent; placeholders in the output show where it goes.
    Image(Arc<Image>),
    /// The picture with this id covers so many cells now.
    ImagePlace { id: u32, cols: u32, rows: u32 },
    /// The program deleted the picture with this id.
    ImageGone(u32),
}

#[derive(Default)]
pub struct Flags {
    /// The viewer was too slow and has been cut off; it should subscribe again.
    pub lagged: AtomicBool,
    /// The pane or the whole session is gone.
    pub closed: AtomicBool,
    /// The tmux client stopped, or the pane left its session, but it may still be there: the viewer
    /// finds the next one.
    pub ended: AtomicBool,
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
    /// Every pane of the tmux server, asked for when the client starts; only panes already
    /// tracked before the command went out are candidates to forget.
    Alive(HashSet<PaneId>),
}

#[derive(Default)]
struct Shared {
    pending: VecDeque<Pending>,
    viewers: HashMap<PaneId, Vec<Viewer>>,
    /// Windows whose size this client has set.
    sized: HashSet<WindowId>,
    next_viewer: u64,
    /// The panes whose output this client has read, whose pictures go when they do.
    read: HashSet<PaneId>,
    /// When something was last typed into each pane through this client.
    typed: HashMap<PaneId, Instant>,
    /// When each pane was last asked to draw its pictures again, and for which.
    asked: HashMap<PaneId, (Instant, BTreeSet<u32>)>,
    /// Panes with an automatic redraw loop currently running.
    redrawing: HashSet<PaneId>,
    /// Watched panes that another session's client reads as well, and keeps the pictures of.
    beside: HashMap<PaneId, Graphics>,
}

pub struct Session {
    pub id: SessionId,
    me: Weak<Session>,
    /// Told when tmux's sessions change and when this client ends.
    changed: Arc<Notify>,
    started: Instant,
    commands: mpsc::UnboundedSender<(String, Vec<Pending>)>,
    shared: Mutex<Shared>,
    alive: AtomicBool,
    child: Mutex<Option<Child>>,
    /// The pictures panes have sent, which tmux does not keep.
    pictures: Arc<Kept>,
    /// Tells this client's output from that of the clients before it.
    client: u64,
    /// True for a session's reader; false for a client that only sizes windows.
    reads: bool,
}

impl Session {
    /// Attaches a client that reads everything the session's panes print, for as long as the
    /// session lasts. It never sizes a window: tmux leaves out a control client that has not
    /// (and, with `ignore-size`, one beside a terminal), so windows keep the size their terminals give.
    pub fn start(tmux: &Tmux, id: SessionId, pictures: Arc<Kept>, changed: Arc<Notify>) -> std::io::Result<Arc<Session>> {
        Self::attach(tmux, id, pictures, changed, "ignore-size", true)
    }

    /// Attaches a client that sizes the session's windows for the pages that look at them, and
    /// reads nothing: tmux sizes the windows as before once it goes.
    pub fn start_sizer(tmux: &Tmux, id: SessionId, pictures: Arc<Kept>) -> std::io::Result<Arc<Session>> {
        Self::attach(tmux, id, pictures, Arc::new(Notify::new()), "no-output", false)
    }

    fn attach(tmux: &Tmux, id: SessionId, pictures: Arc<Kept>, changed: Arc<Notify>, flags: &str, reads: bool) -> std::io::Result<Arc<Session>> {
        let mut command = tmux.command();
        command
            .args(["-C", "attach-session", "-f", flags, "-t", id.as_str()])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        // When labdeck is killed with output on its way, tmux waits for ever for somebody to take
        // it, and the client stays. The signal comes when the thread that started it ends: here a
        // worker of the runtime, which lasts as long as labdeck.
        #[cfg(target_os = "linux")]
        unsafe {
            command.pre_exec(|| {
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
                Ok(())
            });
        }
        let mut child = command.spawn()?;
        let mut stdin = child.stdin.take().expect("piped stdin");
        let stdout = child.stdout.take().expect("piped stdout");
        let (commands, mut queue) = mpsc::unbounded_channel::<(String, Vec<Pending>)>();
        let session = Arc::new_cyclic(|me| Session {
            id,
            me: me.clone(),
            changed,
            started: Instant::now(),
            commands,
            shared: Mutex::new(Shared::default()),
            alive: AtomicBool::new(true),
            child: Mutex::new(Some(child)),
            pictures,
            client: CLIENTS.fetch_add(1, Ordering::SeqCst) + 1,
            reads,
        });
        // The pictures of panes that ended while no client was reading are forgotten.
        if reads {
            let candidates = session.pictures.panes();
            if !candidates.is_empty() {
                session.send("list-panes -a -F '#{pane_id}'".into(), Pending::Alive(candidates));
            }
        }

        // One writer, so the order of `pending` always matches the order tmux reads commands in.
        let writer = Arc::downgrade(&session);
        tokio::spawn(async move {
            while let Some((mut line, pending)) = queue.recv().await {
                let Some(session) = writer.upgrade() else { break };
                session.shared().pending.extend(pending);
                drop(session);
                line.push('\n');
                if stdin.write_all(line.as_bytes()).await.is_err() {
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

    /// How long this client has been reading.
    pub fn age(&self) -> Duration {
        self.started.elapsed()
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
        let _ = self.commands.send((line, vec![pending]));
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
            flags.ended.store(true, Ordering::SeqCst);
            self.remove_viewer(pane, id);
        }
        Subscription { id, events, flags }
    }

    /// Asks for the pane's screen. The viewer gets it as its next `Event::Screen`.
    fn snapshot(&self, pane: &PaneId, viewer: u64) {
        let info = format!("display-message -p -t {pane} '#{{cursor_x}} #{{cursor_y}} #{{pane_width}} #{{pane_height}} {MODES}'");
        let capture = format!("capture-pane -p -e -J -S -{HISTORY} -t {pane}");
        // In one write: tmux reads no output between two commands that come together, so the
        // cursor is the captured screen's.
        let pending = vec![Pending::Info { pane: pane.clone(), viewer }, Pending::Capture { pane: pane.clone(), viewer }];
        let _ = self.commands.send((format!("{info}\n{capture}"), pending));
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

    /// Types bytes into a pane. In one that a terminal left scrolled back tmux would take them for
    /// its copy mode, so that ends first; in any other the command is refused, which does nothing.
    pub fn input(&self, pane: &PaneId, bytes: &[u8]) {
        self.shared().typed.insert(pane.clone(), Instant::now());
        self.send(format!("send-keys -t {pane} -X cancel"), Pending::Ignore);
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
            } else if let Some(rest) = line.strip_prefix(b"%session-changed ") {
                // With `detach-on-destroy off` tmux moves the client to another session when its
                // own ends; that one has a client of its own.
                let now = rest.split(|b| *b == b' ').next().unwrap_or_default();
                if now != self.id.as_str().as_bytes() {
                    return;
                }
            } else if line.starts_with(b"%sessions-changed") {
                if self.reads {
                    self.changed.notify_one();
                }
            } else if self.reads
                && (line.starts_with(b"%layout-change")
                    || line.starts_with(b"%window-close")
                    || line.starts_with(b"%unlinked-window-close"))
            {
                // A pane may have gone or changed size: its pictures go with it, and a viewer draws again.
                let format = "#{pane_id} #{pane_width} #{pane_height}";
                self.send(format!("list-panes -s -t {} -F '{format}'", self.id), Pending::Panes);
            }
        }
    }

    fn deliver(&self, pane: &PaneId, data: Vec<u8>) {
        if !self.alive() {
            return;
        }
        let mut shared = self.shared();
        if !shared.read.contains(pane) {
            shared.read.insert(pane.clone());
        }
        // Pictures are taken out even where nobody watches, so a viewer who comes later has them.
        let (data, mut found) = match self.pictures.feed_unless_newer(pane, self.client, data) {
            Ok(fed) => {
                shared.beside.remove(pane);
                fed
            }
            // The window is in two sessions, and tmux gives its output to the clients of both.
            Err(data) if shared.viewers.contains_key(pane) => shared.beside.entry(pane.clone()).or_default().feed(&data),
            Err(_) => {
                shared.beside.remove(pane);
                return;
            }
        };
        if found.len() > 1 {
            // Of several placements of one picture in a row of output, the last is what counts.
            let mut later = HashSet::new();
            found.reverse();
            found.retain(|one| {
                let (id, place) = match one {
                    Found::Place { id, .. } => (*id, true),
                    Found::Image(image) => (image.id, false),
                    Found::Gone(id) => (*id, false),
                };
                let last = later.insert(id);
                !place || last
            });
            found.reverse();
        }
        // Output of panes nobody watches is dropped here. Asking tmux not to send it
        // (`refresh-client -A pane:off`) would make tmux stop reading the pane, which
        // freezes whatever program is printing in it.
        let Some(list) = shared.viewers.get_mut(pane) else { return };
        let last = list.len().saturating_sub(1);
        let mut data = (!data.is_empty()).then_some(data);
        let mut lagging = false;
        for (index, viewer) in list.iter().enumerate() {
            if !viewer.live {
                continue; // its screen capture, still on the way, already contains this output
            }
            let mut events: Vec<Event> = found
                .iter()
                .map(|found| match found {
                    Found::Image(image) => Event::Image(image.clone()),
                    Found::Place { id, cols, rows } => Event::ImagePlace { id: *id, cols: *cols, rows: *rows },
                    Found::Gone(id) => Event::ImageGone(*id),
                })
                .collect();
            let chunk = if index == last { data.take() } else { data.clone() };
            events.extend(chunk.map(Event::Output));
            if events.into_iter().any(|event| viewer.sender.try_send(event).is_err()) {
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
                let images = self.pictures.images(&pane);
                let found = shared.viewers.get_mut(&pane).and_then(|l| l.iter_mut().find(|v| v.id == viewer));
                let Some(v) = found else { return };
                let (true, Some(info)) = (ok, v.info) else {
                    Self::close_viewer(&mut shared, &pane, viewer);
                    return;
                };
                v.live = true;
                // Pictures on the screen that labdeck never read: drawn while it was not reading.
                let known: HashSet<u32> = images.iter().map(|image| image.id).collect();
                let missing: BTreeSet<u32> =
                    placeholder_ids(&data, info.rows as usize).into_iter().filter(|id| !known.contains(id)).collect();
                if v.sender.try_send(Event::Screen { cols: info.cols, rows: info.rows, data: screen(&data, info), images }).is_err() {
                    // No room left: what follows belongs to a screen the viewer never got.
                    v.flags.lagged.store(true, Ordering::SeqCst);
                    if let Some(list) = shared.viewers.get_mut(&pane) {
                        list.retain(|v| v.id != viewer);
                    }
                    return;
                }
                if !missing.is_empty() {
                    match Self::ask(&mut shared, &pane, missing.clone()) {
                        Ok(asked_at) => {
                            if let Some(me) = self.me.upgrade() {
                                tokio::spawn(me.redraw(pane, missing, asked_at));
                            }
                        }
                        Err(reason) => {
                            tracing::info!(pane = %pane, missing_count = missing.len(), reason, "picture redraw skipped");
                        }
                    }
                }
            }
            Pending::Alive(candidates) => {
                if ok {
                    let text = String::from_utf8_lossy(&data);
                    let alive: HashSet<&str> = text.lines().map(str::trim).collect();
                    self.pictures.retain(|pane| !candidates.contains(pane) || alive.contains(pane.as_str()));
                }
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
                let ended: Vec<PaneId> = shared.read.iter().filter(|p| !present.contains_key(p.as_str())).cloned().collect();
                for pane in ended {
                    self.pictures.forget(&pane);
                    shared.read.remove(&pane);
                    shared.typed.remove(&pane);
                    shared.asked.remove(&pane);
                    shared.redrawing.remove(&pane);
                    shared.beside.remove(&pane);
                }
                let gone: Vec<PaneId> =
                    shared.viewers.keys().filter(|p| !present.contains_key(p.as_str())).cloned().collect();
                for pane in gone {
                    if let Some(list) = shared.viewers.remove(&pane) {
                        for v in list {
                            // Closed, or moved to another session, whose reader the viewer finds.
                            v.flags.ended.store(true, Ordering::SeqCst);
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

    /// Whether to ask the pane for these pictures now: not twice for the same ones within
    /// `ASK_AGAIN`, not more often than `ASK_GAP`, and not while a redraw loop is already running.
    fn ask(shared: &mut Shared, pane: &PaneId, missing: BTreeSet<u32>) -> Result<Instant, &'static str> {
        if shared.redrawing.contains(pane) {
            return Err("in_progress");
        }
        let now = Instant::now();
        if let Some((when, ids)) = shared.asked.get(pane) {
            let since = now.saturating_duration_since(*when);
            if since < ASK_GAP || (since < ASK_AGAIN && missing.is_subset(ids)) {
                return Err("rate_limited");
            }
        }
        shared.asked.insert(pane.clone(), (now, missing));
        shared.redrawing.insert(pane.clone());
        Ok(now)
    }

    fn clear_asked_if(&self, pane: &PaneId, asked_at: Instant) {
        let mut shared = self.shared();
        if shared.asked.get(pane).is_some_and(|(when, _)| *when == asked_at) {
            shared.asked.remove(pane);
        }
    }

    fn has_viewers(&self, pane: &PaneId) -> bool {
        self.shared().viewers.get(pane).is_some_and(|list| !list.is_empty())
    }

    /// True when the pane is running Claude Code directly (`pane_current_command == "claude"`) or
    /// behind a shell wrapper (a live `claude` process in the tty's foreground process group).
    async fn is_claude_pane(&self, pane: &PaneId) -> bool {
        let Ok(reply) = self
            .request(format!("display-message -p -t {pane} '#{{pane_tty}} #{{pane_current_command}}'"))
            .await
        else {
            return false;
        };
        let line = reply.trim_end_matches(['\r', '\n']);
        let (tty, command) = line.split_once(' ').unwrap_or(("", line));
        pane_is_claude(command.trim(), tty.trim()).await
    }

    /// True while someone is typing into `pane` through labdeck or in a non-control terminal on the session.
    async fn is_typing(&self, pane: &PaneId) -> bool {
        if self.shared().typed.get(pane).is_some_and(|when| when.elapsed() < QUIET) {
            return true;
        }
        let format = "#{client_control_mode} #{client_activity}";
        let clients = self.request(format!("list-clients -t {} -F '{format}'", self.id)).await.unwrap_or_default();
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        // tmux keeps a client's last key in whole seconds.
        let quiet_for = QUIET.as_secs() + 1;
        clients.lines().any(|line| {
            let mut parts = line.split_whitespace();
            parts.next() == Some("0") && parts.next().and_then(|t| t.parse::<u64>().ok()).is_some_and(|t| t + quiet_for > now)
        })
    }

    fn missing_count(&self, pane: &PaneId, missing: &BTreeSet<u32>) -> usize {
        let known: HashSet<u32> = self.pictures.images(pane).into_iter().map(|i| i.id).collect();
        missing.iter().filter(|id| !known.contains(id)).count()
    }

    /// Asks the program in the pane to draw again (Ctrl-L), once nothing has been typed into the
    /// pane for `QUIET`, through labdeck or in a terminal attached to the session. Retries after a
    /// pause while pictures remain missing and a page is watching, up to `MAX_REDRAW_ATTEMPTS`.
    async fn redraw(self: Arc<Self>, pane: PaneId, missing: BTreeSet<u32>, asked_at: Instant) {
        struct Guard<'a> {
            session: &'a Session,
            pane: &'a PaneId,
        }
        impl Drop for Guard<'_> {
            fn drop(&mut self) {
                self.session.shared().redrawing.remove(self.pane);
            }
        }
        let _guard = Guard { session: &self, pane: &pane };

        if !self.is_claude_pane(&pane).await {
            self.clear_asked_if(&pane, asked_at);
            tracing::info!(pane = %pane, reason = "not_claude", "picture redraw skipped");
            return;
        }

        let mut sent_any = false;
        for attempt in 1..=MAX_REDRAW_ATTEMPTS {
            if attempt > 1 {
                tokio::time::sleep(RETRY_PAUSE).await;
                if !self.alive() {
                    tracing::info!(pane = %pane, attempt, reason = "reader_stopped", "picture redraw skipped");
                    return;
                }
                if !self.has_viewers(&pane) {
                    tracing::info!(pane = %pane, attempt, reason = "no_viewers", "picture redraw skipped");
                    return;
                }
                if self.missing_count(&pane, &missing) == 0 {
                    tracing::info!(pane = %pane, attempt, reason = "already_arrived", "picture redraw skipped");
                    return;
                }
            }

            let mut waited = false;
            let mut quiet = false;
            for _ in 0..60 {
                if !self.alive() {
                    tracing::info!(pane = %pane, attempt, reason = "reader_stopped", "picture redraw skipped");
                    return;
                }
                if self.missing_count(&pane, &missing) == 0 {
                    tracing::info!(pane = %pane, attempt, reason = "already_arrived", "picture redraw skipped");
                    return;
                }
                if !self.is_typing(&pane).await {
                    quiet = true;
                    break;
                }
                waited = true;
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
            if !quiet {
                if !sent_any {
                    self.clear_asked_if(&pane, asked_at);
                }
                tracing::info!(pane = %pane, attempt, reason = "busy_typing", "picture redraw skipped");
                return;
            }
            let still_missing = self.missing_count(&pane, &missing);
            if still_missing == 0 {
                tracing::info!(pane = %pane, attempt, reason = "already_arrived", "picture redraw skipped");
                return;
            }
            if attempt > 1 && !self.has_viewers(&pane) {
                tracing::info!(pane = %pane, attempt, reason = "no_viewers", "picture redraw skipped");
                return;
            }
            // Still the same program: Ctrl-L means something else to most others.
            if (waited || attempt > 1) && !self.is_claude_pane(&pane).await {
                if !sent_any {
                    self.clear_asked_if(&pane, asked_at);
                }
                tracing::info!(pane = %pane, attempt, reason = "pane_changed", "picture redraw skipped");
                return;
            }
            let trigger = if attempt == 1 { "open" } else { "retry" };
            tracing::info!(pane = %pane, missing_count = still_missing, attempt, trigger, "picture redraw asked");
            self.send(format!("send-keys -t {pane} -H 0c"), Pending::Ignore);
            sent_any = true;
        }
    }

    /// Asks Claude Code in `pane` to redraw right away (triggered by clicking or tapping a missing
    /// picture frame). Still refuses non-Claude panes and skips while the owner is actively typing.
    pub fn request_redraw(self: &Arc<Self>, pane: &PaneId) {
        let session = self.clone();
        let pane = pane.clone();
        tokio::spawn(async move {
            if !session.alive() {
                tracing::info!(pane = %pane, trigger = "user", reason = "reader_stopped", "picture redraw skipped");
                return;
            }
            if !session.is_claude_pane(&pane).await {
                tracing::info!(pane = %pane, trigger = "user", reason = "not_claude", "picture redraw skipped");
                return;
            }
            if session.is_typing(&pane).await {
                tracing::info!(pane = %pane, trigger = "user", reason = "busy_typing", "picture redraw skipped");
                return;
            }
            tracing::info!(pane = %pane, trigger = "user", "picture redraw asked");
            session.send(format!("send-keys -t {pane} -H 0c"), Pending::Ignore);
        });
    }

    /// The tmux client is gone: the session ended, tmux itself did, or the client was stopped.
    /// Its viewers find the next client, or that the pane is gone.
    fn ended(&self) {
        self.alive.store(false, Ordering::SeqCst);
        self.pictures.left(self.client);
        let mut shared = self.shared();
        for (_, list) in shared.viewers.drain() {
            for v in list {
                v.flags.ended.store(true, Ordering::SeqCst);
            }
        }
        shared.pending.clear();
        drop(shared);
        self.changed.notify_one();
        if let Some(mut child) = self.child.lock().unwrap_or_else(|p| p.into_inner()).take() {
            // Still attached elsewhere when tmux moved it to another session.
            let _ = child.start_kill();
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

async fn pane_is_claude(command: &str, tty: &str) -> bool {
    if command == REDRAWS {
        return true;
    }
    #[cfg(target_os = "linux")]
    {
        if tty.is_empty() {
            return false;
        }
        let tty = tty.to_string();
        tokio::task::spawn_blocking(move || foreground_has_command(Path::new("/proc"), Path::new(&tty), REDRAWS))
            .await
            .unwrap_or(false)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = tty;
        false
    }
}

#[cfg(target_os = "linux")]
fn foreground_has_command(proc_dir: &Path, tty: &Path, command: &str) -> bool {
    let Some(tty_nr) = tty_device(tty) else { return false };
    tty_foreground_has(proc_dir, tty_nr, command)
}

/// Encodes a tty character device's `(major, minor)` the way Linux writes `tty_nr` in `/proc/<pid>/stat`.
#[cfg(target_os = "linux")]
fn tty_device(tty: &Path) -> Option<i32> {
    use std::os::unix::fs::{FileTypeExt, MetadataExt};
    let meta = std::fs::metadata(tty).ok()?;
    if !meta.file_type().is_char_device() {
        return None;
    }
    let rdev = meta.rdev();
    let major = libc::major(rdev);
    let minor = libc::minor(rdev);
    let encoded = ((minor & 0xff) | (major << 8) | ((minor & !0xff) << 12)) as i32;
    (encoded != 0).then_some(encoded)
}

#[cfg(target_os = "linux")]
fn tty_foreground_has(proc_dir: &Path, tty_nr: i32, command: &str) -> bool {
    if tty_nr == 0 {
        return false;
    }
    let Ok(entries) = std::fs::read_dir(proc_dir) else { return false };
    for entry in entries.flatten() {
        let name = entry.file_name();
        if !name.as_encoded_bytes().iter().all(u8::is_ascii_digit) || name.is_empty() {
            continue;
        }
        let Ok(stat) = std::fs::read(entry.path().join("stat")) else { continue };
        if stat_matches_foreground(&stat, tty_nr, command) {
            return true;
        }
    }
    false
}

/// True when a `/proc/<pid>/stat` line is a live process named `command` in the foreground
/// process group of `tty_nr` (`pgrp == tpgid`, matching `ps` stat flag `+`).
#[cfg(target_os = "linux")]
fn stat_matches_foreground(stat: &[u8], tty_nr: i32, command: &str) -> bool {
    let Some(open) = stat.iter().position(|&b| b == b'(') else { return false };
    let Some(close) = stat.iter().rposition(|&b| b == b')') else { return false };
    if open >= close || &stat[open + 1..close] != command.as_bytes() {
        return false;
    }
    let Ok(rest) = std::str::from_utf8(&stat[close + 1..]) else { return false };
    in_foreground(rest, tty_nr)
}

/// The CLI can be a child of a wrapper in the same job. Verify the foreground
/// group and terminal, without assuming the group leader is the CLI itself.
#[cfg(target_os = "linux")]
pub(crate) fn foreground_start(proc_dir: &Path, pid: u32, tty: &Path) -> Option<u64> {
    let tty_nr = tty_device(tty)?;
    let stat = std::fs::read_to_string(proc_dir.join(pid.to_string()).join("stat")).ok()?;
    let rest = stat.rsplit_once(')')?.1;
    if !in_foreground(rest, tty_nr) { return None; }
    rest.split_ascii_whitespace().nth(19)?.parse().ok()
}

#[cfg(target_os = "linux")]
fn in_foreground(rest: &str, tty_nr: i32) -> bool {
    let mut fields = rest.split_ascii_whitespace();
    let Some(state) = fields.next() else { return false };
    if matches!(state, "Z" | "X" | "T" | "t") {
        return false;
    }
    let _ppid = fields.next();
    let Some(Ok(pgrp)) = fields.next().map(str::parse::<i32>) else { return false };
    let _session = fields.next();
    let Some(Ok(proc_tty)) = fields.next().map(str::parse::<i32>) else { return false };
    let Some(Ok(tpgid)) = fields.next().map(str::parse::<i32>) else { return false };
    pgrp > 0 && proc_tty == tty_nr && tpgid == pgrp
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    fn write_proc(dir: &Path, pid: u32, line: &str) {
        let p = dir.join(pid.to_string());
        std::fs::create_dir_all(&p).unwrap();
        std::fs::write(p.join("stat"), line).unwrap();
    }

    #[test]
    fn foreground_claude_behind_bash_wrapper_matches() {
        let dir = tempfile::tempdir().unwrap();
        // Wrapper bash (pid 100, pgrp 100) and child claude (pid 101, pgrp 100) in foreground (tpgid 100) on tty 34820.
        write_proc(dir.path(), 100, "100 (bash) S 1 100 100 34820 100 0\n");
        write_proc(dir.path(), 101, "101 (claude) S 100 100 100 34820 100 0\n");
        assert!(tty_foreground_has(dir.path(), 34820, REDRAWS));
        assert!(!tty_foreground_has(dir.path(), 34821, REDRAWS));
    }

    #[test]
    fn background_zombie_stopped_and_other_programs_do_not_match() {
        let dir = tempfile::tempdir().unwrap();
        // Plain bash in foreground (tpgid 200).
        write_proc(dir.path(), 200, "200 (bash) S 1 200 200 34820 200 0\n");
        // Background claude on the same tty (pgrp 201 != tpgid 200).
        write_proc(dir.path(), 201, "201 (claude) S 200 201 200 34820 200 0\n");
        // Stopped and zombie claude entries in foreground pgrp must not match.
        write_proc(dir.path(), 202, "202 (claude) T 200 200 200 34820 200 0\n");
        write_proc(dir.path(), 203, "203 (claude) Z 200 200 200 34820 200 0\n");
        // Another program with spaces and parens in comm.
        write_proc(dir.path(), 204, "204 (vim (edit)) S 200 200 200 34820 200 0\n");
        write_proc(dir.path(), 205, "205 (agy) S 200 200 200 34820 200 0\n");
        assert!(!tty_foreground_has(dir.path(), 34820, REDRAWS));
    }
}
