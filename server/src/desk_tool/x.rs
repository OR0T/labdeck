//! The X display of a workspace: a connection that cannot hang, and the windows on it.

use std::collections::HashMap;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use x11rb::connection::{Connection, RequestConnection};
use x11rb::protocol::composite::ConnectionExt as _;
use x11rb::protocol::damage::ConnectionExt as _;
use x11rb::protocol::res::{self, ConnectionExt as _};
use x11rb::protocol::xproto::*;
use x11rb::protocol::{composite, damage, res as xres, xtest};
use x11rb::rust_connection::{DefaultStream, RustConnection};

use super::{peer, Stop, R};

x11rb::atom_manager! {
    pub Atoms: AtomsCookie {
        WM_STATE, WM_PROTOCOLS, UTF8_STRING, CLIPBOARD, TARGETS,
        _NET_WM_NAME, _NET_WM_PING, _NET_WM_STATE, _NET_WM_STATE_MODAL, _NET_SUPPORTING_WM_CHECK,
        _NET_WM_WINDOW_TYPE, _NET_WM_WINDOW_TYPE_DIALOG, _NET_WM_WINDOW_TYPE_TOOLTIP,
        _XPRA_WID, LABDECK_TOOL,
        TEXT_PLAIN: b"text/plain;charset=utf-8",
        AGENT_PASTE: b"application/x-labdeck-agent",
    }
}

/// Closes the connection at a time set beforehand. A server grab ends with its connection, so
/// the programs and the owner never wait longer than that for the agent.
struct Cut {
    until: Mutex<(Option<Instant>, bool)>,
    changed: Condvar,
}

pub struct X {
    pub c: RustConnection,
    pub root: Window,
    pub atoms: Atoms,
    /// The X server's process.
    server: u32,
    cut: Arc<Cut>,
    stream: UnixStream,
}

impl X {
    /// A new connection, closed by itself after `limit` unless told otherwise.
    pub fn open(display: u32, xauthority: &Path, limit: Duration) -> R<X> {
        let off = |e: &dyn std::fmt::Display| Stop::new(format!("the workspace's display :{display} does not answer ({e})"));
        let stream = UnixStream::connect(format!("/tmp/.X11-unix/X{display}")).map_err(|e| off(&e))?;
        // Once a display has ended, anybody may take its number.
        let server = peer(&stream).ok_or_else(|| off(&"it is of another account"))?;
        let cookie = std::fs::read(xauthority).ok().and_then(|file| cookie(&file, display));
        let cut = Arc::new(Cut { until: Mutex::new((Some(Instant::now() + limit), false)), changed: Condvar::new() });
        let (watched, watching) = (cut.clone(), stream.try_clone()?);
        std::thread::spawn(move || watch(&watched, &watching));
        let own = stream.try_clone()?;
        let connected = (|| {
            let (stream, _) = DefaultStream::from_unix_stream(stream)?;
            let (name, data) = cookie.map_or_else(Default::default, |data| (b"MIT-MAGIC-COOKIE-1".to_vec(), data));
            RustConnection::connect_to_stream_with_auth_info(stream, 0, name, data)
        })();
        let c = match connected {
            Ok(c) => c,
            Err(e) => {
                end(&cut, &own);
                return Err(off(&e));
            }
        };
        let root = c.setup().roots[0].root;
        let atoms = Atoms::new(&c).map_err(Stop::from).and_then(|asked| Ok(asked.reply()?));
        let atoms = match atoms {
            Ok(atoms) => atoms,
            Err(e) => {
                end(&cut, &own);
                return Err(e);
            }
        };
        let x = X { c, root, atoms, server, cut, stream: own };
        for name in [composite::X11_EXTENSION_NAME, damage::X11_EXTENSION_NAME, xres::X11_EXTENSION_NAME, xtest::X11_EXTENSION_NAME] {
            x.c.extension_information(name)?.ok_or_else(|| Stop::new(format!("the display has no {name} extension")))?;
        }
        x.c.composite_query_version(0, 4)?.reply()?;
        x.c.damage_query_version(1, 1)?.reply()?;
        x.c.res_query_version(1, 2)?.reply()?;
        Ok(x)
    }

    /// From now on the connection has this long.
    pub fn limit(&self, limit: Duration) {
        self.cut.until.lock().unwrap().0 = Some(Instant::now() + limit);
        self.cut.changed.notify_one();
    }

    pub fn property(&self, window: Window, name: Atom) -> R<Vec<u8>> {
        Ok(self.c.get_property(false, window, name, AtomEnum::ANY, 0, 1 << 16)?.reply()?.value)
    }

    pub fn numbers(&self, window: Window, name: Atom) -> R<Vec<u32>> {
        Ok(self.c.get_property(false, window, name, AtomEnum::ANY, 0, 1 << 16)?.reply()?.value32().map(Iterator::collect).unwrap_or_default())
    }

    /// The process of this machine that made the window: the server knows it from the socket.
    pub fn pid(&self, window: Window) -> Option<u32> {
        let spec = res::ClientIdSpec { client: window, mask: res::ClientIdMask::LOCAL_CLIENT_PID };
        self.c.res_query_client_ids(&[spec]).ok()?.reply().ok()?.ids.iter().find_map(|id| id.value.first().copied())
    }

    pub fn xpra_pid(&self) -> Option<u32> {
        let check = *self.numbers(self.root, self.atoms._NET_SUPPORTING_WM_CHECK).ok()?.first()?;
        self.pid(check)
    }

    /// The windows on the root from bottom to top, with place and size, without those nothing
    /// is painted in.
    pub fn stack(&self) -> R<Stack> {
        let children = self.c.query_tree(self.root)?.reply()?.children;
        let asked = children.iter().map(|w| Ok((*w, self.c.get_geometry(*w)?, self.c.get_window_attributes(*w)?))).collect::<R<Vec<_>>>()?;
        let mut stack = Vec::new();
        for (window, geometry, attributes) in asked {
            // One that is gone meanwhile is not there.
            let (Ok(g), Ok(a)) = (geometry.reply(), attributes.reply()) else { continue };
            if a.class != WindowClass::INPUT_ONLY {
                stack.push(Placed { window, x: g.x, y: g.y, w: g.width, h: g.height, shown: a.map_state == MapState::VIEWABLE, popup: a.override_redirect });
            }
        }
        Ok(stack)
    }

    pub fn windows(&self) -> R<Windows> {
        let at = Instant::now();
        let stack = self.stack()?;
        let xpra = self.xpra_pid();
        let session = [Some(self.server), xpra].map(|pid| pid.map(|pid| (pid, born(pid))));
        let mut list = Vec::new();
        for placed in &stack {
            // A window that closes while it is looked at is left out.
            if let Ok(Some(window)) = self.window(placed, xpra) {
                list.push(window);
            }
        }
        // A dialog made by a helper process belongs to the program it stands over.
        let programs: HashMap<Window, u32> = list.iter().map(|w| (w.id, w.program)).collect();
        for window in &mut list {
            if let Some(program) = programs.get(&window.over) {
                window.program = *program;
            }
        }
        Ok(Windows { at, session, stack, list })
    }

    fn window(&self, placed: &Placed, xpra: Option<u32>) -> R<Option<Win>> {
        let frame = placed.window;
        let (id, state) = if placed.popup {
            if !placed.shown || placed.w <= 1 || placed.h <= 1 {
                return Ok(None);
            }
            (frame, 1)
        } else {
            match self.managed(frame)? {
                Some(found) => found,
                None => return Ok(None),
            }
        };
        let pid = self.pid(id);
        if pid.is_some() && pid == xpra {
            return Ok(None);
        }
        let geometry = self.c.get_geometry(id)?.reply()?;
        let at = self.c.translate_coordinates(id, self.root, 0, 0)?.reply()?;
        let shown = self.c.get_window_attributes(id)?.reply()?.map_state == MapState::VIEWABLE;
        let mut title = text(&self.property(id, self.atoms._NET_WM_NAME)?);
        if title.is_empty() {
            title = text(&self.property(id, AtomEnum::WM_NAME.into())?);
        }
        let class = text(&self.property(id, AtomEnum::WM_CLASS.into())?);
        let over = self.numbers(id, AtomEnum::WM_TRANSIENT_FOR.into())?.first().copied().unwrap_or(0);
        let kinds = self.numbers(id, self.atoms._NET_WM_WINDOW_TYPE)?;
        let kind = if kinds.contains(&self.atoms._NET_WM_WINDOW_TYPE_TOOLTIP) {
            Kind::Tip
        } else if placed.popup {
            Kind::Menu
        } else if over != 0 || kinds.first() == Some(&self.atoms._NET_WM_WINDOW_TYPE_DIALOG) {
            Kind::Dialog
        } else {
            Kind::Main
        };
        Ok(Some(Win {
            id,
            frame,
            wid: crate::xpra::windows::window_number(&self.numbers(id, self.atoms._XPRA_WID)?, (!placed.popup).then_some(id)),
            x: at.dst_x.into(),
            y: at.dst_y.into(),
            w: geometry.width.into(),
            h: geometry.height.into(),
            shown,
            minimised: state == 3,
            modal: self.numbers(id, self.atoms._NET_WM_STATE)?.contains(&self.atoms._NET_WM_STATE_MODAL),
            title,
            class: class.rsplit('/').next().unwrap_or_default().to_string(),
            kind,
            over,
            pid,
            // Without a process number the client's own range of ids tells programs apart.
            program: pid.unwrap_or(id & !self.c.setup().resource_id_mask | 1 << 31),
        }))
    }

    /// The program's own window in a frame of xpra's, and its state (1 normal, 3 minimised).
    fn managed(&self, frame: Window) -> R<Option<(Window, u32)>> {
        let mut level = vec![frame];
        for _ in 0..3 {
            let mut below = Vec::new();
            for window in level {
                if let Some(state) = self.numbers(window, self.atoms.WM_STATE)?.first() {
                    return Ok(Some((window, *state)));
                }
                below.extend(self.c.query_tree(window)?.reply()?.children);
            }
            level = below;
        }
        Ok(None)
    }
}

impl Drop for X {
    fn drop(&mut self) {
        let _ = self.c.flush();
        end(&self.cut, &self.stream);
    }
}

fn end(cut: &Cut, stream: &UnixStream) {
    cut.until.lock().unwrap().1 = true;
    cut.changed.notify_one();
    let _ = stream.shutdown(std::net::Shutdown::Both);
}

fn watch(cut: &Cut, stream: &UnixStream) {
    let mut state = cut.until.lock().unwrap();
    while !state.1 {
        let left = state.0.map_or(Duration::from_secs(60), |until| until.saturating_duration_since(Instant::now()));
        if left.is_zero() {
            let _ = stream.shutdown(std::net::Shutdown::Both);
            return;
        }
        state = cut.changed.wait_timeout(state, left).unwrap().0;
    }
}

/// The cookie for a display in an Xauthority file: entries of a family and four strings, each
/// with its length before it.
fn cookie(file: &[u8], display: u32) -> Option<Vec<u8>> {
    let mut rest = file;
    let mut take = |n: usize| {
        let (head, tail) = rest.split_at_checked(n)?;
        rest = tail;
        Some(head)
    };
    loop {
        take(2)?;
        let mut fields = [&[][..]; 4];
        for field in &mut fields {
            let length = take(2)?;
            *field = take(u16::from_be_bytes([length[0], length[1]]).into())?;
        }
        let [_, number, name, data] = fields;
        if name == b"MIT-MAGIC-COOKIE-1" && (number.is_empty() || number == display.to_string().as_bytes()) {
            return Some(data.to_vec());
        }
    }
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).trim_end_matches('\0').replace('\0', "/")
}

#[derive(Debug, Clone, PartialEq)]
pub struct Placed {
    pub window: Window,
    pub x: i16,
    pub y: i16,
    pub w: u16,
    pub h: u16,
    pub shown: bool,
    pub popup: bool,
}

pub type Stack = Vec<Placed>;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    Main,
    Dialog,
    Menu,
    Tip,
}

#[derive(Debug, Clone)]
pub struct Win {
    pub id: Window,
    /// The child of the root it is in: xpra's frame, or for a menu the window itself.
    pub frame: Window,
    /// xpra's number, which the page and the API have too.
    pub wid: u32,
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
    pub shown: bool,
    pub minimised: bool,
    pub modal: bool,
    pub title: String,
    pub class: String,
    pub kind: Kind,
    pub over: Window,
    pub pid: Option<u32>,
    pub program: u32,
}

impl Win {
    pub fn covers(&self, x: i32, y: i32) -> bool {
        self.shown && x >= self.x && y >= self.y && x < self.x + self.w as i32 && y < self.y + self.h as i32
    }

    pub fn same_place(&self, other: &Win) -> bool {
        self.id == other.id && (self.x, self.y, self.w, self.h, self.shown) == (other.x, other.y, other.w, other.h, other.shown)
    }

    pub fn is(&self, name: &str) -> bool {
        let id = name.strip_prefix("0x").and_then(|hex| u32::from_str_radix(hex, 16).ok());
        Some(self.id) == id || (self.wid != 0 && self.wid.to_string() == name)
    }

    /// How a window is named to the agent.
    pub fn number(&self) -> String {
        if self.wid != 0 { self.wid.to_string() } else { format!("{:#x}", self.id) }
    }

    /// What the program is called: its process, or the class of its window.
    pub fn program_name(&self) -> String {
        self.pid.and_then(|pid| std::fs::read_to_string(format!("/proc/{pid}/comm")).ok()).map(|name| name.trim().to_string()).unwrap_or_else(|| self.class.clone())
    }
}

/// The X server and the xpra on it, each by its process and when that was started. With either
/// of them new, no number of a window means what it did.
pub type Session = [Option<(u32, String)>; 2];

/// When a process was started, as the system counts it; a later one can have the same number.
fn born(pid: u32) -> String {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
    stat.rsplit(')').next().and_then(|rest| rest.split_whitespace().nth(19)).unwrap_or_default().to_string()
}

/// The programs' windows, bottom to top.
pub struct Windows {
    /// They were looked at from then on.
    pub at: Instant,
    pub session: Session,
    pub stack: Stack,
    pub list: Vec<Win>,
}

impl Windows {
    pub fn of(&self, program: u32) -> impl DoubleEndedIterator<Item = &Win> {
        self.list.iter().filter(move |w| w.program == program)
    }

    /// The program's window that lies on top at a point of the screen, whatever other programs
    /// have there.
    pub fn top_at(&self, program: u32, x: i32, y: i32) -> Option<&Win> {
        self.of(program).rev().find(|w| w.covers(x, y))
    }

    pub fn named(&self, name: &str) -> R<&Win> {
        self.list
            .iter()
            .find(|w| w.is(name))
            .ok_or_else(|| Stop::new(format!("there is no window {name}; `windows` lists them")))
    }

    pub fn by_id(&self, id: Window) -> Option<&Win> {
        self.list.iter().find(|w| w.id == id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cookie_is_the_one_of_the_display() {
        let mut file = Vec::new();
        for (number, data) in [("12", b"other"), ("340", b"right")] {
            file.extend([1, 0]);
            for field in [b"host".as_slice(), number.as_bytes(), b"MIT-MAGIC-COOKIE-1", data] {
                file.extend((field.len() as u16).to_be_bytes());
                file.extend(field);
            }
        }
        assert_eq!(cookie(&file, 340).as_deref(), Some(b"right".as_slice()));
        assert_eq!(cookie(&file, 34), None);
        assert_eq!(cookie(&file[..file.len() - 1], 340), None);
    }

    /// Stops the X server also after a failure.
    struct Server(std::process::Child);
    impl Drop for Server {
        fn drop(&mut self) {
            // SAFETY: the process this test started; asked to end, it takes its files along.
            unsafe { libc::kill(self.0.id() as i32, libc::SIGTERM) };
            let _ = self.0.wait();
        }
    }

    #[test]
    fn a_grab_that_is_not_let_go_ends_by_itself() {
        if !Path::new("/usr/bin/Xvfb").is_file() {
            eprintln!("skipped: no Xvfb here");
            return;
        }
        let free = |n: &u32| !Path::new(&format!("/tmp/.X{n}-lock")).exists() && !Path::new(&format!("/tmp/.X11-unix/X{n}")).exists();
        let display = (401..440).find(free).unwrap();
        let mut command = std::process::Command::new("/usr/bin/Xvfb");
        command.args([&format!(":{display}"), "-screen", "0", "64x64x24", "-nolisten", "tcp"]).stderr(std::process::Stdio::null());
        let _server = Server(command.spawn().unwrap());
        let open = || X::open(display, Path::new("/none"), Duration::from_secs(30));
        let start = Instant::now();
        let stuck = loop {
            match open() {
                Ok(x) => break x,
                Err(_) => assert!(start.elapsed() < Duration::from_secs(30)),
            }
            std::thread::sleep(Duration::from_millis(50));
        };
        let other = open().unwrap();
        stuck.c.grab_server().unwrap().check().unwrap();
        let start = Instant::now();
        stuck.limit(Duration::from_millis(250));
        // Nobody lets go; the other one is served all the same.
        other.c.get_input_focus().unwrap().reply().unwrap();
        assert!(start.elapsed() >= Duration::from_millis(200));
        assert!(stuck.c.get_input_focus().map_err(Stop::from).and_then(|asked| Ok(asked.reply()?)).is_err());
    }
}
