//! `labdeck tool` against real programs on a private xpra session of the test's own.

mod common;

use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use common::person::{Copied, Person};
use common::tmux::TestTmux;
use labdeck::desk_tool::hands::{Doing, Hands};
use labdeck::desk_tool::{serve, Running, Workspace};
use serde_json::{json, Value};
use x11rb::protocol::xproto::{BUTTON_PRESS_EVENT, KEY_PRESS_EVENT, KEY_RELEASE_EVENT};

static ONE: Mutex<()> = Mutex::new(());

/// A window that writes down every event it gets. Arguments: log, title, geometry.
const LOGGER: &str = r#"
import tkinter as tk, sys
log = open(sys.argv[1], 'a', buffering=1)
r = tk.Tk(); r.title(sys.argv[2]); r.geometry(sys.argv[3])
c = tk.Canvas(r, width=400, height=200, bg='white', highlightthickness=0); c.pack()
e = tk.Entry(r, insertofftime=0); e.pack(fill='x'); e.focus_set()  # a blinking cursor is a change
def ev(k):
    def f(v):
        log.write(f"{k} {v.num} {v.x},{v.y} {v.state & 5}\n")
        if k == 'press' and v.num == 1: c.create_rectangle(v.x-3, v.y-3, v.x+3, v.y+3, fill='red')
    return f
c.bind('<ButtonPress>', ev('press')); c.bind('<ButtonRelease>', ev('release')); c.bind('<B1-Motion>', ev('motion'))
last = ['']
def tick():
    if e.get() != last[0]:
        last[0] = e.get(); open(sys.argv[1] + '.text', 'w').write(e.get())
    r.after(50, tick)
m = tk.Menu(r, tearoff=0); m.add_command(label='first', command=lambda: log.write('menu first\n')); m.add_command(label='second', command=lambda: log.write('menu second\n'))
c.bind('<Button-3>', lambda v: m.tk_popup(v.x_root, v.y_root))
r.bind('<F2>', lambda v: (setattr(r, 'top', tk.Toplevel(r)), r.top.title('extra window'), r.top.transient(r)))
r.bind('<F4>', lambda v: r.geometry('+300+300'))
tick(); r.mainloop()
"#;

const QT: &str = r#"
import sys
from PyQt5.QtWidgets import *
a = QApplication([])
w = QWidget(); w.setWindowTitle('qtmain'); w.resize(400, 200)
l = QVBoxLayout(w); e = QLineEdit(); b = QPushButton('ask'); l.addWidget(e); l.addWidget(b)
e.textChanged.connect(lambda t: open(sys.argv[1], 'w').write(t))
b.clicked.connect(lambda: QMessageBox.question(w, 'really?', 'go on'))
w.show(); a.exec_()
"#;

/// One program with two windows. Arguments: the folder for what is typed in each.
const TWO: &str = r#"
import tkinter as tk, sys
r = tk.Tk(); t = tk.Toplevel(r)
def entry(w, name, place):
    w.title(name); w.geometry(place); v = tk.StringVar(); e = tk.Entry(w, textvariable=v, width=60); e.pack(); e.focus_set()
    v.trace_add('write', lambda *a: open(f'{sys.argv[1]}/{name}', 'w').write(v.get()))
entry(r, 'agents', '+50+60'); entry(t, 'owners', '+50+300'); r.mainloop()
"#;

#[derive(Default)]
struct Owner {
    paused: AtomicBool,
    used: Mutex<Option<Instant>>,
    /// They begin right after they were asked for this many times.
    begins: AtomicUsize,
    typed: Mutex<Option<Instant>>,
    /// The process group in front when they typed something they have not ended.
    begun: Mutex<Option<u32>>,
    sending: Mutex<()>,
    /// No page shows the display.
    alone: AtomicBool,
    told: Mutex<Vec<String>>,
}

impl Owner {
    /// As labdeck's own: what is just being sent is waited for.
    fn pause(&self, paused: bool) {
        self.paused.store(paused, Ordering::SeqCst);
        drop(self.sending());
    }
}

impl Hands for Owner {
    fn paused(&self) -> bool {
        self.paused.load(Ordering::SeqCst)
    }
    fn last_used(&self) -> Option<Duration> {
        let mut used = self.used.lock().unwrap();
        let ago = used.map(|at| at.elapsed());
        if self.begins.load(Ordering::SeqCst) > 0 && self.begins.fetch_sub(1, Ordering::SeqCst) == 1 {
            *used = Some(Instant::now());
        }
        ago
    }
    fn watched(&self) -> bool {
        !self.alone.load(Ordering::SeqCst)
    }
    fn last_typed(&self) -> Option<Duration> {
        self.typed.lock().unwrap().map(|at| at.elapsed())
    }
    fn begun(&self) -> Option<u32> {
        *self.begun.lock().unwrap()
    }
    fn sending(&self) -> MutexGuard<'_, ()> {
        self.sending.lock().unwrap_or_else(|p| p.into_inner())
    }
    fn asked(&self) {}
    fn tell(&self, state: Doing, what: Option<String>) {
        let state = match state {
            Doing::Idle => "idle",
            Doing::Acting => "acting",
            Doing::Waiting => "waiting",
        };
        self.told.lock().unwrap().push(format!("{state} {}", what.unwrap_or_default()));
    }
}

/// An xpra session and a terminal of the test's own. Everything started here is stopped by
/// its number at the end, also after a failure.
struct Desk {
    folder: tempfile::TempDir,
    workspace: Workspace,
    cookie: [u8; 16],
    xpra: Option<(Child, u32)>,
    programs: Vec<Child>,
    tmux: TestTmux,
    owner: Arc<Owner>,
    running: Option<Running>,
    /// What the test has seen last, as an agent has.
    shown: Mutex<Value>,
    _one: MutexGuard<'static, ()>,
}

/// None, with a message, where the tests cannot run.
fn desk() -> Option<Desk> {
    // Set LABDECK_TEST_XPRA to an xpra that works here; without it these tests are passed over.
    let xpra = PathBuf::from(std::env::var_os("LABDECK_TEST_XPRA").unwrap_or_default());
    if !xpra.is_file() || !Path::new("/usr/bin/Xvfb").is_file() {
        eprintln!("skipped: LABDECK_TEST_XPRA is not set, or Xvfb is missing");
        return None;
    }
    let one = ONE.lock().unwrap_or_else(|p| p.into_inner());
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().to_path_buf();
    let free = |n: &u32| !Path::new(&format!("/tmp/.X{n}-lock")).exists() && !Path::new(&format!("/tmp/.X11-unix/X{n}")).exists();
    let display = (360..400).find(free).expect("a free display");
    let tmux = TestTmux::unstarted();
    tmux.run(&["new-session", "-d", "-s", "base", "-n", "terminal", "-x", "100", "-y", "24", "-e", &format!("DISPLAY=:{display}"), "-e", &format!("XAUTHORITY={}", path.join("xauthority").display()), "-e", "PS1=me:\\w$ ", "/bin/bash --norc --noprofile"]);
    let pane = tmux.run(&["display-message", "-p", "-t", "base", "#{pane_id}"]);
    let workspace = Workspace {
        display,
        xauthority: path.join("xauthority"),
        xpra,
        xpra_socket: path.join("xpra.sock"),
        tmux: common::tmux_bin(),
        tmux_socket: Some(tmux.socket.clone()),
        pane,
        folder: path,
    };
    let mut desk = Desk { folder, workspace, cookie: rand::random(), xpra: None, programs: vec![], tmux, owner: Arc::default(), running: None, shown: Mutex::new(json!({})), _one: one };
    desk.start_display();
    desk.serve();
    Some(desk)
}

impl Desk {
    fn path(&self, name: &str) -> PathBuf {
        self.folder.path().join(name)
    }

    fn serve(&mut self) {
        self.running = None;
        self.running = Some(serve(self.workspace.clone(), self.owner.clone()).unwrap());
    }

    fn start_display(&mut self) {
        let n = self.workspace.display;
        let mut entry = vec![1, 0];
        for field in [&b"test"[..], n.to_string().as_bytes(), b"MIT-MAGIC-COOKIE-1", &self.cookie] {
            entry.extend((field.len() as u16).to_be_bytes());
            entry.extend(field);
        }
        let mut file = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&self.workspace.xauthority).unwrap();
        file.write_all(&entry).unwrap();
        let base = self.path("x");
        std::fs::create_dir_all(&base).unwrap();
        let args = labdeck::xpra::build_xpra_args(6, &format!(":{n}"), &self.workspace.xpra_socket, &base, Path::new("/usr/share/xpra/www"), &self.workspace.xauthority);
        let log = std::fs::File::create(self.path("xpra.log")).unwrap();
        let mut command = Command::new(&self.workspace.xpra);
        command.args(args).stdin(Stdio::null()).stdout(log.try_clone().unwrap()).stderr(log);
        self.quiet(&mut command);
        let child = command.spawn().unwrap();
        self.xpra = Some((child, 0));
        let start = Instant::now();
        while UnixStream::connect(&self.workspace.xpra_socket).is_err() {
            assert!(start.elapsed() < Duration::from_secs(60), "xpra did not start: {}", std::fs::read_to_string(self.path("xpra.log")).unwrap_or_default());
            std::thread::sleep(Duration::from_millis(50));
        }
        let xvfb = std::fs::read_to_string(format!("/tmp/.X{n}-lock")).unwrap().trim().parse().unwrap();
        self.xpra.as_mut().unwrap().1 = xvfb;
    }

    /// The environment of the test's own display, with nothing written into the real home and
    /// no GPU.
    fn quiet(&self, command: &mut Command) {
        for name in ["DISPLAY", "LD_LIBRARY_PATH", "DBUS_SESSION_BUS_ADDRESS", "TMUX", "TMUX_PANE"] {
            command.env_remove(name);
        }
        command.env("HOME", self.folder.path()).env("XDG_CONFIG_HOME", self.path("config")).env("XAUTHORITY", &self.workspace.xauthority);
        command.envs([("NVIDIA_VISIBLE_DEVICES", "void"), ("CUDA_VISIBLE_DEVICES", ""), ("__GLX_VENDOR_LIBRARY_NAME", "mesa"), ("LIBGL_ALWAYS_SOFTWARE", "1")]);
    }

    fn stop_display(&mut self) {
        let Some((mut child, xvfb)) = self.xpra.take() else { return };
        // ibus, which xpra starts and leaves.
        let mut input_methods = on_display(self.workspace.display, &self.workspace.xauthority);
        input_methods.retain(|pid| std::fs::read_to_string(format!("/proc/{pid}/comm")).is_ok_and(|name| name.starts_with("ibus")));
        // SAFETY: signals to processes this test started, by their recorded numbers.
        unsafe { libc::kill(child.id() as i32, libc::SIGTERM) };
        let start = Instant::now();
        while matches!(child.try_wait(), Ok(None)) && start.elapsed() < Duration::from_secs(20) {
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = child.kill();
        let _ = child.wait();
        for pid in input_methods.into_iter().chain([xvfb]) {
            let start = Instant::now();
            while pid != 0 && Path::new(&format!("/proc/{pid}")).exists() && start.elapsed() < Duration::from_secs(10) {
                if start.elapsed() > Duration::from_secs(2) {
                    unsafe { libc::kill(pid as i32, libc::SIGKILL) };
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    }

    fn start(&mut self, program: &str, args: &[&str], title: &str) {
        let mut command = Command::new(program);
        command.args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        self.quiet(&mut command);
        command.env("DISPLAY", format!(":{}", self.workspace.display));
        self.programs.push(command.spawn().unwrap());
        self.window(title);
    }

    fn logger(&mut self, title: &str, geometry: &str) {
        std::fs::write(self.path("logger.py"), LOGGER).unwrap();
        let (script, log) = (self.path("logger.py").display().to_string(), self.path(title).display().to_string());
        self.start("/usr/bin/python3", &[&script, &log, title, geometry], title);
    }

    /// The owner has copied something in a program.
    fn copied(&mut self) {
        self.start("/usr/bin/python3", &["-c", "import tkinter as tk; r = tk.Tk(); r.title('copied'); r.clipboard_append('of the owner'); r.mainloop()"], "copied");
    }

    fn log(&self, title: &str) -> String {
        std::fs::read_to_string(self.path(title)).unwrap_or_default()
    }

    /// The number of the window with this title, once it is there.
    fn window(&self, title: &str) -> String {
        let start = Instant::now();
        loop {
            let list = self.ask(json!({"do": "windows"})).1;
            let found = list.lines().find(|line| line.contains(title) && !line.contains("not shown")).map(|line| line.split(' ').next().unwrap().to_string());
            if let Some(found) = found {
                return found;
            }
            assert!(start.elapsed() < Duration::from_secs(40), "no window {title}: {list}");
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    fn ask(&self, request: Value) -> (bool, String) {
        let answer = read(&self.send(request));
        let mut shown = self.shown.lock().unwrap();
        for (what, now) in answer["shown"].as_object().into_iter().flatten().filter(|(_, now)| !now.is_null()) {
            shown[what] = now.clone();
        }
        (answer["ok"] == true, answer["text"].as_str().unwrap_or_default().to_string())
    }

    fn send(&self, mut request: Value) -> UnixStream {
        if request.get("shown").is_none() {
            request["shown"] = self.shown.lock().unwrap().clone();
        }
        let mut stream = UnixStream::connect(Workspace::socket(self.folder.path())).unwrap();
        stream.write_all(format!("{request}\n").as_bytes()).unwrap();
        stream
    }

    fn done(&self, request: Value) -> String {
        let (ok, text) = self.ask(request.clone());
        assert!(ok, "{request}: {text}");
        text
    }

    fn refused(&self, request: Value) -> String {
        let (ok, text) = self.ask(request.clone());
        assert!(!ok, "{request} was done: {text}");
        text
    }

    fn look(&self, title: &str) -> String {
        self.done(json!({"do": "look", "window": self.window(title)}))
    }

    fn person(&self) -> Person {
        Person::on(self.workspace.display, &self.workspace.xauthority)
    }

    /// Waits for a file to say something.
    fn until(&self, name: &str, right: impl Fn(&str) -> bool) -> String {
        let start = Instant::now();
        loop {
            let text = self.log(name);
            if right(&text) || start.elapsed() > Duration::from_secs(10) {
                return text;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        self.running = None;
        for program in &mut self.programs {
            let _ = program.kill();
            let _ = program.wait();
        }
        let _ = self.tmux.try_run(&["kill-server"]);
        self.stop_display();
        let left = on_display(self.workspace.display, &self.workspace.xauthority);
        for pid in &left {
            // SAFETY: only processes with this test's own Xauthority file in their environment.
            unsafe { libc::kill(*pid as i32, libc::SIGKILL) };
        }
        if !std::thread::panicking() {
            assert!(left.is_empty(), "left behind: {left:?}");
        }
    }
}

/// What still runs with the test's display and Xauthority file.
fn on_display(display: u32, xauthority: &Path) -> Vec<u32> {
    let wanted = [format!("DISPLAY=:{display}"), format!("XAUTHORITY={}", xauthority.display())];
    let processes = std::fs::read_dir("/proc").unwrap().flatten().filter_map(|entry| entry.file_name().to_str()?.parse::<u32>().ok());
    processes
        .filter(|pid| {
            let environment = std::fs::read(format!("/proc/{pid}/environ")).unwrap_or_default();
            wanted.iter().all(|wanted| environment.split(|b| *b == 0).any(|entry| entry == wanted.as_bytes()))
        })
        .collect()
}

fn read(stream: &UnixStream) -> Value {
    let mut line = String::new();
    BufReader::new(stream).read_line(&mut line).unwrap();
    serde_json::from_str(&line).unwrap_or(Value::Null)
}

/// The place of a window in the picture, from the answer's list.
fn place(text: &str, title: &str) -> (i32, i32) {
    let line = text.lines().rev().find(|line| line.contains(title) && line.contains(" at ")).unwrap_or_else(|| panic!("no {title} in {text}"));
    let (x, y) = line.rsplit_once(" at ").unwrap().1.split_once(',').unwrap();
    (x.parse().unwrap(), y.parse().unwrap())
}

#[test]
fn every_kind_of_click_arrives_as_sent() {
    let Some(mut desk) = desk() else { return };
    desk.logger("one", "400x230+50+60");
    // Opened with no page connected, it is still seen.
    let text = desk.look("one");
    assert!(text.contains("400x230"), "{text}");
    let picture = PathBuf::from(text.lines().next().unwrap().rsplit(' ').next().unwrap());
    assert_eq!(std::fs::metadata(&picture).unwrap().permissions().mode() & 0o777, 0o600);
    let mut reader = png::Decoder::new(BufReader::new(std::fs::File::open(&picture).unwrap())).read_info().unwrap();
    let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
    let size = reader.next_frame(&mut pixels).unwrap();
    assert_eq!((size.width, size.height), (400, 230));
    assert_eq!(pixels[(100 * 400 + 100) * 3..][..3], [255, 255, 255]);

    let text = desk.done(json!({"do": "click", "x": 100, "y": 50, "mods": ["ctrl", "shift"]}));
    assert!(!text.contains("nothing changed"), "{text}");
    desk.done(json!({"do": "double", "x": 10, "y": 11}));
    desk.done(json!({"do": "scroll", "x": 20, "y": 21, "dx": 0, "dy": -2}));
    desk.done(json!({"do": "drag", "points": [30, 40, 90, 40, 90, 100]}));
    let log = desk.until("one", |log| log.contains("release 1 90,100"));
    let mut lines: Vec<&str> = log.lines().collect();
    let motions = lines.iter().filter(|line| line.starts_with("motion")).count();
    assert!(motions >= 1, "{log}");
    lines.retain(|line| !line.starts_with("motion"));
    assert_eq!(
        lines,
        ["press 1 100,50 5", "release 1 100,50 5", "press 1 10,11 0", "release 1 10,11 0", "press 1 10,11 0", "release 1 10,11 0", "press 4 20,21 0", "release 4 20,21 0", "press 4 20,21 0", "release 4 20,21 0", "press 1 30,40 0", "release 1 90,100 0"]
    );
    let text = desk.done(json!({"do": "move", "x": 5, "y": 5}));
    assert!(text.contains("nothing changed"), "{text}");
    assert!(desk.owner.told.lock().unwrap().contains(&"acting 끌기 (30, 40) → (90, 40) → (90, 100)".to_string()));
    assert_eq!(desk.owner.told.lock().unwrap().last().unwrap(), "idle ");

    // A menu is a window of its own; a click on it goes there.
    let text = desk.done(json!({"do": "right", "x": 200, "y": 100}));
    assert!(text.contains("new window") && text.contains("menu"), "{text}");
    let (x, y) = place(&text, "  menu  ");
    desk.done(json!({"do": "click", "x": x + 15, "y": y + 35}));
    assert!(desk.until("one", |log| log.contains("menu")).contains("menu second"));
    assert!(!desk.path("held").exists());
}

#[test]
fn a_click_never_lands_where_the_picture_did_not_show_it() {
    let Some(mut desk) = desk() else { return };
    desk.logger("one", "400x230+50+60");
    desk.logger("two", "400x230+500+60");
    let person = desk.person();
    desk.look("one");
    // Moved since: refused, with a new picture.
    person.place("one", 80, 90);
    let text = desk.refused(json!({"do": "click", "x": 100, "y": 50}));
    assert!(text.contains("Nothing was sent") && text.contains("picture "), "{text}");
    // An own dialog came over the point.
    desk.done(json!({"do": "key", "key": "f2", "window": desk.window("one")}));
    let old = desk.look("one");
    let extra = place(&old, "extra window");
    person.place("extra window", 100, 100);
    let text = desk.refused(json!({"do": "click", "x": extra.0 + 5, "y": extra.1 + 5}));
    assert!(text.contains("no longer as in picture"), "{text}");
    // A picture that is not known any more.
    assert!(desk.refused(json!({"do": "click", "x": 1, "y": 1, "look": 999})).contains("no such picture"));
    assert_eq!(desk.log("one"), "");

    // Another program lies over it: the click goes to the right one, and the order stays.
    desk.look("two");
    person.place("two", 90, 100);
    let two = desk.look("two");
    assert!(two.contains("windows in it"));
    person.place("one", 60, 60);
    person.raise("one");
    assert!(person.frame("one").1 > person.frame("two").1);
    desk.done(json!({"do": "click", "x": 150, "y": 120}));
    assert!(person.frame("one").1 > person.frame("two").1);
    assert_eq!(desk.until("two", |log| log.contains("release")), "press 1 150,120 0\nrelease 1 150,120 0\n");
    assert_eq!(desk.log("one"), "");

    // One with an open menu takes every click; nothing is sent then.
    let wid = desk.look("one");
    let (x, y) = place(&wid, "\"one\"");
    desk.done(json!({"do": "right", "x": x + 20, "y": y + 20}));
    let before = desk.log("one");
    let look = desk.look("two").split(' ').nth(1).unwrap().parse::<u32>().unwrap();
    desk.look("one");
    let text = desk.refused(json!({"do": "click", "x": 380, "y": 190, "look": look}));
    assert!(text.contains("has a menu open") && text.contains("\"two\""), "{text}");
    assert_eq!((desk.log("one"), desk.log("two").lines().count()), (before, 2));
}

/// As the probe's `conflict.sh` and `lend.sh`: the owner's side sends input without a stop.
#[test]
fn the_owners_input_and_the_agents_do_not_mix() {
    let Some(mut desk) = desk() else { return };
    desk.logger("agent", "400x230+50+60");
    desk.logger("owner", "400x230+500+60");
    desk.look("agent");
    let stop = Arc::new(AtomicBool::new(false));
    let (person, stopped) = (desk.person(), stop.clone());
    let moving = std::thread::spawn(move || {
        for i in (0..).take_while(|_| !stopped.load(Ordering::SeqCst)) {
            let angle = f64::from(i) / 3.0;
            person.go(700 + (100.0 * angle.sin()) as i16, 160 + (60.0 * angle.cos()) as i16);
            std::thread::sleep(Duration::from_millis(4));
        }
    });
    for i in 0..20 {
        desk.done(json!({"do": "click", "x": 20 + i * 10, "y": 30}));
        desk.done(json!({"do": "drag", "points": [20 + i * 10, 50, 200, 150]}));
    }
    stop.store(true, Ordering::SeqCst);
    moving.join().unwrap();
    let log = desk.until("agent", |log| log.matches("release").count() == 40);
    let clicks: Vec<&str> = log.lines().filter(|line| !line.starts_with("motion")).collect();
    let right: Vec<String> = (0..20)
        .flat_map(|i| {
            let x = 20 + i * 10;
            [format!("press 1 {x},30 0"), format!("release 1 {x},30 0"), format!("press 1 {x},50 0"), "release 1 200,150 0".to_string()]
        })
        .collect();
    assert_eq!(clicks, right);
    assert_eq!(desk.log("owner"), "", "nothing of the agent's went to the owner's window");

    // The owner types in one window while the agent types in the other.
    let person = desk.person();
    person.focus("owner");
    let typing = std::thread::spawn(move || {
        for letter in "the owner types this text without a stop and loses nothing of it".replace(' ', "").chars() {
            let key = person.key(letter);
            person.fake(KEY_PRESS_EVENT, key, 0, 0);
            std::thread::sleep(Duration::from_millis(15));
            person.fake(KEY_RELEASE_EVENT, key, 0, 0);
            std::thread::sleep(Duration::from_millis(15));
        }
    });
    let window = desk.window("\"agent\"");
    for _ in 0..4 {
        desk.done(json!({"do": "type", "text": "Agent_1;", "window": window}));
    }
    typing.join().unwrap();
    assert_eq!(desk.until("agent.text", |text| text.len() >= 32), "Agent_1;".repeat(4));
    let right = "theownertypesthistextwithoutastopandlosesnothingofit";
    assert_eq!(desk.until("owner.text", |text| text.len() >= right.len()), right);
}

#[test]
fn the_agent_waits_for_the_owner_and_stops_when_told() {
    let Some(mut desk) = desk() else { return };
    desk.logger("one", "400x230+50+60");
    desk.look("one");
    // The owner has just used the tool: the agent waits for a quiet second, and gets a new picture
    // then in place of its click.
    *desk.owner.used.lock().unwrap() = Some(Instant::now());
    let start = Instant::now();
    let text = desk.refused(json!({"do": "click", "x": 10, "y": 10}));
    assert!(text.contains("the owner has used the display") && text.contains("Nothing was sent") && text.contains("picture 2 "), "{text}");
    assert!(start.elapsed() > Duration::from_millis(900));
    desk.done(json!({"do": "click", "x": 10, "y": 10}));
    let told = desk.owner.told.lock().unwrap().clone();
    assert!(told.iter().any(|t| t == "waiting "), "{told:?}");
    // They begin at the very moment the agent does.
    for asked in 1..=2 {
        *desk.owner.used.lock().unwrap() = None;
        desk.owner.begins.store(asked, Ordering::SeqCst);
        desk.refused(json!({"do": "click", "x": 10, "y": 10}));
        desk.done(json!({"do": "move", "x": 10, "y": 10}));
    }
    desk.owner.begins.store(0, Ordering::SeqCst);

    desk.owner.paused.store(true, Ordering::SeqCst);
    for request in [json!({"do": "click", "x": 10, "y": 10}), json!({"do": "type", "text": "x"}), json!({"do": "run", "line": "touch no"})] {
        assert!(desk.refused(request).contains("멈춤 상태"));
        desk.look("one");
    }
    // Looking stays allowed, but not opening what the owner has minimised, nor under their hands.
    let small = "import tkinter as tk; r = tk.Tk(); r.title('small'); r.geometry('300x200+500+60'); r.after(1000, r.iconify); r.mainloop()";
    desk.start("/usr/bin/python3", &["-c", small], "small");
    let small = desk.window("small");
    moment(2000);
    // The page's part of it.
    let mut unmap = Command::new(&desk.workspace.xpra);
    unmap.args(["control", &format!("socket://{}", desk.workspace.xpra_socket.display()), "unmap", &small]).stdout(Stdio::null()).stderr(Stdio::null());
    desk.quiet(&mut unmap);
    assert!(unmap.status().unwrap().success());
    let list = desk.done(json!({"do": "windows"}));
    assert!(list.contains("minimised"), "{list}");
    let look = json!({"do": "look", "window": small});
    assert!(desk.refused(look.clone()).contains("멈춤 상태"));
    desk.owner.paused.store(false, Ordering::SeqCst);
    *desk.owner.used.lock().unwrap() = Some(Instant::now());
    let busy = desk.refused(look.clone());
    assert!(busy.contains("minimised"), "{busy}");
    assert!(desk.done(json!({"do": "windows"})).contains("minimised"));
    *desk.owner.used.lock().unwrap() = None;
    desk.done(look);
    assert!(!desk.done(json!({"do": "windows"})).contains("minimised"));
    desk.look("one");
    assert_eq!(desk.log("one").lines().count(), 2);

    // The owner's page went while they held a button: it is let go. Not when a page is there
    // again, whose button it may be.
    let person = desk.person();
    person.fake(BUTTON_PRESS_EVENT, 1, 0, 0);
    desk.running.as_ref().unwrap().page_left();
    std::thread::sleep(Duration::from_millis(800));
    assert_ne!(person.buttons(), 0);
    desk.owner.alone.store(true, Ordering::SeqCst);
    desk.running.as_ref().unwrap().page_left();
    let start = Instant::now();
    while person.buttons() != 0 {
        assert!(start.elapsed() < Duration::from_secs(20), "still held");
        std::thread::sleep(Duration::from_millis(20));
    }
    // An action lets go of it too: xpra may press what the page sent last after that.
    person.fake(BUTTON_PRESS_EVENT, 1, 0, 0);
    desk.done(json!({"do": "click", "x": 10, "y": 10}));
    desk.owner.alone.store(false, Ordering::SeqCst);

    // Paused, taken over or called off in the middle of a slow drag: the button is up first.
    let person = desk.person();
    // Ten stretches of more than half a second.
    let drag = json!({"do": "drag", "points": [20, 20, 300, 20, 20, 30, 300, 40, 20, 50, 300, 60, 20, 70, 300, 80, 20, 90, 300, 100, 300, 180], "slow": true, "mods": ["ctrl"]});
    let mut ways = desk.log("one").matches("release 1").count();
    for way in ["pause", "hands", "pointer", "client", "stop"] {
        desk.look("one");
        let stream = desk.send(drag.clone());
        let start = Instant::now();
        while person.buttons() == 0 {
            assert!(start.elapsed() < Duration::from_secs(10), "{way}: no drag");
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(desk.path("held").exists());
        std::thread::sleep(Duration::from_millis(100));
        match way {
            "pause" => desk.owner.paused.store(true, Ordering::SeqCst),
            "hands" => *desk.owner.used.lock().unwrap() = Some(Instant::now()),
            "pointer" => person.go(600, 600),
            "client" => stream.shutdown(std::net::Shutdown::Both).unwrap(),
            _ => desk.running = None,
        }
        let start = Instant::now();
        while person.buttons() != 0 || person.keys_down() {
            assert!(start.elapsed() < Duration::from_secs(5), "{way}: still held");
            std::thread::sleep(Duration::from_millis(1));
        }
        ways += 1;
        let log = desk.until("one", |log| log.matches("release 1").count() == ways);
        assert_eq!(log.matches("release 1").count(), ways, "{way}");
        assert!(!log.contains("release 1 300,180"), "{way}: the drag went on to its end");
        if way != "client" {
            let answer = read(&stream);
            assert!(answer["ok"] == false && answer["text"].as_str().unwrap().contains("the button is released"), "{way}: {answer}");
        }
        desk.owner.paused.store(false, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(200));
        assert!(!desk.path("held").exists(), "{way}");
    }
    desk.serve();
    desk.look("one");
    let text = desk.done(drag);
    assert!(text.contains("picture"), "{text}");
    let log = desk.until("one", |log| log.ends_with("release 1 300,180 4\n"));
    assert!(log.ends_with("release 1 300,180 4\n"));
    assert!(log.rsplit("press 1").next().unwrap().matches("motion").count() >= 12, "{log}");
}

/// Not a test of its own: the labdeck that the next one kills.
#[test]
fn helper_that_is_killed() {
    let Ok(given) = std::env::var("LABDECK_TEST_KILLED") else { return };
    let given: Value = serde_json::from_str(&given).unwrap();
    let text = |name: &str| given[name].as_str().unwrap().to_string();
    let folder = PathBuf::from(text("folder"));
    let _running = serve(
        Workspace {
            display: given["display"].as_u64().unwrap() as u32,
            xauthority: folder.join("xauthority"),
            xpra: text("xpra").into(),
            xpra_socket: folder.join("xpra.sock"),
            tmux: "tmux".into(),
            tmux_socket: Some("none".into()),
            pane: "%0".into(),
            folder,
        },
        Arc::new(Owner::default()),
    )
    .unwrap();
    std::thread::sleep(Duration::from_secs(60));
}

#[test]
fn a_labdeck_killed_in_a_drag_lets_go_when_it_is_back_and_nothing_is_done_twice() {
    let Some(mut desk) = desk() else { return };
    desk.logger("one", "400x230+50+60");
    desk.running = None;
    let given = json!({"display": desk.workspace.display, "folder": desk.folder.path(), "xpra": desk.workspace.xpra});
    let mut labdeck = Command::new(std::env::current_exe().unwrap());
    labdeck.args(["--exact", "helper_that_is_killed"]).env("LABDECK_TEST_KILLED", given.to_string()).stdout(Stdio::null());
    let mut labdeck = labdeck.spawn().unwrap();
    let tool = |args: &[&str]| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_labdeck"));
        command.arg("tool").args(args).env("LABDECK_WORKSPACE", desk.folder.path()).stdout(Stdio::piped()).stderr(Stdio::piped());
        command.spawn().unwrap()
    };
    // The command line waits for a labdeck that is on its way.
    let looked = tool(&["look"]).wait_with_output().unwrap();
    assert!(looked.status.success(), "{}", String::from_utf8_lossy(&looked.stderr));
    let person = desk.person();
    // What comes at once was asked for before the picture was seen.
    moment(1000);
    let drag = tool(&["drag", "--slow", "20", "20", "300", "20", "20", "30", "300", "40", "20", "50", "300", "60", "20", "70", "300", "80", "20", "100", "300", "180"]);
    let start = Instant::now();
    while person.buttons() == 0 {
        assert!(start.elapsed() < Duration::from_secs(20), "no drag");
        std::thread::sleep(Duration::from_millis(1));
    }
    std::thread::sleep(Duration::from_millis(100));
    labdeck.kill().unwrap();
    labdeck.wait().unwrap();
    let drag = drag.wait_with_output().unwrap();
    assert!(!drag.status.success() && String::from_utf8_lossy(&drag.stderr).contains("may have happened"), "{drag:?}");
    std::thread::sleep(Duration::from_millis(500));
    // The X server keeps the button down for its dead sender.
    assert_ne!(person.buttons(), 0);
    assert!(desk.path("held").exists());
    desk.serve();
    assert_eq!(person.buttons(), 0);
    assert!(!desk.path("held").exists());
    let log = desk.until("one", |log| log.contains("release"));
    assert!(log.contains("release") && !log.contains("release 1 300,180"), "{log}");
    assert_eq!(log.matches("press").count(), 1, "the drag was not sent again");
}

#[test]
fn text_of_any_language_is_typed_and_the_page_is_not_given_it() {
    let Some(mut desk) = desk() else { return };
    desk.logger("one", "400x230+50+60");
    let person = desk.person();
    desk.copied();
    let one = desk.window("\"one\"");
    desk.look("\"one\"");
    desk.done(json!({"do": "type", "text": "a~B{1} \"q\" ", "window": one}));
    desk.done(json!({"do": "type", "text": "한글 설계", "window": one}));
    assert_eq!(desk.until("one.text", |text| text.ends_with("설계")), "a~B{1} \"q\" 한글 설계");
    // Pasted again in the tool, it is the owner's.
    desk.done(json!({"do": "key", "key": "ctrl+v", "window": one}));
    assert!(desk.until("one.text", |text| text.ends_with("owner")).ends_with("한글 설계of the owner"));

    let long = "0123456789".repeat(300);
    for key in ["shift+home", "delete"] {
        desk.done(json!({"do": "key", "key": key, "window": one}));
    }
    desk.done(json!({"do": "type", "text": long, "window": one}));
    assert_eq!(desk.until("one.text", |text| text.len() >= 3000), long);

    // Capitals stay what they are while the owner has caps lock on.
    let caps = person.key(0xffe5u32);
    person.fake(KEY_PRESS_EVENT, caps, 0, 0);
    person.fake(KEY_RELEASE_EVENT, caps, 0, 0);
    for key in ["shift+home", "delete"] {
        desk.done(json!({"do": "key", "key": key, "window": one}));
    }
    desk.done(json!({"do": "type", "text": "aBc", "window": one}));
    assert_eq!(desk.until("one.text", |text| text.len() == 3), "aBc");

    let out = desk.path("xterm.out").display().to_string();
    desk.start("/usr/bin/xterm", &["-title", "xt", "-e", "sh", "-c", &format!("cat > {out}")], "xt");
    let xterm = desk.window("\"xt\"");
    desk.look("\"xt\"");
    desk.done(json!({"do": "type", "text": "단자 x", "window": xterm}));
    desk.done(json!({"do": "key", "key": "enter", "window": xterm}));
    assert_eq!(desk.until("xterm.out", |text| text.ends_with('\n')), "단자 x\n");
}

/// Hangul goes from the page to a program as a text on the clipboard and Ctrl+V 45 ms later. The
/// owner begins at every moment of the agent's own paste, in another window of the same program.
#[test]
fn an_agents_paste_never_comes_between_a_text_of_the_owners_and_its_paste() {
    let Some(mut desk) = desk() else { return };
    std::fs::write(desk.path("two.py"), TWO).unwrap();
    let (script, folder) = (desk.path("two.py").display().to_string(), desk.path("").display().to_string());
    desk.start("/usr/bin/python3", &[&script, &folder], "owners");
    let window = desk.window("\"agents\"");
    let (person, copied) = (desk.person(), Copied::on(desk.workspace.display, &desk.workspace.xauthority));
    let (control, v) = (person.key(0xffe3u32), person.key('v'));
    person.focus("owners");
    let (mut agents, mut owners) = (String::new(), String::new());
    let mut refused = 0;
    for round in 0..16u8 {
        desk.look("\"agents\"");
        desk.owner.told.lock().unwrap().clear();
        let stream = desk.send(json!({"do": "type", "text": format!("에{round};"), "window": window}));
        while desk.owner.told.lock().unwrap().is_empty() {
            std::thread::sleep(Duration::from_millis(1));
        }
        std::thread::sleep(Duration::from_millis(u64::from(round) * 8));
        // The relay notes it, then xpra has it.
        *desk.owner.used.lock().unwrap() = Some(Instant::now());
        std::thread::sleep(Duration::from_millis(3));
        copied.copy(&format!("주{round};"));
        std::thread::sleep(Duration::from_millis(45));
        for (event, key) in [(KEY_PRESS_EVENT, control), (KEY_PRESS_EVENT, v), (KEY_RELEASE_EVENT, v), (KEY_RELEASE_EVENT, control)] {
            person.fake(event, key, 0, 0);
        }
        // Sent before the owner began, or not at all.
        let answer = read(&stream);
        if answer["ok"] == true {
            agents += &format!("에{round};");
        } else {
            assert!(answer["text"].as_str().unwrap().contains("Nothing was sent"), "{answer}");
            refused += 1;
        }
        owners += &format!("주{round};");
        assert_eq!(desk.until("owners", |text| text == owners), owners, "{round}");
        moment(1000);
        assert_eq!(desk.until("agents", |text| text == agents), agents, "{round}");
    }
    assert!(refused > 0);
}

/// What an agent pastes is for its program. Whoever else asks gets what the owner copied.
#[test]
fn only_the_agents_program_gets_the_agents_text() {
    let Some(mut desk) = desk() else { return };
    std::fs::write(desk.path("two.py"), TWO).unwrap();
    let (script, folder) = (desk.path("two.py").display().to_string(), desk.path("").display().to_string());
    desk.start("/usr/bin/python3", &[&script, &folder], "owners");
    let window = desk.window("\"agents\"");
    let (other, copied) = (desk.person(), Copied::on(desk.workspace.display, &desk.workspace.xauthority));
    copied.copy("mine");
    let stop = Arc::new(AtomicBool::new(false));
    let ended = stop.clone();
    let asking = std::thread::spawn(move || {
        let mut got = Vec::new();
        while !ended.load(Ordering::SeqCst) {
            got.extend(other.clipboard());
        }
        got
    });
    desk.look("\"agents\"");
    for _ in 0..3 {
        desk.done(json!({"do": "type", "text": "에이전트", "window": window}));
    }
    stop.store(true, Ordering::SeqCst);
    let got = asking.join().unwrap();
    assert!(got.len() > 10 && got.iter().all(|text| text == "mine"), "{got:?}");
    assert_eq!(desk.until("agents", |text| text == "에이전트".repeat(3)), "에이전트".repeat(3));
}

fn python_with_qt() -> Option<&'static str> {
    let works = |python: &&str| Command::new(python).args(["-c", "import PyQt5.QtWidgets"]).stderr(Stdio::null()).status().is_ok_and(|s| s.success());
    ["/usr/bin/python3", "/opt/anaconda3/bin/python3"].into_iter().find(works)
}

#[test]
fn a_dialog_in_the_way_and_a_program_that_hangs_are_told() {
    let Some(python) = python_with_qt() else {
        eprintln!("skipped: no python3 with PyQt5");
        return;
    };
    let Some(mut desk) = desk() else { return };
    std::fs::write(desk.path("qt.py"), QT).unwrap();
    let (script, out) = (desk.path("qt.py").display().to_string(), desk.path("qt").display().to_string());
    desk.start(python, &[&script, &out], "qtmain");
    desk.look("qtmain");
    let text = desk.done(json!({"do": "click", "x": 200, "y": 136}));
    assert!(text.contains("new window") && text.contains("blocks the others"), "{text}");
    // A click beside the dialog is not taken by the program, and says why.
    let main = place(&text, "\"qtmain\"");
    let text = desk.done(json!({"do": "click", "x": main.0 + 5, "y": main.1 + 5}));
    assert!(text.contains("nothing changed") && text.contains("a dialog is open"), "{text}");
    let text = desk.refused(json!({"do": "key", "key": "escape"}));
    assert!(text.contains("a dialog is open") && text.contains("Nothing was sent"), "{text}");
    let text = desk.done(json!({"do": "key", "key": "escape", "window": desk.window("really?")}));
    assert!(text.contains("closed:") && text.contains("really?"), "{text}");
    // The button has the keyboard: it takes no text, and that is told. The owner's copy stays.
    desk.copied();
    desk.look("qtmain");
    let main = desk.window("qtmain");
    assert!(desk.refused(json!({"do": "type", "text": "한 줄", "window": main})).contains("did not take"));
    desk.done(json!({"do": "click", "x": 200, "y": 64}));
    desk.done(json!({"do": "key", "key": "ctrl+v"}));
    assert_eq!(desk.until("qt", |text| !text.is_empty()), "of the owner");
    desk.done(json!({"do": "key", "key": "ctrl+a"}));
    desk.done(json!({"do": "type", "text": "한 줄"}));
    desk.until("qt", |text| text.starts_with("한"));
    assert_eq!(desk.until("qt", |text| !text.is_empty()), "한 줄");

    let pid = desk.programs[0].id() as i32;
    // SAFETY: a process this test started.
    unsafe { libc::kill(pid, libc::SIGSTOP) };
    let (busy, shown) = (desk.refused(json!({"do": "type", "text": "x"})), desk.done(json!({"do": "look"})));
    let key = desk.done(json!({"do": "key", "key": "escape", "window": main}));
    unsafe { libc::kill(pid, libc::SIGCONT) };
    assert!(busy.contains("busy") && busy.contains("Nothing was sent"), "{busy}");
    assert!(shown.contains("qtmain"));
    assert!(key.contains("has not answered yet"), "{key}");
    desk.done(json!({"do": "wait"}));
    assert_eq!(desk.log("qt"), "한 줄");
}

#[test]
fn the_display_may_go_and_come_back() {
    let Some(mut desk) = desk() else { return };
    desk.logger("one", "400x230+50+60");
    desk.look("one");
    desk.stop_display();
    let text = desk.refused(json!({"do": "click", "x": 10, "y": 10}));
    assert!(text.contains("does not answer"), "{text}");
    // The terminal works on.
    assert!(desk.done(json!({"do": "run", "line": "echo still $((40+2))"})).contains("still 42"));
    desk.cookie = rand::random();
    desk.start_display();
    desk.logger("new", "400x230+50+60");
    desk.look("new");
    desk.done(json!({"do": "click", "x": 10, "y": 10}));
    assert!(desk.until("new", |log| log.contains("release")).contains("press 1 10,10"));
}

#[test]
fn lines_for_the_prompt() {
    let Some(mut desk) = desk() else { return };
    let pane = desk.workspace.pane.clone();
    let run = |line: &str| desk.done(json!({"do": "run", "line": line}));
    assert_eq!(run("echo 'one  two'; echo 한글"), "one  two\n한글\n[2 lines]");
    assert_eq!(run("printf 'no end of line'"), "no end of line\n[1 lines]");
    assert_eq!(run("true"), "[0 lines]");
    assert!(run("sleep 1.5; echo slept").starts_with("slept"));
    // Longer than the screen, and longer than the terminal's history.
    let text = run("seq 3000");
    assert!(text.starts_with("1\n2\n") && text.contains("... 2965 lines left out ...\n2981\n") && text.contains("[3000 lines, all in "), "{text}");
    let text = run("seq 200000");
    let file = text.rsplit("all in ").next().unwrap().trim_end_matches(']');
    let all = std::fs::read_to_string(file).unwrap();
    assert_eq!((all.lines().count(), all.lines().next(), all.lines().last()), (200000, Some("1"), Some("200000")));
    // With the prompt, exactly as wide as the terminal.
    let prompt = desk.tmux.screen(&pane).trim_end().lines().last().unwrap().len() + 1;
    assert_eq!(run(&format!("cd /usr{}", "/".repeat(100 - prompt - 7))), "[0 lines]");
    assert_eq!(run("echo next"), "next\n[1 lines]");
    // Another folder, another prompt.
    assert_eq!(run("cd /usr/lib"), "[0 lines]");
    assert_eq!(run("pwd"), "/usr/lib\n[1 lines]");

    // The owner has typed half a line: it stays, and nothing is added.
    desk.tmux.run(&["send-keys", "-t", &pane, "rm -r half"]);
    std::thread::sleep(Duration::from_millis(300));
    for request in [json!({"do": "run", "line": "echo no"}), json!({"do": "answer", "text": "y"})] {
        let text = desk.refused(request);
        assert!(text.contains("rm -r half") && text.contains("Nothing was sent"), "{text}");
    }
    assert!(desk.tmux.screen(&pane).trim_end().ends_with("rm -r half"));
    desk.tmux.run(&["send-keys", "-t", &pane, "C-u"]);
    std::thread::sleep(Duration::from_millis(300));

    // A program's own prompt, a question, and one that reads nothing.
    let text = run("python3 -q");
    assert_eq!(text, "[0 lines]");
    assert_eq!(run("for i in range(2):\n  print(i)\n"), "0\n1\n[2 lines]");
    let text = run("name = input('your name? ')");
    assert!(text.contains("waits for something: \"your name?\""), "{text}");
    assert!(desk.refused(json!({"do": "run", "line": "1"})).contains("answer"));
    desk.done(json!({"do": "answer", "text": "김"}));
    assert!(run("print(name * 2)").starts_with("김김"));
    let text = desk.done(json!({"do": "run", "line": "import time; time.sleep(3); print('up')", "no_wait": true}));
    assert!(text.contains("sent"));
    assert!(desk.refused(json!({"do": "run", "line": "1"})).contains("Nothing was sent"));
    assert!(desk.done(json!({"do": "shell"})).contains("does not read"));
    assert!(desk.done(json!({"do": "wait", "text": "^up$"})).contains("up"));
    assert_eq!(desk.done(json!({"do": "wait"})), "up\n[1 lines]");
    run("exit()");
    // The owner scrolls back meanwhile.
    desk.tmux.run(&["copy-mode", "-t", &pane]);
    assert_eq!(run("echo scrolled"), "scrolled\n[1 lines]");
    desk.tmux.run(&["send-keys", "-t", &pane, "-X", "cancel"]);

    *desk.owner.typed.lock().unwrap() = Some(Instant::now());
    let start = Instant::now();
    let text = desk.refused(json!({"do": "run", "line": "true"}));
    assert!(text.contains("the owner has typed") && text.contains("[the prompt waits]"), "{text}");
    assert!(start.elapsed() > Duration::from_millis(900));
    run("true");
    assert!(desk.refused(json!({"do": "wait", "text": "("})).contains("not a pattern"));

    // With its terminal closed, no other pane is used.
    let before = desk.tmux.screen(&pane);
    desk.workspace.pane = String::new();
    desk.serve();
    assert!(desk.refused(json!({"do": "run", "line": "echo astray"})).contains("closed"));
    assert_eq!(desk.tmux.screen(&pane), before);
}

#[test]
fn a_long_output_is_whole_after_labdeck_was_started_again_while_a_line_ran() {
    let Some(mut desk) = desk() else { return };
    let raw = |desk: &Desk| std::fs::read_dir(desk.path("output")).unwrap().flatten().filter(|file| file.path().extension().is_some_and(|kind| kind == "raw")).count();
    let long = |desk: &Desk| {
        std::thread::sleep(Duration::from_millis(1500));
        desk.done(json!({"do": "shell"}));
        let text = desk.done(json!({"do": "run", "line": "seq 5000"}));
        assert!(text.starts_with("1\n2\n") && text.contains("[5000 lines, all in "), "{text}");
        assert_eq!(raw(desk), 0, "the terminal is written down no longer");
    };
    desk.done(json!({"do": "run", "line": "sleep 1", "no_wait": true}));
    desk.serve();
    long(&desk);
    // Killed, labdeck leaves the terminal being written down.
    let left = desk.path("output/7.raw");
    std::fs::write(&left, "").unwrap();
    desk.tmux.run(&["pipe-pane", "-t", &desk.workspace.pane, &format!("exec cat >> '{}'", left.display())]);
    desk.serve();
    long(&desk);
}

#[test]
fn text_that_is_in_most_lines_of_a_long_output_is_found() {
    let Some(desk) = desk() else { return };
    desk.done(json!({"do": "run", "line": "seq 200000; sleep 4", "no_wait": true}));
    std::thread::sleep(Duration::from_secs(2));
    let stream = desk.send(json!({"do": "wait", "text": "[0-9]", "seconds": 5}));
    stream.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    let mut line = String::new();
    BufReader::new(&stream).read_line(&mut line).expect("an answer");
    assert!(line.contains("found: 200000"), "{line}");
}

#[test]
fn a_line_break_of_two_characters_is_one_enter() {
    let Some(mut desk) = desk() else { return };
    let script = "import tkinter as tk, sys\nr = tk.Tk(); r.title('enters'); t = tk.Text(r, insertofftime=0); t.pack(); t.focus_set()\nt.bind('<KeyRelease>', lambda e: open(sys.argv[1] + '/written', 'w').write(t.get('1.0', 'end-1c')))\nr.mainloop()\n";
    desk.script("/usr/bin/python3", script, "enters");
    desk.look("enters");
    let window = desk.window("enters");
    desk.done(json!({"do": "type", "text": "one\r\ntwo", "window": window}));
    assert_eq!(desk.until("written", |text| text.ends_with("two")), "one\ntwo");
}

#[test]
fn a_call_that_is_called_off_while_labdeck_is_away_is_not_sent_later() {
    let folder = tempfile::tempdir().unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_labdeck"));
    command.args(["tool", "mcp"]).env("LABDECK_WORKSPACE", folder.path()).stdin(Stdio::piped()).stdout(Stdio::piped());
    let mut server = command.spawn().unwrap();
    let mut to = server.stdin.take().unwrap();
    let mut from = BufReader::new(server.stdout.take().unwrap());
    let mut say = |message: Value| to.write_all(format!("{message}\n").as_bytes()).unwrap();
    say(json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "click", "arguments": {"x": 1, "y": 1}}}));
    std::thread::sleep(Duration::from_millis(500));
    say(json!({"jsonrpc": "2.0", "method": "notifications/cancelled", "params": {"requestId": 1}}));
    std::thread::sleep(Duration::from_millis(100));
    let back = std::os::unix::net::UnixListener::bind(Workspace::socket(folder.path())).unwrap();
    let sent = std::thread::spawn(move || {
        let mut line = String::new();
        BufReader::new(back.accept().unwrap().0).read_line(&mut line).unwrap();
        line
    });
    let mut line = String::new();
    from.read_line(&mut line).unwrap();
    // Whatever was being waited for is let go.
    let _ = UnixStream::connect(Workspace::socket(folder.path()));
    drop(to);
    server.wait().unwrap();
    assert_eq!(sent.join().unwrap(), "", "{line}");
}

#[test]
fn the_mcp_server_gives_pictures_and_ends_a_call_that_is_called_off() {
    let Some(mut desk) = desk() else { return };
    desk.logger("one", "400x230+50+60");
    let mut command = Command::new(env!("CARGO_BIN_EXE_labdeck"));
    command.args(["tool", "mcp"]).env("LABDECK_WORKSPACE", desk.folder.path()).stdin(Stdio::piped()).stdout(Stdio::piped());
    let mut server = command.spawn().unwrap();
    let mut to = server.stdin.take().unwrap();
    let mut from = BufReader::new(server.stdout.take().unwrap());
    let mut say = |message: Value| to.write_all(format!("{message}\n").as_bytes()).unwrap();
    let mut hear = || {
        let mut line = String::new();
        from.read_line(&mut line).unwrap();
        serde_json::from_str::<Value>(&line).unwrap()
    };
    say(json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "t", "version": "1"}}}));
    let hello = hear();
    assert_eq!(hello["result"]["protocolVersion"], "2025-06-18");
    say(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
    let call = |id: u32, name: &str, arguments: Value| json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": {"name": name, "arguments": arguments}});
    say(call(2, "look", json!({})));
    let look = hear();
    assert_eq!((&look["id"], &look["result"]["isError"]), (&json!(2), &json!(false)));
    let image = &look["result"]["content"][1];
    assert!(image["mimeType"] == "image/png" && image["data"].as_str().unwrap().starts_with("iVBOR"));
    say(call(3, "click", json!({"x": 5000, "y": 5})));
    assert_eq!(hear()["result"]["isError"], true);
    say(call(4, "nothing", json!({})));
    assert!(hear()["result"]["content"][0]["text"].as_str().unwrap().contains("not understood"));
    // A long wait does not keep the next call waiting, and ends when it is called off.
    say(call(5, "wait", json!({"window": "never", "seconds": 100})));
    std::thread::sleep(Duration::from_millis(500));
    say(call(6, "windows", json!({})));
    assert_eq!(hear()["id"], 6);
    say(json!({"jsonrpc": "2.0", "method": "notifications/cancelled", "params": {"requestId": 5}}));
    assert_eq!(hear()["id"], 5);
    drop(to);
    assert!(server.wait().unwrap().success());
}

/// Two fields, and a button that becomes another one. Argument: the folder for what comes of it.
const FORM: &str = r#"
import tkinter as tk, sys
r = tk.Tk(); r.title('form'); r.geometry('400x230+50+60')
def entry(name, y):
    v = tk.StringVar(); e = tk.Entry(r, textvariable=v, width=40, insertofftime=0); e.place(x=10, y=y, height=30)
    v.trace_add('write', lambda *a: open(f'{sys.argv[1]}/{name}', 'w').write(v.get()))
entry('first', 10); entry('second', 60)
def say(t): open(f'{sys.argv[1]}/pressed', 'a').write(t + '\n')
b = tk.Button(r, text='Zoom', command=lambda: say('Zoom')); b.place(x=10, y=150, width=100, height=40)
def page():
    b.configure(text='Delete', command=lambda: say('Delete'))
tk.Button(r, text='page', command=page).place(x=200, y=150, width=100, height=40)
m = tk.Menu(r, tearoff=0); m.add_command(label='Save over', underline=0, command=lambda: say('Save over'))
r.bind('<Button-3>', lambda v: m.tk_popup(v.x_root, v.y_root))
r.bind('<F5>', lambda v: r.after(1500, page))
r.mainloop()
"#;

/// Asks to overwrite a file once `now` is there, with Yes as the button that Enter presses.
const QUESTION: &str = r#"
import sys, os
from PyQt5.QtWidgets import *
from PyQt5.QtCore import QTimer
a = QApplication([]); w = QWidget(); w.setWindowTitle('design'); w.resize(400, 200); e = QLineEdit(w)
def ask():
    if not os.path.exists(sys.argv[1] + '/now'): return QTimer.singleShot(50, ask)
    r = QMessageBox.question(w, 'Overwrite chip.gds?', 'Overwrite?', QMessageBox.Yes | QMessageBox.No, QMessageBox.Yes)
    open(sys.argv[1] + '/said', 'w').write('Yes' if r == QMessageBox.Yes else 'No')
ask(); w.show(); a.exec_()
"#;

const QT_TWO: &str = r#"
import sys
from PyQt5.QtWidgets import *
a = QApplication([]); keep = []
for name, y in (('agents', 60), ('owners', 300)):
    w = QWidget(); w.setWindowTitle(name); w.setGeometry(50, y, 400, 60); e = QLineEdit(w); e.setGeometry(0, 0, 400, 30)
    e.textChanged.connect(lambda t, name=name: open(f'{sys.argv[1]}/{name}', 'w').write(t)); w.show(); keep.append((w, e))
a.exec_()
"#;

impl Desk {
    /// Starts one of the scripts above, which gets the test's folder as its argument.
    fn script(&mut self, python: &str, text: &str, title: &str) {
        std::fs::write(self.path("script.py"), text).unwrap();
        let (script, folder) = (self.path("script.py").display().to_string(), self.folder.path().display().to_string());
        self.start(python, &[&script, &folder], title);
    }

    fn shell(&self, name: &str) -> String {
        self.tmux.run(&["new-window", "-d", "-P", "-F", "#{pane_id}", "-n", name, "-e", "PS1=me:\\w$ ", "/bin/bash --norc --noprofile"])
    }
}

fn moment(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}

#[test]
fn a_key_never_goes_to_a_dialog_that_was_not_in_the_picture() {
    let Some(python) = python_with_qt() else { return eprintln!("skipped: no python3 with PyQt5") };
    let Some(mut desk) = desk() else { return };
    desk.script(python, QUESTION, "design");
    desk.look("design");
    desk.done(json!({"do": "click", "x": 50, "y": 15}));
    std::fs::write(desk.path("now"), "").unwrap();
    let start = Instant::now();
    while !desk.done(json!({"do": "windows"})).contains("Overwrite") {
        assert!(start.elapsed() < Duration::from_secs(20));
    }
    let text = desk.refused(json!({"do": "key", "key": "enter"}));
    assert!(text.contains("Nothing was sent") && text.contains("Overwrite chip.gds?") && text.contains("picture "), "{text}");
    moment(500);
    assert_eq!(desk.log("said"), "");
    // Now it is in the picture, and still not guessed to be meant.
    let text = desk.refused(json!({"do": "key", "key": "enter"}));
    assert!(text.contains("which window is meant"), "{text}");
    let dialog = desk.window("Overwrite");
    desk.done(json!({"do": "key", "key": "escape", "window": dialog}));
    assert_eq!(desk.until("said", |said| !said.is_empty()), "No");
}

#[test]
fn after_the_owners_hands_the_agent_looks_again() {
    let Some(mut desk) = desk() else { return };
    desk.script("/usr/bin/python3", FORM, "form");
    let person = desk.person();
    let (x, y) = person.at("form");
    desk.look("form");
    desk.done(json!({"do": "click", "x": 100, "y": 25}));
    // The owner goes on in the other field.
    *desk.owner.used.lock().unwrap() = Some(Instant::now());
    person.click(x + 100, y + 75, 1);
    moment(100);
    person.types("own");
    let text = desk.refused(json!({"do": "type", "text": "AGENT"}));
    assert!(text.contains("the owner") && text.contains("Nothing was sent") && text.contains("picture "), "{text}");
    // Asked for again without a click, it would still go to the owner's field.
    let text = desk.refused(json!({"do": "type", "text": "AGENT"}));
    assert!(text.contains("click into a window first"), "{text}");
    desk.done(json!({"do": "click", "x": 100, "y": 25}));
    desk.done(json!({"do": "type", "text": "AGENT"}));
    assert_eq!(desk.until("first", |text| text == "AGENT"), "AGENT");
    assert_eq!(desk.log("second"), "own");

    // A click that waits while the owner makes another button of the one that was meant.
    *desk.owner.used.lock().unwrap() = Some(Instant::now());
    let stream = desk.send(json!({"do": "click", "x": 60, "y": 170}));
    moment(100);
    person.click(x + 250, y + 170, 1);
    assert_eq!(read(&stream)["ok"], false);
    moment(300);
    assert_eq!(desk.log("pressed"), "");
}

/// A button that becomes another one by itself is no other window, and nobody's hand.
#[test]
fn a_click_is_not_sent_when_the_place_itself_changed() {
    let Some(mut desk) = desk() else { return };
    desk.script("/usr/bin/python3", FORM, "form");
    desk.look("form");
    desk.done(json!({"do": "click", "x": 100, "y": 25}));
    desk.done(json!({"do": "key", "key": "f5"}));
    moment(2500);
    let text = desk.refused(json!({"do": "click", "x": 60, "y": 170}));
    assert!(text.contains("changed") && text.contains("Nothing was sent"), "{text}");
    assert_eq!(desk.log("pressed"), "");
    desk.done(json!({"do": "click", "x": 60, "y": 170}));
    assert_eq!(desk.until("pressed", |text| !text.is_empty()), "Delete\n");
}

#[test]
fn text_goes_to_the_window_that_was_clicked() {
    for (python, script) in [(Some("/usr/bin/python3"), TWO), (python_with_qt(), QT_TWO)] {
        let Some(python) = python else { return eprintln!("skipped: no python3 with PyQt5") };
        for focus in ["owners", "another"] {
            let Some(mut desk) = desk() else { return };
            desk.script(python, script, "owners");
            desk.window("\"agents\"");
            desk.logger("another", "300x230+900+60");
            let person = desk.person();
            person.place("agents", 50, 60);
            person.place("owners", 50, 300);
            person.raise("owners");
            person.focus(focus);
            moment(300);
            let (x, y) = place(&desk.look("agents"), "\"agents\"");
            desk.done(json!({"do": "click", "x": x + 60, "y": y + 10}));
            let text = desk.done(json!({"do": "type", "text": "AGENT"}));
            assert!(text.contains(&format!("sent to {} \"agents\"", desk.window("\"agents\""))), "{text}");
            assert_eq!(desk.until("agents", |text| text == "AGENT"), "AGENT", "{python}, the keyboard in {focus}");
            assert_eq!((desk.log("owners"), desk.log("another.text")), Default::default(), "{python}, the keyboard in {focus}");
        }
    }
}

#[test]
fn nothing_is_sent_while_somebody_holds_the_keyboard() {
    let Some(mut desk) = desk() else { return };
    desk.script("/usr/bin/python3", FORM, "form");
    let person = desk.person();
    let (x, y) = person.at("form");
    let form = desk.window("\"form\"");
    desk.look("form");
    desk.done(json!({"do": "click", "x": 100, "y": 25}));
    // A menu of the program's own that came since: its letters are commands.
    person.click(x + 350, y + 210, 3);
    let start = Instant::now();
    while !desk.done(json!({"do": "windows"})).contains("  menu  ") {
        assert!(start.elapsed() < Duration::from_secs(20));
    }
    let text = desk.refused(json!({"do": "type", "text": "s", "window": form}));
    assert!(text.contains("Nothing was sent") && text.contains("  menu  "), "{text}");
    moment(300);
    assert_eq!((desk.log("pressed"), desk.log("first")), Default::default());
    // The agent has seen it now, and may use it.
    desk.done(json!({"do": "key", "key": "s", "window": form}));
    assert_eq!(desk.until("pressed", |text| !text.is_empty()), "Save over\n");

    let askpass = "/usr/lib/ssh/x11-ssh-askpass";
    if !Path::new(askpass).is_file() {
        return eprintln!("skipped: no {askpass}");
    }
    let mut command = Command::new(askpass);
    command.arg("Passphrase for the owner's key").stdin(Stdio::null()).stdout(std::fs::File::create(desk.path("asked")).unwrap()).stderr(Stdio::null());
    desk.quiet(&mut command);
    command.env("DISPLAY", format!(":{}", desk.workspace.display));
    desk.programs.push(command.spawn().unwrap());
    moment(3000);
    desk.look("form");
    for request in [json!({"do": "type", "text": "agent\n", "window": form}), json!({"do": "click", "x": 100, "y": 25})] {
        let text = desk.refused(request);
        assert!(text.contains("holds the keyboard") && text.contains("Nothing was sent"), "{text}");
    }
    assert!(matches!(desk.programs.last_mut().unwrap().try_wait(), Ok(None)), "the passphrase was given");
    assert_eq!((desk.log("asked"), desk.log("first")), Default::default());
}

#[test]
fn lines_of_two_workspaces_go_to_their_own_terminals() {
    let Some(desk) = desk() else { return };
    let other = tempfile::tempdir().unwrap();
    let second = Workspace { folder: other.path().to_path_buf(), pane: desk.shell("second"), ..desk.workspace.clone() };
    let _running = serve(second.clone(), Arc::<Owner>::default()).unwrap();
    moment(1000);
    let lines = |folder: PathBuf, name: &'static str| {
        std::thread::spawn(move || {
            for i in 0..60 {
                let mut stream = UnixStream::connect(Workspace::socket(&folder)).unwrap();
                stream.write_all(format!("{}\n", json!({"do": "run", "line": format!("echo from_{name}_{i}")})).as_bytes()).unwrap();
                assert_eq!(read(&stream)["text"], format!("from_{name}_{i}\n[1 lines]"));
            }
        })
    };
    let both = [lines(desk.folder.path().into(), "A"), lines(other.path().into(), "B")];
    let ended = both.map(|lines| lines.join().is_ok());
    let all = |pane: &str| desk.tmux.run(&["capture-pane", "-p", "-J", "-S", "-", "-t", pane]);
    assert!(!all(&desk.workspace.pane).contains("from_B") && !all(&second.pane).contains("from_A"));
    assert_eq!(ended, [true, true]);
    assert_eq!(desk.tmux.run(&["list-buffers"]), "");
}

#[test]
fn no_line_starts_after_the_pause() {
    let Some(mut desk) = desk() else { return };
    // Writes down when each line has gone to the terminal.
    let (tmux, sent) = (desk.path("tmux"), desk.path("sent"));
    let script = format!("#!/bin/sh\n{} \"$@\"; said=$?\ncase \"$*\" in *if-shell*) date +%s%N >> {} ;; esac\nexit $said\n", desk.workspace.tmux.display(), sent.display());
    std::fs::write(&tmux, script).unwrap();
    std::fs::set_permissions(&tmux, std::fs::Permissions::from_mode(0o755)).unwrap();
    desk.workspace.tmux = tmux;
    desk.serve();
    let start = Instant::now();
    desk.done(json!({"do": "run", "line": "true"}));
    let once = start.elapsed();
    let mut late = Vec::new();
    for round in 0..40u32 {
        desk.done(json!({"do": "shell"}));
        desk.owner.told.lock().unwrap().clear();
        let before = desk.log("sent").lines().count();
        let stream = desk.send(json!({"do": "run", "line": "true"}));
        while desk.owner.told.lock().unwrap().is_empty() {
            std::thread::yield_now();
        }
        std::thread::sleep(once * round / 30);
        desk.owner.pause(true);
        let paused = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        read(&stream);
        if desk.log("sent").lines().skip(before).any(|at| at.parse::<u128>().unwrap() > paused) {
            late.push(round);
        }
        desk.owner.pause(false);
    }
    assert_eq!(late, [] as [u32; 0], "sent after the pause");
    let sent = desk.log("sent").lines().count() - 1;
    assert!(0 < sent && sent < 40, "{sent} of 40 were sent: the pause never came in between");
    assert_eq!(desk.tmux.run(&["list-buffers"]), "");
}

#[test]
fn nothing_is_added_to_what_the_owner_has_begun_in_the_terminal() {
    let Some(desk) = desk() else { return };
    let pane = desk.workspace.pane.clone();
    let keys = |keys: &[&str]| {
        desk.tmux.run(&[&["send-keys", "-t", &pane], keys].concat());
        moment(700);
    };
    let neither = |why: &str| {
        for request in [json!({"do": "run", "line": "echo agent"}), json!({"do": "answer", "text": "agent"})] {
            let text = desk.refused(request);
            assert!(text.contains(why) && text.contains("Nothing was sent"), "{text}");
        }
    };
    // A password, half typed: nothing of it is seen.
    let out = desk.path("password").display().to_string();
    keys(&[&format!("python3 -c \"import getpass; open('{out}','w').write(getpass.getpass())\""), "Enter"]);
    desk.done(json!({"do": "wait", "text": "Password:"}));
    keys(&["half-of-it"]);
    neither("does not show what is typed");
    keys(&["Enter"]);
    assert_eq!(desk.until("password", |text| !text.is_empty()), "half-of-it");
    // A line longer than the terminal is wide, whose last row looks like a prompt.
    keys(&["-l", &format!("echo {} >", "x".repeat(110))]);
    neither("not");
    keys(&["C-c"]);
    // The rest of a statement.
    for unfinished in ["quote> ", "cmdand dquote> ", "    -> ", "db(# ", "db-# ", "   ...> ", "> "] {
        keys(&["-l", &format!("PS2='{unfinished}'")]);
        keys(&["Enter"]);
        keys(&["echo 'the owner writes", "Enter"]);
        neither("not");
        keys(&["C-c"]);
    }
    assert!(!desk.tmux.run(&["capture-pane", "-p", "-J", "-S", "-", "-t", &pane]).contains("agent"));
    assert_eq!(desk.done(json!({"do": "run", "line": "echo free"})), "free\n[1 lines]");
}

#[test]
fn what_the_owner_marked_and_copied_is_there_after_a_paste() {
    let Some(mut desk) = desk() else { return };
    let out = desk.path("xterm.out").display().to_string();
    desk.start("/usr/bin/xterm", &["-title", "xt", "-e", "sh", "-c", &format!("cat > {out}")], "xt");
    desk.copied();
    desk.start("/usr/bin/python3", &["-c", "import tkinter as tk; r = tk.Tk(); r.title('marked'); e = tk.Entry(r); e.insert(0, 'marked by the owner'); e.pack(); e.selection_range(0, 'end'); r.mainloop()"], "marked");
    let person = desk.person();
    let has = |name: &str| person.selection(name).unwrap_or_default();
    let xterm = desk.window("\"xt\"");
    let paste = |text: &str| {
        desk.look("xt");
        desk.done(json!({"do": "type", "text": text, "window": xterm}));
        moment(300);
    };
    paste("단자");
    assert_eq!((has("PRIMARY"), has("CLIPBOARD")), ("marked by the owner".to_string(), "of the owner".to_string()));
    // Copied anew: that is there, and what was marked still is.
    let copied = Copied::on(desk.workspace.display, &desk.workspace.xauthority);
    copied.copy("copied again");
    moment(300);
    assert_eq!((has("PRIMARY"), has("CLIPBOARD")), ("marked by the owner".to_string(), "copied again".to_string()));
    paste("둘");
    assert_eq!((has("PRIMARY"), has("CLIPBOARD")), ("marked by the owner".to_string(), "copied again".to_string()));

    // The program that has the owner's copy does not answer: it would be lost.
    desk.copied();
    let pid = desk.programs.last().unwrap().id() as i32;
    while has("CLIPBOARD") != "of the owner" {
        moment(100);
    }
    desk.look("xt");
    // SAFETY: a process this test started.
    unsafe { libc::kill(pid, libc::SIGSTOP) };
    let text = desk.refused(json!({"do": "type", "text": "셋", "window": xterm}));
    unsafe { libc::kill(pid, libc::SIGCONT) };
    assert!(text.contains("copied") && text.contains("Nothing was sent"), "{text}");
    assert_eq!(has("CLIPBOARD"), "of the owner");
}

#[test]
fn a_windows_number_of_an_xpra_before_means_nothing() {
    let Some(mut desk) = desk() else { return };
    for (title, place) in [("one", "300x230+50+60"), ("two", "300x230+400+60"), ("three", "300x230+800+60")] {
        desk.logger(title, place);
    }
    desk.look("two");
    let two = desk.window("\"two\"");
    let shown = desk.shown.lock().unwrap().clone();
    desk.programs[0].kill().unwrap();
    desk.programs[0].wait().unwrap();
    moment(500);
    // xpra dies, and a new one takes the X server.
    let (mut child, xvfb) = desk.xpra.take().unwrap();
    child.kill().unwrap();
    child.wait().unwrap();
    let _ = std::fs::remove_file(&desk.workspace.xpra_socket);
    let mut args = labdeck::xpra::build_xpra_args(6, &format!(":{}", desk.workspace.display), &desk.workspace.xpra_socket, &desk.path("x"), Path::new("/usr/share/xpra/www"), &desk.workspace.xauthority);
    args.push("--use-display=yes".into());
    let mut command = Command::new(&desk.workspace.xpra);
    command.args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    desk.quiet(&mut command);
    desk.xpra = Some((command.spawn().unwrap(), xvfb));
    let start = Instant::now();
    while UnixStream::connect(&desk.workspace.xpra_socket).is_err() {
        assert!(start.elapsed() < Duration::from_secs(60), "xpra did not come back");
        moment(50);
    }
    moment(2000);
    let text = desk.refused(json!({"do": "type", "text": "AGENT", "window": two, "shown": shown}));
    assert!(text.contains("no longer as in picture"), "{text}");
    desk.look("two");
    desk.done(json!({"do": "move", "x": 5, "y": 5}));
    assert_eq!((desk.log("two.text"), desk.log("three.text"), desk.log("two")), Default::default());
}

/// `labdeck tool mcp`, as an agent has it.
struct Mcp {
    server: Child,
    from: BufReader<std::process::ChildStdout>,
    asked: u32,
}

impl Mcp {
    fn of(desk: &Desk) -> Mcp {
        let mut command = Command::new(env!("CARGO_BIN_EXE_labdeck"));
        command.args(["tool", "mcp"]).env("LABDECK_WORKSPACE", desk.folder.path()).stdin(Stdio::piped()).stdout(Stdio::piped());
        let mut server = command.spawn().unwrap();
        let from = BufReader::new(server.stdout.take().unwrap());
        Mcp { server, from, asked: 0 }
    }

    fn say(&mut self, name: &str, arguments: Value) {
        self.asked += 1;
        let message = json!({"jsonrpc": "2.0", "id": self.asked, "method": "tools/call", "params": {"name": name, "arguments": arguments}});
        self.server.stdin.as_mut().unwrap().write_all(format!("{message}\n").as_bytes()).unwrap();
    }

    fn hear(&mut self) -> (bool, String) {
        let mut line = String::new();
        self.from.read_line(&mut line).unwrap();
        let answer: Value = serde_json::from_str(&line).unwrap();
        (answer["result"]["isError"] == false, answer["result"]["content"][0]["text"].as_str().unwrap().to_string())
    }

    /// As a model does it, which takes its time over every answer.
    fn call(&mut self, name: &str, arguments: Value) -> (bool, String) {
        moment(1000);
        self.say(name, arguments);
        self.hear()
    }
}

impl Drop for Mcp {
    fn drop(&mut self) {
        let _ = self.server.kill();
        let _ = self.server.wait();
    }
}

#[test]
fn every_asker_has_a_last_picture_of_its_own() {
    let Some(mut desk) = desk() else { return };
    desk.logger("one", "400x230+50+60");
    desk.logger("two", "400x230+500+60");
    let (one, two) = (desk.window("\"one\""), desk.window("\"two\""));
    let (mut first, mut second) = (Mcp::of(&desk), Mcp::of(&desk));
    assert!(first.call("look", json!({"window": one})).0);
    assert!(second.call("look", json!({"window": two})).0);
    assert!(first.call("click", json!({"x": 100, "y": 50})).0);
    assert_eq!(desk.until("one", |log| log.contains("release")), "press 1 100,50 0\nrelease 1 100,50 0\n");
    assert_eq!(desk.log("two"), "");
    // One that has not looked does nothing.
    let mut third = Mcp::of(&desk);
    let (done, text) = third.call("click", json!({"x": 100, "y": 50}));
    assert!(!done && text.contains("Nothing was sent") && text.contains("picture "), "{text}");
}

#[test]
fn a_key_is_not_pressed_in_another_layout() {
    let Some(mut desk) = desk() else { return };
    desk.logger("one", "400x230+50+60");
    let x11 = |command: &mut Command| {
        desk.quiet(command);
        assert!(command.env("DISPLAY", format!(":{}", desk.workspace.display)).status().unwrap().success());
    };
    x11(Command::new("/usr/bin/setxkbmap").args(["-layout", "us,us", "-variant", ",dvorak"]));
    let lock = "import ctypes; x = ctypes.CDLL('libX11.so.6'); x.XOpenDisplay.restype = ctypes.c_void_p; d = ctypes.c_void_p(x.XOpenDisplay(None)); x.XkbLockGroup(d, 0x100, 1); x.XSync(d, 0)";
    x11(Command::new("/usr/bin/python3").args(["-c", lock]));
    desk.look("one");
    let one = desk.window("\"one\"");
    let text = desk.refused(json!({"do": "key", "key": "s", "window": one}));
    assert!(text.contains("layout") && text.contains("Nothing was sent"), "{text}");
    assert_eq!(desk.log("one.text"), "");
}

/// Every line editor turns the echo off, as a password prompt does.
#[test]
fn shells_take_lines_and_passwords_do_not() {
    let Some(desk) = desk() else { return };
    let pane = desk.workspace.pane.clone();
    let keys = |keys: &[&str]| {
        desk.tmux.run(&[&["send-keys", "-t", &pane], keys].concat());
        moment(700);
    };
    let run = |line: &str| desk.done(json!({"do": "run", "line": line}));
    keys(&[&format!("cd {}", desk.folder.path().display()), "Enter"]);
    let shells = [
        ("bash", "bash --norc", "PS1='b:\\w$ '", "echo 'half"),
        ("zsh", "zsh", "true", "echo 'half"),
        ("tcsh", "tcsh -f", "set prompt = 't:%~%# '", "foreach half (a b)"),
        ("python3", "python3 -q", "import os", "print('half' +"),
        ("tclsh", "tclsh", "set x 1", "puts {half"),
    ];
    for (name, start, first, half) in shells {
        if !Command::new("sh").args(["-c", &format!("command -v {name}")]).stdout(Stdio::null()).status().unwrap().success() {
            eprintln!("skipped: no {name}");
            continue;
        }
        keys(&[start, "Enter"]);
        moment(1000);
        keys(&["-l", first]);
        keys(&["Enter"]);
        let line = match name {
            "python3" => "print('o' + 'ne')",
            "tclsh" => "puts [string cat o ne]",
            _ => "echo o'n'e",
        };
        for _ in 0..2 {
            assert_eq!(run(line), "one\n[1 lines]", "{name}");
        }
        // Longer than a row, and ending as a prompt does.
        keys(&["-l", &format!("echo {} >", "x".repeat(110))]);
        desk.refused(json!({"do": "run", "line": line}));
        keys(&["C-c"]);
        if name == "tclsh" {
            continue;
        }
        keys(&[half, "Enter"]);
        desk.refused(json!({"do": "run", "line": line}));
        keys(&["C-c"]);
        assert_eq!(run(line), "one\n[1 lines]", "{name}");
        keys(&["C-d"]);
        moment(500);
    }
    // Nothing was added to the lines that were begun.
    assert!(!desk.path("echo").exists());
    // ssh asks for a passphrase as for a password. The key is the test's own.
    let key = desk.path("key").display().to_string();
    let made = Command::new("ssh-keygen").args(["-q", "-t", "ed25519", "-N", "secret", "-f", &key]).status();
    assert!(made.unwrap().success());
    let text = run(&format!("ssh-keygen -y -f {key}"));
    assert!(text.contains("passphrase"), "{text}");
    for request in [json!({"do": "run", "line": "echo no"}), json!({"do": "answer", "text": "no"})] {
        let text = desk.refused(request);
        assert!(text.contains("Only the owner can answer") && text.contains("Nothing was sent"), "{text}");
    }
    keys(&["-l", "secret"]);
    keys(&["Enter"]);
    assert!(desk.done(json!({"do": "wait", "text": "^ssh-ed25519"})).contains("found"));
}
