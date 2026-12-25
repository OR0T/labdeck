//! Who has the hands on a workspace: the owner, who can stop the agent, or the agent.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};

use crate::desk_tool::hands::{Doing, Hands};
use crate::events::Hub;

/// The pages hear of tools that are used again after this long.
const AGAIN: Duration = Duration::from_secs(60);

pub struct Control {
    hub: Arc<Hub>,
    now: Mutex<Now>,
    /// Held while the agent's tools send something.
    sending: Mutex<()>,
}

/// The owner at the terminal of a workspace.
pub struct Typist {
    pub control: Arc<Control>,
    pub proc_dir: PathBuf,
    /// The process of the terminal's shell.
    pub shell: String,
}

impl Typist {
    /// They typed this, and it is not on its way to the terminal yet.
    pub fn typed(&self, bytes: &[u8]) {
        let front = super::shell::front(&self.proc_dir, &self.shell).and_then(|front| front.parse().ok());
        self.control.typed(bytes, front);
    }
}

struct Now {
    paused: bool,
    doing: Doing,
    what: Option<String>,
    /// When it began, in seconds since the epoch.
    at: Option<u64>,
    used: Option<Instant>,
    typed: Option<Instant>,
    /// The process group that was in front when they typed something there and did not end it.
    begun: Option<u32>,
    /// When an agent last asked for something.
    asked: Option<Instant>,
    /// How many pages show the display. While one takes it from another there are two.
    pages: usize,
}

impl Control {
    pub fn new(hub: Arc<Hub>, paused: bool) -> Control {
        Control { hub, now: Mutex::new(Now { paused, doing: Doing::Idle, what: None, at: None, used: None, typed: None, begun: None, asked: None, pages: 0 }), sending: Mutex::default() }
    }

    fn now(&self) -> MutexGuard<'_, Now> {
        self.now.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Stops the agent or lets it go on. False when that is how it was. What the agent is just
    /// sending is waited for, a moment at most: after a pause nothing is sent.
    pub fn pause(&self, paused: bool) -> bool {
        let changed = std::mem::replace(&mut self.now().paused, paused) != paused;
        drop(self.sending());
        if changed {
            self.hub.programs();
        }
        changed
    }

    /// The owner's hands are on the tool's window, or what they copied goes to it.
    pub fn used(&self) {
        self.now().used = Some(Instant::now());
    }

    pub fn page_came(&self) {
        self.now().pages += 1;
    }

    /// Whether it was the last one.
    pub fn page_went(&self) -> bool {
        let mut now = self.now();
        now.pages -= 1;
        now.pages == 0
    }

    /// The page's terminal sent this to the workspace's terminal. What the page answers by itself
    /// (where the cursor is, what kind of terminal it is, its colours, that it has the focus or the
    /// mouse) is not the owner typing.
    pub fn typed(&self, bytes: &[u8], front: Option<u32>) {
        let answers = bytes.starts_with(b"\x1b[") && matches!(bytes.last(), Some(b'c' | b'R' | b'n' | b'y' | b't' | b'I' | b'O' | b'M' | b'm'))
            || bytes.len() > 2 && (bytes.starts_with(b"\x1b]") || bytes.starts_with(b"\x1bP"));
        if !answers {
            let mut now = self.now();
            now.typed = Some(Instant::now());
            // Enter, Ctrl+C and Ctrl+D end what was typed.
            now.begun = front.filter(|_| !matches!(bytes.last(), Some(b'\r' | b'\n' | 3 | 4)));
        }
    }

    pub fn report(&self) -> Value {
        let now = self.now();
        let state = match now.doing {
            Doing::Idle => "idle",
            Doing::Acting => "acting",
            Doing::Waiting => "waiting",
        };
        json!({"paused": now.paused, "state": state, "what": now.what, "at": now.at, "used": now.asked.map(|at| at.elapsed().as_secs())})
    }
}

impl Hands for Control {
    fn paused(&self) -> bool {
        self.now().paused
    }

    fn last_used(&self) -> Option<Duration> {
        self.now().used.map(|at| at.elapsed())
    }

    fn watched(&self) -> bool {
        self.now().pages > 0
    }

    fn last_typed(&self) -> Option<Duration> {
        self.now().typed.map(|at| at.elapsed())
    }

    fn begun(&self) -> Option<u32> {
        self.now().begun
    }

    fn sending(&self) -> MutexGuard<'_, ()> {
        self.sending.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn asked(&self) {
        let last = self.now().asked.replace(Instant::now());
        if last.is_none_or(|last| last.elapsed() > AGAIN) {
            self.hub.programs();
        }
    }

    fn tell(&self, state: Doing, what: Option<String>) {
        let mut now = self.now();
        if (now.doing, &now.what) == (state, &what) {
            return;
        }
        (now.doing, now.what) = (state, what);
        now.at = (state != Doing::Idle).then(|| SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs()));
        self.hub.programs();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_owners_keys_count_as_typing_and_the_pages_own_answers_do_not() {
        let control = Control::new(Arc::default(), false);
        for answer in ["\x1b[?1;2c", "\x1b[24;80R", "\x1b[I", "\x1b[O", "\x1b[<0;10;5M", "\x1b[<0;10;5m", "\x1b]11;rgb:00/00/00\x1b\\", "\x1bP>|xterm\x1b\\"] {
            control.typed(answer.as_bytes(), Some(1));
            assert_eq!((control.last_typed(), control.begun()), (None, None), "{answer:?}");
        }
        for key in ["m", "\r", "\x1b", "\x1b[A", "\x1bOR", "\x1bP", "\x1b[200~cm\x1b[201~", "한"] {
            let control = Control::new(Arc::default(), false);
            control.typed(key.as_bytes(), Some(1));
            assert_eq!((control.last_typed().is_some(), control.begun().is_none()), (true, key == "\r"), "{key:?}");
        }
        assert_eq!(control.last_used(), None);
    }

    #[test]
    fn a_pause_waits_for_what_is_just_being_sent() {
        let control = Arc::new(Control::new(Arc::default(), false));
        let sending = control.sending();
        let pausing = std::thread::spawn({
            let control = control.clone();
            move || control.pause(true)
        });
        while !control.paused() {
            std::thread::yield_now();
        }
        std::thread::sleep(Duration::from_millis(50));
        assert!(!pausing.is_finished());
        drop(sending);
        assert!(pausing.join().unwrap());
        // With nothing on its way it is over at once.
        assert!(control.pause(false));
    }
}
