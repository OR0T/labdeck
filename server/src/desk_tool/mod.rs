//! `labdeck tool`: an agent sees and uses the windows of a workspace's programs and the prompt
//! in its terminal, beside the owner. This part knows the display, the terminal and a socket,
//! and nothing of the rest of labdeck.

mod act;
pub mod client;
mod clip;
mod effect;
pub mod hands;
mod picture;
mod prompt;
mod x;

use std::io::{BufRead, BufReader, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use act::{Act, Keys, Pointer, PATIENCE, QUIET};
use clip::Clip;
use effect::{Effect, Watch};
use hands::{Doing, Hands};
use picture::{Picture, Pictures};
use prompt::{End, Run, Terminal};
use x::{Kind, Win, Windows, X};

/// What an agent is told of the workspace when it starts. `{tool}` stands for the command.
pub const GUIDE: &str = include_str!("guide.md");

/// `run` and `answer` wait this long for the prompt.
const RUN: Duration = Duration::from_secs(100);
const LONGEST_WAIT: u64 = 120;
const BACKLOG: Duration = Duration::from_millis(300);
const LONGEST_REQUEST: u64 = 1 << 20;
/// So many of the terminal's lines come with a refusal.
const LINES: usize = 15;

#[derive(Clone)]
pub struct Workspace {
    /// The workspace's own folder: the socket, the pictures and the outputs go into it.
    pub folder: PathBuf,
    pub display: u32,
    pub xauthority: PathBuf,
    pub xpra: PathBuf,
    pub xpra_socket: PathBuf,
    pub tmux: PathBuf,
    pub tmux_socket: Option<String>,
    /// The terminal's pane, as `%3`. Empty while the terminal is closed.
    pub pane: String,
}

impl Workspace {
    pub fn socket(folder: &Path) -> PathBuf {
        folder.join("tool.sock")
    }
}

/// Why something was not done, or not to its end.
#[derive(Debug)]
pub struct Stop {
    why: String,
    then: Then,
    /// The program the action was for.
    program: Option<u32>,
    /// The place that had changed when it was to be clicked.
    moving: Option<(i32, i32)>,
}

/// What the agent is shown with a refusal.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Then {
    Nothing,
    /// How the program looks now.
    Picture,
    /// The terminal's last lines.
    Lines,
    /// Nothing, whatever was asked for: the agent is to stop.
    End,
}

impl Stop {
    fn new(why: impl Into<String>) -> Stop {
        Stop { why: why.into(), then: Then::Nothing, program: None, moving: None }
    }

    fn look(why: impl Into<String>) -> Stop {
        Stop { then: Then::Picture, ..Stop::new(why) }
    }

    fn or(mut self, then: Then) -> Stop {
        if self.then == Then::Nothing {
            self.then = then;
        }
        self
    }
}

impl<E: std::error::Error> From<E> for Stop {
    fn from(error: E) -> Stop {
        Stop::new(error.to_string())
    }
}

type R<T> = Result<T, Stop>;

/// Whether the agent may do something at all.
fn allowed(hands: &dyn Hands, gone: &dyn Fn() -> bool) -> R<()> {
    let end = |why: &str| Err(Stop { then: Then::End, ..Stop::new(why) });
    if hands.paused() {
        return end("멈춤 상태 (paused): the owner has stopped you. Nothing was sent. Do nothing more, tell the owner where you are, and wait for them");
    }
    if gone() {
        return end("stopped before anything was sent");
    }
    Ok(())
}

/// Milliseconds since 1970.
fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_millis() as u64)
}

/// A new, empty file that only the owner reads.
fn private_file(path: &Path) -> std::io::Result<std::fs::File> {
    std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(path)
}

/// A place in a picture.
#[derive(clap::Args, Serialize, Deserialize, Debug)]
#[serde(deny_unknown_fields)]
pub struct At {
    #[arg(allow_negative_numbers = true)]
    x: i32,
    #[arg(allow_negative_numbers = true)]
    y: i32,
    #[command(flatten)]
    #[serde(flatten)]
    with: With,
}

#[derive(clap::Args, Serialize, Deserialize, Debug, Default)]
pub struct With {
    /// Keys held meanwhile: ctrl,shift,alt
    #[arg(long, value_delimiter = ',')]
    #[serde(default)]
    mods: Vec<String>,
    /// The picture the coordinates are of; the last one you got unless given
    #[arg(long)]
    look: Option<u32>,
}

#[derive(clap::Subcommand, Serialize, Deserialize, Debug)]
#[serde(tag = "do", rename_all = "lowercase")]
pub enum Request {
    /// List the windows of the programs in this workspace
    Windows,
    /// Take a picture of a program's windows
    Look {
        /// A window's number from `windows`; the program of your last picture unless given
        window: Option<String>,
    },
    /// Click at a place of the picture
    Click(At),
    /// Double click
    Double(At),
    /// Click the right button
    Right(At),
    /// Move the pointer there
    Move(At),
    /// Drag from the first point over the others to the last
    Drag {
        /// x1 y1 x2 y2, and more points
        #[arg(required = true, num_args = 4.., allow_negative_numbers = true)]
        points: Vec<i32>,
        /// Spread it over time, for a program that ignores a quick one
        #[arg(long)]
        #[serde(default)]
        slow: bool,
        #[command(flatten)]
        #[serde(flatten)]
        with: With,
    },
    /// Turn the wheel at a place: steps to the right and down, negative for left and up
    #[command(allow_negative_numbers = true)]
    Scroll {
        x: i32,
        y: i32,
        dx: i32,
        dy: i32,
        #[command(flatten)]
        #[serde(flatten)]
        with: With,
    },
    /// Type text into the window clicked last, or into a named one of the last picture
    Type {
        #[arg(allow_hyphen_values = true)]
        text: String,
        #[arg(long)]
        window: Option<String>,
    },
    /// Press a key: enter, escape, f5, ctrl+s
    Key {
        #[arg(allow_hyphen_values = true)]
        key: String,
        #[arg(long)]
        window: Option<String>,
    },
    /// Show the last lines of the terminal and what it waits for
    Shell {
        #[arg(long)]
        lines: Option<usize>,
    },
    /// Give a line to the prompt in the terminal and wait for its output
    Run {
        #[arg(allow_hyphen_values = true)]
        line: String,
        /// Come back at once
        #[arg(long)]
        #[serde(default)]
        no_wait: bool,
    },
    /// Answer a program that asks something in the terminal
    Answer {
        #[arg(allow_hyphen_values = true)]
        text: String,
    },
    /// Wait for a window, for text in the terminal, or for what runs now to end
    Wait {
        /// Part of the window's title
        #[arg(long)]
        window: Option<String>,
        /// A regular expression, as of `grep -E`
        #[arg(long)]
        text: Option<String>,
        /// At most 120; 30 unless given
        #[arg(long)]
        seconds: Option<u64>,
    },
}

/// What an agent was shown last, and so what it decides the next thing on.
#[derive(Serialize, Deserialize, Debug, Default, Clone, Copy, PartialEq)]
#[serde(default)]
pub struct Shown {
    /// The number of a picture.
    pub picture: Option<u32>,
    /// When the terminal was read, in milliseconds since 1970.
    pub terminal: Option<u64>,
}

#[derive(Serialize, Deserialize, Debug)]
pub struct Asked {
    #[serde(default)]
    pub shown: Shown,
    #[serde(flatten)]
    pub request: Request,
}

#[derive(Serialize, Deserialize, Debug, Default)]
pub struct Answer {
    pub ok: bool,
    pub text: String,
    /// The file of the picture that belongs to it.
    pub picture: Option<PathBuf>,
    /// What of the workspace this shows.
    pub shown: Shown,
}

impl Answer {
    fn done(text: impl Into<String>) -> Answer {
        Answer { ok: true, text: text.into(), ..Answer::default() }
    }

    fn failed(text: impl Into<String>) -> Answer {
        Answer { text: text.into(), ..Answer::default() }
    }
}

/// A workspace's tool part at work. It ends when this is dropped.
pub struct Running {
    shared: Arc<Shared>,
    socket: PathBuf,
    /// The file made here: a later server's socket has the same name.
    file: u64,
    listening: Option<JoinHandle<()>>,
}

struct Shared {
    workspace: Workspace,
    hands: Arc<dyn Hands>,
    /// One action at a time.
    turn: Mutex<()>,
    pictures: Mutex<Pictures>,
    /// When which program was used, and on which picture that was decided: another agent has seen
    /// another one.
    acted: Mutex<Vec<(Instant, u32, Option<u32>)>>,
    terminal: Mutex<Terminal>,
    /// What the owner had copied before the agent pasted.
    clip: Mutex<Option<Clip>>,
    stopping: AtomicBool,
}

/// Serves `<folder>/tool.sock`. The display may be down, and may go and come back meanwhile.
/// What a labdeck that was killed left pressed is let go before this returns, so the owner's
/// first touch after a restart must come later than this.
pub fn serve(workspace: Workspace, hands: Arc<dyn Hands>) -> std::io::Result<Running> {
    let _ = act::release(&workspace);
    prompt::forget_left(&workspace);
    let socket = Workspace::socket(&workspace.folder);
    let _ = std::fs::remove_file(&socket);
    let listener = UnixListener::bind(&socket)?;
    std::fs::set_permissions(&socket, std::fs::Permissions::from_mode(0o600))?;
    let file = std::fs::metadata(&socket)?.ino();
    let shared = Arc::new(Shared {
        pictures: Mutex::new(Pictures::new(workspace.folder.join("pictures"))),
        workspace,
        hands,
        turn: Mutex::default(),
        acted: Mutex::default(),
        terminal: Mutex::default(),
        clip: Mutex::default(),
        stopping: AtomicBool::new(false),
    });
    let serving = shared.clone();
    let listening = std::thread::spawn(move || {
        for stream in listener.incoming() {
            if serving.stopping.load(Ordering::SeqCst) {
                return;
            }
            let Ok(stream) = stream else {
                // Out of files: try again a little later.
                std::thread::sleep(Duration::from_millis(100));
                continue;
            };
            let shared = serving.clone();
            std::thread::spawn(move || shared.converse(&stream));
        }
    });
    Ok(Running { shared, socket, file, listening: Some(listening) })
}

impl Running {
    pub fn workspace(&self) -> &Workspace {
        &self.shared.workspace
    }

    /// For when the owner's last page has gone. xpra leaves a mouse button pressed that was
    /// down when the page went. It is let go a moment later, unless a page is there again then.
    pub fn page_left(&self) {
        let shared = self.shared.clone();
        std::thread::spawn(move || {
            // xpra may still be at what the page sent last.
            std::thread::sleep(BACKLOG);
            let start = Instant::now();
            while !shared.stopping.load(Ordering::SeqCst) && !shared.hands.watched() && start.elapsed() < Duration::from_secs(60) {
                // An action at work may hold a button of its own. It lets go of the page's by itself.
                if let Ok(_turn) = shared.turn.try_lock() {
                    let _ = act::nobodys(&shared.workspace, &*shared.hands);
                    return;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        });
    }
}

impl Drop for Running {
    /// Lets go of a button held for a drag before it returns.
    fn drop(&mut self) {
        self.shared.stopping.store(true, Ordering::SeqCst);
        let ours = std::fs::metadata(&self.socket).is_ok_and(|now| now.ino() == self.file);
        // The listener looks at the flag when somebody comes.
        if ours && UnixStream::connect(&self.socket).is_ok() {
            if let Some(listening) = self.listening.take() {
                let _ = listening.join();
            }
        }
        if ours {
            let _ = std::fs::remove_file(&self.socket);
        }
        drop(lock(&self.shared.turn));
        prompt::forget(&self.shared.workspace, &mut lock(&self.shared.terminal));
        lock(&self.shared.clip).take();
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The process at the other end, if it is of the same account.
pub fn peer(stream: &UnixStream) -> Option<u32> {
    let mut peer = libc::ucred { pid: 0, uid: u32::MAX, gid: 0 };
    let mut size = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    // SAFETY: the kernel writes at most `size` bytes into `peer`; getuid cannot fail.
    unsafe {
        let asked = libc::getsockopt(stream.as_raw_fd(), libc::SOL_SOCKET, libc::SO_PEERCRED, (&raw mut peer).cast(), &mut size);
        (asked == 0 && peer.uid == libc::getuid()).then_some(peer.pid as u32)
    }
}

/// Whether the other end is closed: nobody waits for the answer.
fn hung_up(stream: &UnixStream) -> bool {
    let mut asked = libc::pollfd { fd: stream.as_raw_fd(), events: libc::POLLRDHUP, revents: 0 };
    // SAFETY: one valid pollfd, and no waiting.
    unsafe { libc::poll(&mut asked, 1, 0) > 0 && asked.revents & (libc::POLLRDHUP | libc::POLLHUP | libc::POLLERR) != 0 }
}

/// Tells the owner that the agent is done, however the action ended.
struct Told<'a>(&'a dyn Hands);

impl Drop for Told<'_> {
    fn drop(&mut self) {
        self.0.tell(Doing::Idle, None);
    }
}

impl Shared {
    fn converse(&self, stream: &UnixStream) {
        // Whatever the folder's rights became.
        if peer(stream).is_none() {
            return;
        }
        let mut reader = BufReader::new(stream);
        loop {
            let mut line = String::new();
            if !matches!(reader.by_ref().take(LONGEST_REQUEST).read_line(&mut line), Ok(n) if n > 0) {
                return;
            }
            let gone = || self.stopping.load(Ordering::SeqCst) || hung_up(stream);
            let answer = match serde_json::from_str::<Asked>(&line) {
                // A mistake in here must not take the button or the answer with it.
                Ok(asked) => std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.answer(asked, &gone)))
                    .unwrap_or_else(|_| Answer::failed("labdeck made a mistake in this; it may have happened in part. Look before you go on")),
                Err(e) => Answer::failed(format!("not understood: {e}")),
            };
            let mut answer = serde_json::to_vec(&answer).unwrap_or_default();
            answer.push(b'\n');
            let mut writer = stream;
            if writer.write_all(&answer).is_err() {
                return;
            }
        }
    }

    fn answer(&self, asked: Asked, gone: &dyn Fn() -> bool) -> Answer {
        self.hands.asked();
        let shown = asked.shown;
        let done = match asked.request {
            Request::Windows => self.windows().map(Answer::done),
            Request::Look { window } => self.look(window.as_deref(), shown, gone),
            Request::Click(at) => self.mouse("클릭", &[at.x, at.y], at.with, Pointer::Click { button: 1, times: 1 }, shown, gone),
            Request::Double(at) => self.mouse("두 번 클릭", &[at.x, at.y], at.with, Pointer::Click { button: 1, times: 2 }, shown, gone),
            Request::Right(at) => self.mouse("오른쪽 클릭", &[at.x, at.y], at.with, Pointer::Click { button: 3, times: 1 }, shown, gone),
            Request::Move(at) => self.mouse("포인터 이동", &[at.x, at.y], at.with, Pointer::Move, shown, gone),
            Request::Drag { points, slow, with } => self.mouse("끌기", &points, with, Pointer::Drag { slow }, shown, gone),
            Request::Scroll { x, y, dx, dy, with } => self.mouse("스크롤", &[x, y], with, Pointer::Scroll { dx: dx.clamp(-50, 50), dy: dy.clamp(-50, 50) }, shown, gone),
            Request::Type { text, window } => {
                // Each of the two characters would be an Enter.
                let text = text.replace("\r\n", "\n");
                self.keyboard(&format!("입력 \"{}\"", short(&text)), window.as_deref(), &Keys::Text(&text), shown, gone)
            }
            Request::Key { key, window } => self.keyboard(&format!("키 {}", short(&key)), window.as_deref(), &Keys::Chord(&key), shown, gone),
            Request::Shell { lines } => self.lines(lines.unwrap_or(40).clamp(1, 1000)),
            Request::Run { line, no_wait } => self.line(format!("명령 {}", short(&line)), &line, prompt::run, no_wait, shown, gone),
            Request::Answer { text } => self.line(format!("답 {}", short(&text)), &text, prompt::answer, false, shown, gone),
            Request::Wait { window, text, seconds } => {
                let limit = Duration::from_secs(seconds.unwrap_or(30).min(LONGEST_WAIT));
                self.wait(window.as_deref(), text.as_deref(), limit, shown, gone)
            }
        };
        done.unwrap_or_else(|stop| {
            let now = match stop.then {
                Then::Picture => {
                    self.quiet(|| self.hands.last_used(), gone);
                    self.look_again(stop.program, stop.moving)
                }
                Then::Lines => {
                    self.quiet(|| self.hands.last_typed(), gone);
                    self.lines(LINES)
                }
                Then::Nothing | Then::End => return Answer::failed(stop.why),
            };
            match now {
                Ok(now) => Answer { ok: false, text: format!("{}.\n{}", stop.why, now.text), ..now },
                Err(_) => Answer::failed(stop.why),
            }
        })
    }

    /// Waits until the owner has let go: what is shown while they work would be out of date at once.
    fn quiet(&self, last: impl Fn() -> Option<Duration>, gone: &dyn Fn() -> bool) {
        let start = Instant::now();
        let mut told = None;
        while last().is_some_and(|ago| ago < QUIET) && start.elapsed() < PATIENCE && !self.hands.paused() && !gone() {
            if told.is_none() {
                self.hands.tell(Doing::Waiting, None);
                told = Some(Told(&*self.hands));
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn open(&self) -> R<X> {
        X::open(self.workspace.display, &self.workspace.xauthority, Duration::from_secs(30))
    }

    /// The windows as they are. While no page has been connected xpra leaves new ones
    /// unmapped, and nothing can be seen or done in them; it is asked to map them. One the
    /// owner minimised stays so.
    fn see(&self, x: &X) -> R<Windows> {
        let hidden = |windows: &Windows| windows.list.iter().filter(|w| !w.shown && !w.minimised && w.wid != 0).map(|w| w.wid).collect::<Vec<_>>();
        let mut windows = x.windows()?;
        if !hidden(&windows).is_empty() {
            // A connected page does it by itself.
            std::thread::sleep(Duration::from_millis(150));
            windows = x.windows()?;
            for wid in hidden(&windows) {
                self.map(wid);
            }
            let start = Instant::now();
            while !hidden(&windows).is_empty() && start.elapsed() < Duration::from_secs(2) {
                std::thread::sleep(Duration::from_millis(20));
                windows = x.windows()?;
            }
        }
        Ok(windows)
    }

    fn map(&self, wid: u32) {
        let mut command = std::process::Command::new(&self.workspace.xpra);
        command.args(["control", &format!("socket://{}", self.workspace.xpra_socket.display()), "map", &wid.to_string()]);
        command.env_remove("DISPLAY").env_remove("LD_LIBRARY_PATH").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        let Ok(mut child) = command.spawn() else { return };
        let start = Instant::now();
        while matches!(child.try_wait(), Ok(None)) {
            if start.elapsed() > Duration::from_secs(10) {
                let _ = child.kill();
                let _ = child.wait();
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn windows(&self) -> R<String> {
        let windows = self.see(&self.open()?)?;
        if windows.list.is_empty() {
            return Ok("no program has a window".into());
        }
        let panes = Panes::read(&self.workspace);
        let top = windows.list.iter().rev().find(|w| w.shown).map(|w| w.id);
        let lines = windows.list.iter().rev().map(|w| {
            let state = if Some(w.id) == top {
                ", on top"
            } else if w.minimised {
                ", minimised"
            } else if !w.shown {
                ", not shown yet"
            } else {
                ""
            };
            let pid = w.pid.map_or(String::new(), |pid| format!(", pid {pid}{}", panes.of(pid).map_or(String::new(), |pane| format!(", pane {pane}"))));
            format!("{}  {}  {}  {:?}  {}x{}{state}{pid}", w.number(), w.program_name(), kind(w), w.title, w.w, w.h)
        });
        Ok(lines.collect::<Vec<_>>().join("\n"))
    }

    /// The program meant when none is named: the one in the asker's last picture, or the one on top.
    fn program(&self, windows: &Windows, shown: Shown) -> R<u32> {
        let last = shown.picture.and_then(|id| lock(&self.pictures).get(id).map(|p| p.program));
        last.filter(|program| windows.of(*program).next().is_some())
            .or_else(|| windows.list.iter().rev().find(|w| w.shown && w.kind != Kind::Tip).or(windows.list.last()).map(|w| w.program))
            .ok_or_else(|| Stop::new("no program has a window"))
    }

    fn look(&self, window: Option<&str>, shown: Shown, gone: &dyn Fn() -> bool) -> R<Answer> {
        let x = self.open()?;
        let mut windows = self.see(&x)?;
        let program = match window {
            Some(name) => windows.named(name)?.program,
            None => self.program(&windows, shown)?,
        };
        // Asked for by name, or the program has nothing else to see.
        let minimised = |w: &&Win| !w.shown && (window == Some(&w.number()) || !windows.of(program).any(|w| w.shown));
        let minimised: Vec<u32> = windows.of(program).filter(minimised).map(|w| w.wid).collect();
        if !minimised.is_empty() {
            // Opening it is more than looking.
            allowed(&*self.hands, gone)?;
            if self.hands.last_used().is_some_and(|ago| ago < QUIET) {
                return Err(Stop::new("the window is minimised, and the owner is using the display just now, so it was not opened. Try again in a moment"));
            }
            for wid in minimised {
                self.map(wid);
            }
            std::thread::sleep(Duration::from_millis(300));
            windows = x.windows()?;
        }
        let typing = shown.picture.and_then(|id| self.typing(id));
        self.picture(&x, &windows, program, typing, None)
    }

    /// For an action that was refused: its program as it is now. Which window the agent used last
    /// does not count any more, for the keyboard may be somewhere else in it.
    fn look_again(&self, program: Option<u32>, moving: Option<(i32, i32)>) -> R<Answer> {
        let x = self.open()?;
        let windows = self.see(&x)?;
        let program = program.filter(|program| windows.of(*program).next().is_some()).map_or_else(|| self.program(&windows, Shown::default()), Ok)?;
        self.picture(&x, &windows, program, None, moving)
    }

    fn picture(&self, x: &X, windows: &Windows, program: u32, typing: Option<u32>, moving: Option<(i32, i32)>) -> R<Answer> {
        let mut pictures = lock(&self.pictures);
        let typing = typing.filter(|id| windows.by_id(*id).is_some_and(|w| w.program == program));
        let picture = pictures.take(x, windows, program, typing, moving)?;
        let name = picture.windows.last().map(Win::program_name).unwrap_or_default();
        let mut text = format!("picture {} of {name}, {}x{}: {}\nwindows in it, the top one first:", picture.id, picture.width, picture.height, picture.path.display());
        for window in picture.windows.iter().rev() {
            let (left, top, w, h) = picture.place(window);
            text += &format!("\n{}  {}  {:?}  {w}x{h} at {left},{top}", window.number(), kind(window), window.title);
        }
        Ok(Answer { picture: Some(picture.path.clone()), shown: Shown { picture: Some(picture.id), terminal: None }, ..Answer::done(text) })
    }

    /// The picture of this number, which an action was decided on.
    fn known(&self, id: Option<u32>) -> R<Picture> {
        let id = id.ok_or_else(|| Stop::look("you had seen no picture when you asked for this. Nothing was sent. Here is one"))?;
        let known = lock(&self.pictures).get(id).cloned();
        known.ok_or_else(|| Stop::look(format!("there is no such picture any more as {id}, or something you did on it was refused. Nothing was sent. Go on from the new one")))
    }

    /// Whether another agent has used the program since the picture.
    fn others(&self, picture: &Picture) -> bool {
        lock(&self.acted).iter().any(|(at, program, on)| *program == picture.program && *on != Some(picture.id) && *at >= picture.at)
    }

    /// The window that text goes to after this picture. Not when somebody else has been there since:
    /// they may have clicked somewhere in it.
    fn typing(&self, id: u32) -> Option<u32> {
        let picture = lock(&self.pictures).get(id).cloned()?;
        let touched = self.hands.last_used().is_some_and(|ago| ago < picture.at.elapsed() + QUIET);
        picture.typing.filter(|_| !touched && !self.others(&picture))
    }

    /// One action, decided on this picture. When it is refused, so is whatever else was decided on
    /// it: an agent asks for a click and the text after it at once.
    fn step(&self, on: Option<u32>, gone: &dyn Fn() -> bool, action: impl FnOnce(Picture) -> R<Answer>) -> R<Answer> {
        let _turn = lock(&self.turn);
        let _ = act::release(&self.workspace);
        allowed(&*self.hands, gone).and_then(|()| self.known(on)).and_then(|picture| {
            let program = picture.program;
            action(picture).map_err(|stop| Stop { program: stop.program.or(Some(program)), ..stop })
        })
        .map_err(|stop| {
            if let Some(id) = on {
                lock(&self.pictures).forget(id);
            }
            stop.or(Then::Picture)
        })
    }

    fn mouse(&self, name: &str, points: &[i32], with: With, what: Pointer, shown: Shown, gone: &dyn Fn() -> bool) -> R<Answer> {
        self.step(shown.picture.or(with.look), gone, |last| {
            if !points.len().is_multiple_of(2) || points.len() < if matches!(what, Pointer::Drag { .. }) { 4 } else { 2 } {
                return Err(Stop::new("points are pairs of x and y"));
            }
            let points: Vec<(i32, i32)> = points.chunks_exact(2).map(|p| (p[0], p[1])).collect();
            let places: Vec<String> = points.iter().map(|(x, y)| format!("({x}, {y})")).collect();
            let picture = match with.look {
                Some(id) => self.known(Some(id))?,
                None => last.clone(),
            };
            let (sx, sy) = picture.on_screen(points[0].0, points[0].1)?;
            let target = picture.top_at(sx, sy).cloned();
            let target = target.ok_or_else(|| Stop::new(format!("there is no window at {},{} in picture {}", points[0].0, points[0].1, picture.id)))?;
            let label = format!("{name} {}", places.join(" → "));
            // A menu gives the keyboard back to the window it is of.
            let typing = if matches!(what, Pointer::Click { .. } | Pointer::Drag { .. }) && target.kind != Kind::Menu { Some(target.id) } else { last.typing };
            let done = self.action(&label, &last, &picture, &target, typing, false, gone, |act| act.pointer(&points, &with.mods, what));
            done.map_err(|stop| Stop { program: Some(picture.program), ..stop })
        })
    }

    fn keyboard(&self, label: &str, window: Option<&str>, keys: &Keys, shown: Shown, gone: &dyn Fn() -> bool) -> R<Answer> {
        self.step(shown.picture, gone, |picture| {
            let target = match window {
                Some(name) => picture.windows.iter().find(|w| w.is(name)).ok_or_else(|| self.unseen(name))?,
                None => {
                    let used = picture.typing.and_then(|id| picture.windows.iter().find(|w| w.id == id));
                    let used = used.ok_or_else(|| Stop::look("it is not clear which window is meant: click into a window first, or name one. Nothing was sent"))?;
                    if let Some(dialog) = picture.windows.iter().rev().find(|w| w.modal).filter(|w| w.id != used.id) {
                        return Err(Stop::look(format!("a dialog is open: {} {:?}. Nothing was sent. Name the window that is meant", dialog.number(), dialog.title)));
                    }
                    used
                }
            };
            // A program at work may be waiting for just these.
            let interrupts = matches!(keys, Keys::Chord(key) if ["escape", "esc", "ctrl+c"].contains(&key.to_lowercase().as_str()));
            let mut answer = self.action(label, &picture, &picture, target, Some(target.id), interrupts, gone, |act| act.keys(target, keys))?;
            answer.text = format!("sent to {} {:?}\n{}", target.number(), target.title, answer.text);
            Ok(answer)
        })
    }

    /// A window named that is not in the asker's last picture.
    fn unseen(&self, name: &str) -> Stop {
        let program = self.open().and_then(|x| Ok(x.windows()?.named(name)?.program));
        match program {
            Ok(program) => Stop { program: Some(program), ..Stop::look(format!("window {name} was not in your last picture. Nothing was sent. Here it is")) },
            Err(stop) => Stop::look(format!("{}. Nothing was sent", stop.why)),
        }
    }

    /// One action in a program's window, decided on the picture `last`, with its places from
    /// `picture`, and what came of it.
    #[allow(clippy::too_many_arguments)]
    fn action(&self, label: &str, last: &Picture, picture: &Picture, target: &Win, typing: Option<u32>, interrupts: bool, gone: &dyn Fn() -> bool, send: impl FnOnce(&Act) -> R<()>) -> R<Answer> {
        let _told = Told(&*self.hands);
        self.hands.tell(Doing::Acting, Some(label.to_string()));
        if self.others(last) {
            return Err(Stop::look("another agent has used this program since your last picture. Nothing was sent. Look at the new one and decide again"));
        }
        let act = Act { workspace: &self.workspace, hands: &*self.hands, clip: &self.clip, gone, picture };
        let x = self.open()?;
        let before = self.see(&x)?;
        act.still(&before)?;
        let program = picture.program;
        let mut watch = Watch::new(self.open()?, &before, program)?;
        // What is sent now would be done some time later, to whatever is there then.
        if !interrupts && watch.answers(target.id, Duration::from_secs(3))? == Some(false) {
            return Err(Stop::new("the program is busy and has not answered for 3 seconds. Nothing was sent. `wait` waits for it, then try again; escape and ctrl+c are sent also now"));
        }
        let sent = send(&act);
        let acted = || {
            let mut acted = lock(&self.acted);
            acted.push((Instant::now(), program, Some(last.id)));
            let old = acted.len().saturating_sub(50);
            acted.drain(..old);
        };
        acted();
        sent?;
        for picture in [last, picture] {
            if let Some(window) = typing {
                lock(&self.pictures).types_into(picture.id, window);
            }
        }
        let effect = watch.settle(target.id, gone)?;
        // Whoever has looked before it was done has seen half of it.
        acted();
        self.outcome(&before, program, target.id, &effect, self.typing(last.id))
    }

    /// The text and picture after an action.
    fn outcome(&self, before: &Windows, program: u32, target: u32, effect: &Effect, typing: Option<u32>) -> R<Answer> {
        let x = self.open()?;
        let after = self.see(&x)?;
        let mut text = Vec::new();
        let new: Vec<&Win> = after.list.iter().filter(|w| before.by_id(w.id).is_none()).collect();
        let closed: Vec<&Win> = before.list.iter().filter(|w| after.by_id(w.id).is_none()).collect();
        for window in &new {
            let whose = if window.program == program { String::new() } else { format!(" of another program, {}", window.program_name()) };
            text.push(format!("new window{whose}: {}  {}  {:?}", window.number(), kind(window), window.title));
        }
        for window in &closed {
            text.push(format!("closed: {}  {}  {:?}", window.number(), kind(window), window.title));
        }
        if effect.busy {
            text.push("the program has not answered yet: it still works on it. `wait` waits for it".into());
        }
        if after.of(program).next().is_none() {
            text.push("the program has no window any more".into());
            return Ok(Answer::done(text.join("\n")));
        }
        let last = lock(&self.pictures).last_of(program).map(|p| p.hash);
        let seen = self.picture(&x, &after, program, typing, None)?;
        let same = last.is_some_and(|last| lock(&self.pictures).last_of(program).is_some_and(|now| now.hash == last));
        if new.is_empty() && closed.is_empty() && !effect.busy && (same || !effect.any) {
            text.push("nothing changed".into());
            if let Some(dialog) = after.of(program).rev().find(|w| w.shown && w.kind == Kind::Dialog && w.id != target) {
                text.push(format!("a dialog is open, which may have to be answered first: {}  {:?}", dialog.number(), dialog.title));
            }
        }
        text.push(seen.text);
        Ok(Answer { text: text.join("\n"), ..seen })
    }

    /// The terminal's last lines.
    fn lines(&self, count: usize) -> R<Answer> {
        let at = now();
        let text = prompt::shell(&self.workspace, &self.terminal, count)?;
        Ok(Answer { shown: Shown { terminal: Some(at), picture: None }, ..Answer::done(text) })
    }

    /// A line for the terminal. The turn is over once it is sent: what the line opens can be
    /// used while it runs.
    fn line(&self, label: String, line: &str, send: prompt::Send, no_wait: bool, shown: Shown, gone: &dyn Fn() -> bool) -> R<Answer> {
        let run = {
            let _turn = lock(&self.turn);
            allowed(&*self.hands, gone)?;
            let _told = Told(&*self.hands);
            self.hands.tell(Doing::Acting, Some(label));
            let mut terminal = lock(&self.terminal);
            let typed = self.hands.last_typed().map(|ago| now().saturating_sub(ago.as_millis() as u64) + QUIET.as_millis() as u64);
            let sent = if terminal.refused.contains(&shown.terminal) {
                Err(Stop::new("a line before this one was refused, and you asked for this one before you saw that. Nothing was sent"))
            } else if typed.is_some_and(|typed| typed > shown.terminal.unwrap_or(0)) {
                Err(Stop::new("the owner has typed in the terminal since you last saw it. Nothing was sent. Look at its last lines and decide again"))
            } else {
                send(&self.workspace, &mut terminal, line, &*self.hands, gone)
            };
            if let Err(stop) = sent {
                terminal.refused.insert(shown.terminal);
                return Err(stop.or(Then::Lines));
            }
            terminal.running.clone()
        };
        match run {
            Some(run) if !no_wait => self.finish(&run, RUN, gone),
            _ => Ok(Answer::done("sent; `wait` gives the output")),
        }
    }

    fn finish(&self, run: &Run, limit: Duration, gone: &dyn Fn() -> bool) -> R<Answer> {
        let end = prompt::wait(&self.workspace, &self.terminal, run, limit, gone)?;
        let at = now();
        let text = prompt::output(&self.workspace, &self.terminal, run, matches!(end, End::Prompt))?;
        let more = match end {
            End::Prompt => String::new(),
            End::Asks(line) => format!("\n[the terminal waits for something: {line:?}; `answer` answers it]"),
            End::Running => "\n[still running; `wait` waits for it]".into(),
        };
        Ok(Answer { shown: Shown { terminal: Some(at), picture: None }, ..Answer::done(text + &more) })
    }

    fn wait(&self, window: Option<&str>, text: Option<&str>, limit: Duration, shown: Shown, gone: &dyn Fn() -> bool) -> R<Answer> {
        let start = Instant::now();
        let running = lock(&self.terminal).running.clone();
        let typing = || shown.picture.and_then(|id| self.typing(id));
        if window.is_none() && text.is_none() {
            if let Some(run) = &running {
                return self.finish(run, limit, gone);
            }
            let x = self.open()?;
            let windows = self.see(&x)?;
            let program = self.program(&windows, shown)?;
            let mut watch = Watch::new(self.open()?, &windows, program)?;
            let Some(top) = windows.of(program).rev().find(|w| w.shown && w.kind != Kind::Tip) else { return Err(Stop::new("no program has a window")) };
            loop {
                let effect = watch.settle(top.id, gone)?;
                if !effect.busy || start.elapsed() > limit || gone() {
                    return self.outcome(&windows, program, top.id, &effect, typing());
                }
            }
        }
        while start.elapsed() < limit && !gone() {
            if let Some(title) = window {
                let x = self.open()?;
                let windows = self.see(&x)?;
                let title = title.to_lowercase();
                if let Some(found) = windows.list.iter().rev().find(|w| w.shown && w.title.to_lowercase().contains(&title)) {
                    // It is there before the program has painted it.
                    Watch::new(self.open()?, &windows, found.program)?.settle(found.id, gone)?;
                    return self.picture(&x, &x.windows()?, found.program, typing(), None);
                }
            }
            if let Some(line) = text.map(|text| prompt::find(&self.workspace, running.as_ref(), text)).transpose()?.flatten() {
                return Ok(Answer::done(format!("found: {line}")));
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        Err(Stop::new(format!("not there after {} s", start.elapsed().as_secs())))
    }
}

fn kind(window: &Win) -> &'static str {
    match window.kind {
        Kind::Main => "window",
        Kind::Dialog if window.modal => "dialog that blocks the others",
        Kind::Dialog => "dialog",
        Kind::Menu => "menu",
        Kind::Tip => "tooltip",
    }
}

fn short(text: &str) -> String {
    let line = text.lines().next().unwrap_or_default();
    if line.chars().count() > 40 || line.len() < text.trim_end().len() {
        return line.chars().take(40).collect::<String>() + "…";
    }
    line.to_string()
}

/// Which terminal pane a program was started from.
struct Panes(Vec<(u32, String)>);

impl Panes {
    fn read(workspace: &Workspace) -> Panes {
        let list = prompt::tmux(workspace, &["list-panes", "-a", "-F", "#{pane_pid} #{pane_id}"], None).unwrap_or_default();
        Panes(list.lines().filter_map(|line| line.split_once(' ')).filter_map(|(pid, pane)| Some((pid.parse().ok()?, pane.to_string()))).collect())
    }

    /// Up the process tree; for one that left it, by what its environment still says.
    fn of(&self, pid: u32) -> Option<String> {
        let mut at = pid;
        while at > 1 {
            if let Some((_, pane)) = self.0.iter().find(|(pid, _)| *pid == at) {
                return Some(pane.clone());
            }
            let stat = std::fs::read_to_string(format!("/proc/{at}/stat")).ok()?;
            at = stat[stat.rfind(')')? + 1..].split_whitespace().nth(1)?.parse().ok()?;
        }
        let environment = std::fs::read(format!("/proc/{pid}/environ")).ok()?;
        let pane = environment.split(|b| *b == 0).find_map(|entry| entry.strip_prefix(b"TMUX_PANE="))?;
        let pane = String::from_utf8_lossy(pane).into_owned();
        self.0.iter().any(|(_, known)| *known == pane).then_some(pane)
    }
}
