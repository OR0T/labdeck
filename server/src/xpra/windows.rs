//! The windows on a session's display, read from its X server.
//!
//! One connection for each session waits until the list of windows or a title changes. Asking
//! `xpra info` instead takes half a second of a processor each time, for every session.
//!
//! A window that its program takes back in the instant it shows it stays with xpra: it is already
//! gone when xpra gets to it, and xpra maps it again. Innovus has one ("Overlay") that would lie
//! black over its main window. What the programs asked for last is followed on a second connection,
//! and such a window is taken away.

use std::cell::Cell;
use std::collections::HashSet;
use std::io::{Error, Read};
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use serde::Serialize;
use x11rb::connection::Connection;
use x11rb::protocol::record::{self, ConnectionExt as _};
use x11rb::protocol::res::{self, ConnectionExt as _};
use x11rb::protocol::xproto::{AtomEnum, ChangeWindowAttributesAux, ClientMessageEvent, ConnectionExt as _, EventMask, Window as Id, MAP_WINDOW_REQUEST, UNMAP_WINDOW_REQUEST};
use x11rb::protocol::Event;
use x11rb::rust_connection::{DefaultStream, RustConnection};

use super::Session;

/// How often a watched session is looked at to see whether it still runs.
const LOOK: Duration = Duration::from_secs(1);
/// Several changes that come together are told once.
const SETTLE: Duration = Duration::from_millis(100);

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Window {
    /// xpra's number for the window, which its page knows it by.
    pub wid: u32,
    pub title: String,
    pub class_name: String,
    pub pid: Option<u32>,
}

/// Older xpra servers assign a separate number. Xpra 7 uses the X client window
/// itself. Only managed windows are candidates for the fallback, never frames.
pub(crate) fn window_number(property: &[u32], managed: Option<Id>) -> u32 {
    property.first().copied().or(managed).unwrap_or(0)
}

#[test]
fn window_numbers_follow_the_server_and_leave_unmanaged_windows_alone() {
    assert_eq!(window_number(&[42], Some(0x400009)), 42);
    assert_eq!(window_number(&[], Some(0x400009)), 0x400009);
    assert_eq!(window_number(&[], None), 0);
}

x11rb::atom_manager! {
    Atoms: AtomsCookie {
        _NET_CLIENT_LIST,
        _NET_WM_NAME,
        _XPRA_WID,
        WM_PROTOCOLS,
        WM_DELETE_WINDOW,
    }
}

struct Screen {
    connection: RustConnection,
    root: Id,
    atoms: Atoms,
    /// The server was seen not to number its windows: their X ids are their numbers.
    by_id: Cell<bool>,
}

/// The cookie in an Xauthority file, whose fields each have their length before them.
fn cookie(file: &Path) -> std::io::Result<Vec<u8>> {
    let mut file = std::fs::File::open(file)?;
    let mut family = [0; 2];
    file.read_exact(&mut family)?;
    let mut last = Vec::new();
    for _ in ["address", "number", "name", "data"] {
        let mut length = [0; 2];
        file.read_exact(&mut length)?;
        last = vec![0; u16::from_be_bytes(length) as usize];
        file.read_exact(&mut last)?;
    }
    Ok(last)
}

type Answer<T> = Result<T, Box<dyn std::error::Error>>;

impl Screen {
    fn open(session: &Session) -> Answer<Screen> {
        let number = session.number().ok_or("no display")?;
        let stream = UnixStream::connect(format!("/tmp/.X11-unix/X{number}"))?;
        // Once a display has ended, anybody may take its number.
        crate::desk_tool::peer(&stream).ok_or("the display is of another account")?;
        let stream = DefaultStream::from_unix_stream(stream)?.0;
        let connection = RustConnection::connect_to_stream_with_auth_info(stream, 0, b"MIT-MAGIC-COOKIE-1".to_vec(), cookie(&session.xauthority)?)?;
        let root = connection.setup().roots[0].root;
        let atoms = Atoms::new(&connection)?.reply()?;
        Ok(Screen { connection, root, atoms, by_id: Cell::new(false) })
    }

    fn property(&self, window: Id, name: u32) -> Answer<Vec<u8>> {
        Ok(self.connection.get_property(false, window, name, AtomEnum::ANY, 0, 4096)?.reply()?.value)
    }

    fn numbers(&self, window: Id, name: u32) -> Answer<Vec<u32>> {
        Ok(self.property(window, name)?.chunks_exact(4).map(|four| u32::from_ne_bytes([four[0], four[1], four[2], four[3]])).collect())
    }

    fn window(&self, id: Id) -> Answer<Window> {
        let mut number = self.numbers(id, self.atoms._XPRA_WID)?;
        // Older servers list a window a moment before they number it. Its X id must not be told
        // as its number meanwhile.
        for _ in 0..10 {
            if !number.is_empty() || self.by_id.get() {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
            number = self.numbers(id, self.atoms._XPRA_WID)?;
        }
        self.by_id.set(number.is_empty());
        let wid = window_number(&number, Some(id));
        let mut title = self.property(id, self.atoms._NET_WM_NAME)?;
        if title.is_empty() {
            title = self.property(id, AtomEnum::WM_NAME.into())?;
        }
        let class = self.property(id, AtomEnum::WM_CLASS.into())?;
        let asked = res::ClientIdSpec { client: id, mask: res::ClientIdMask::LOCAL_CLIENT_PID };
        let pids = self.connection.res_query_client_ids(&[asked])?.reply()?.ids;
        Ok(Window {
            wid,
            title: String::from_utf8_lossy(&title).into_owned(),
            class_name: String::from_utf8_lossy(class.split(|b| *b == 0).find(|part| !part.is_empty()).unwrap_or_default()).into_owned(),
            pid: pids.first().and_then(|id| id.value.first()).copied().filter(|pid| *pid > 0),
        })
    }

    /// The programs' windows with their X ids; their changes are told from now on. One that closes
    /// while it is read is left out.
    fn windows(&self) -> Answer<Vec<(Id, Window)>> {
        let changes = ChangeWindowAttributesAux::new().event_mask(EventMask::PROPERTY_CHANGE);
        self.connection.change_window_attributes(self.root, &changes)?;
        let mut found = Vec::new();
        for id in self.numbers(self.root, self.atoms._NET_CLIENT_LIST)? {
            self.connection.change_window_attributes(id, &changes)?;
            if let Ok(window) = self.window(id) {
                found.push((id, window));
            }
        }
        Ok(found)
    }

    /// Waits for a change of the list or of a title. False when the session is gone.
    fn changed(&self, session: &Session) -> Answer<bool> {
        let told = [self.atoms._NET_CLIENT_LIST, self.atoms._NET_WM_NAME, self.atoms._XPRA_WID, AtomEnum::WM_NAME.into()];
        while session.runs() {
            let mut changed = false;
            while let Some(event) = self.connection.poll_for_event()? {
                changed |= matches!(event, Event::PropertyNotify(event) if told.contains(&event.atom));
            }
            if changed {
                return Ok(true);
            }
            let mut wait = libc::pollfd { fd: self.connection.stream().as_raw_fd(), events: libc::POLLIN, revents: 0 };
            // SAFETY: one entry, owned here.
            if unsafe { libc::poll(&mut wait, 1, LOOK.as_millis() as libc::c_int) } < 0 && Error::last_os_error().raw_os_error() != Some(libc::EINTR) {
                return Err(Error::last_os_error().into());
            }
        }
        Ok(false)
    }
}

/// The windows whose own program asked last to take them away.
type Hidden = Arc<Mutex<HashSet<Id>>>;

/// Keeps `hidden` from what the programs ask the X server, until the connection ends. Blocks.
fn follow(session: &Session, hidden: &Hidden) -> Answer<()> {
    /// The category of a request in what the server records.
    const FROM_CLIENT: u8 = 1;
    let (control, data) = (Screen::open(session)?.connection, Screen::open(session)?.connection);
    let asked = record::Range { core_requests: record::Range8 { first: MAP_WINDOW_REQUEST, last: UNMAP_WINDOW_REQUEST }, ..Default::default() };
    let context = control.generate_id()?;
    control.record_create_context(context, 0, &[record::CS::ALL_CLIENTS.into()], &[asked])?.check()?;
    let others = !control.setup().resource_id_mask;
    for reply in data.record_enable_context(context)? {
        let reply = reply?;
        if reply.category != FROM_CLIENT || reply.client_swapped {
            continue;
        }
        let mut hidden = hidden.lock().unwrap_or_else(PoisonError::into_inner);
        // These requests are all of eight bytes, the window in the last four.
        for request in reply.data.chunks_exact(8) {
            let window = u32::from_ne_bytes([request[4], request[5], request[6], request[7]]);
            // xpra hides and shows the programs' windows too.
            if window & others != reply.xid_base {
                continue;
            }
            match request[0] {
                MAP_WINDOW_REQUEST => _ = hidden.remove(&window),
                UNMAP_WINDOW_REQUEST => _ = hidden.insert(window),
                _ => {}
            }
        }
    }
    Ok(())
}

/// Tells the session's windows now and whenever they change, until its xpra is gone. Blocks.
pub fn watch(session: &Session, mut tell: impl FnMut(Vec<Window>)) {
    let hidden = Hidden::default();
    let (followed, kept) = (session.clone(), hidden.clone());
    std::thread::spawn(move || {
        while followed.runs() {
            _ = follow(&followed, &kept);
            kept.lock().unwrap_or_else(PoisonError::into_inner).clear();
            std::thread::sleep(LOOK);
        }
    });
    let mut last = None;
    while session.runs() {
        let read = Screen::open(session).and_then(|screen| loop {
            let mut windows = Vec::new();
            for (id, window) in screen.windows()? {
                if hidden.lock().unwrap_or_else(PoisonError::into_inner).contains(&id) {
                    // xpra lets go of it as of any window that its program closes.
                    screen.connection.unmap_window(id)?;
                } else {
                    windows.push(window);
                }
            }
            screen.connection.flush()?;
            if last.as_ref() != Some(&windows) {
                tell(windows.clone());
                last = Some(windows);
            }
            if !screen.changed(session)? {
                return Ok(());
            }
            std::thread::sleep(SETTLE);
        });
        if read.is_err() {
            std::thread::sleep(LOOK);
        }
    }
}

/// Asks the program to close a window, as the cross on its frame does; one that does not know the
/// question is cut off. False when there is no such window. Blocks.
pub fn close(session: &Session, wid: u32) -> bool {
    let asked = || -> Answer<bool> {
        let screen = Screen::open(session)?;
        let Some((id, _)) = screen.windows()?.into_iter().find(|(_, window)| window.wid == wid) else { return Ok(false) };
        if screen.numbers(id, screen.atoms.WM_PROTOCOLS)?.contains(&screen.atoms.WM_DELETE_WINDOW) {
            let message = ClientMessageEvent::new(32, id, screen.atoms.WM_PROTOCOLS, [screen.atoms.WM_DELETE_WINDOW, x11rb::CURRENT_TIME, 0, 0, 0]);
            screen.connection.send_event(false, id, EventMask::NO_EVENT, message)?.check()?;
        } else {
            screen.connection.kill_client(id)?.check()?;
        }
        Ok(true)
    };
    asked().unwrap_or(false)
}
