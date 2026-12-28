//! The display of a workspace: its xpra session, whether it is on, and the windows on it.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};

use serde_json::{json, Value};

use crate::app::AppState;
use crate::events::Hub;
use crate::xpra::windows::{self, Window};
use crate::xpra::Session;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Phase {
    Starting,
    On,
    Failed,
    Taken,
    Off,
}

pub struct Display {
    pub dir: PathBuf,
    hub: Arc<Hub>,
    now: Mutex<Now>,
    /// Held while the session is started or ended.
    pub busy: tokio::sync::Mutex<()>,
    /// Limits concurrent non-WebSocket HTTP requests to xpra's Unix socket so its small listen
    /// backlog (default 5 in Python) never drops asset bursts with EAGAIN.
    pub requests: tokio::sync::Semaphore,
}

struct Now {
    phase: Phase,
    /// Why it is not on, or what is wrong with it.
    why: Option<String>,
    session: Option<Session>,
    windows: Vec<Window>,
    /// The page that took the display last: xpra shows it in one page at a time.
    viewer: Option<String>,
}

impl Display {
    pub fn new(dir: PathBuf, hub: Arc<Hub>) -> Display {
        let now = Now { phase: Phase::Off, why: None, session: Session::read(&dir), windows: Vec::new(), viewer: None };
        Display { dir, hub, now: Mutex::new(now), busy: tokio::sync::Mutex::new(()), requests: tokio::sync::Semaphore::new(4) }
    }

    fn now(&self) -> MutexGuard<'_, Now> {
        self.now.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn set(&self, phase: Phase, why: Option<String>) {
        {
            let mut now = self.now();
            (now.phase, now.why) = (phase, why);
        }
        self.hub.programs();
    }

    pub fn phase(&self) -> Phase {
        self.now().phase
    }

    /// The session while the display is on.
    pub fn session(&self) -> Option<Session> {
        let now = self.now();
        now.session.clone().filter(|_| now.phase == Phase::On)
    }

    /// Whether the page may connect. One that takes the display may, and a page whose connection
    /// was lost may again unless another took it since: two pages do not take it by turns.
    pub fn lets(&self, viewer: &str, take: bool) -> bool {
        let mut now = self.now();
        if take || now.viewer.is_none() {
            now.viewer = Some(viewer.to_string());
        }
        now.viewer.as_deref() == Some(viewer)
    }

    pub fn windows(&self) -> Vec<Window> {
        self.now().windows.clone()
    }

    pub fn report(&self, number: Option<u32>, stale: bool) -> Value {
        let now = self.now();
        let state = match now.phase {
            Phase::Starting => "starting",
            Phase::On => "on",
            Phase::Taken | Phase::Failed => "failed",
            Phase::Off => "off",
        };
        let why = now.why.clone().or_else(|| (stale && now.phase == Phase::On).then(|| "지금 터미널은 이 화면이 켜지기 전에 시작했습니다. 새 터미널을 여세요.".to_string()));
        let mut report = json!({"state": state, "number": number, "why": why});
        if now.phase == Phase::Taken {
            report["needs_terminal"] = json!(true);
        }
        report
    }

    /// Takes the display for a start. False when it is on or starting already.
    pub fn begin(&self) -> bool {
        let mut now = self.now();
        if matches!(now.phase, Phase::On | Phase::Starting) {
            return false;
        }
        (now.phase, now.why) = (Phase::Starting, None);
        now.windows.clear();
        drop(now);
        self.hub.programs();
        true
    }

    pub fn failed(&self, why: String) {
        self.set(Phase::Failed, Some(why));
    }

    pub fn taken(&self, why: String) {
        self.set(Phase::Taken, Some(why));
    }

    /// Starts the session; `begin` was called before. No page is let in before `on`.
    pub async fn start(&self, state: &AppState, number: u32) -> Option<Session> {
        let started = state.xpra.start(&state.config, &self.dir, number, state.clock.now()).await;
        started
            .inspect_err(|why| {
                tracing::warn!(%why, "cannot start a display");
                self.failed(why.clone());
            })
            .ok()
    }

    /// Finds the session that runs since before labdeck started, or that was just starting then.
    /// No page is let in before `on`.
    pub async fn resume(&self) -> Option<Session> {
        let mut session = Session::read(&self.dir).filter(Session::runs)?;
        if !self.begin() {
            return None;
        }
        let ready = session.answers() && session.xvfb_pid.is_some() || session.ready(&self.dir).await;
        if !ready {
            self.set(Phase::Off, None);
        }
        ready.then_some(session)
    }

    /// The session is ready for the pages.
    pub fn on(self: &Arc<Self>, session: Session) {
        self.now().session = Some(session.clone());
        self.set(Phase::On, None);
        let display = self.clone();
        std::thread::spawn(move || {
            windows::watch(&session, |windows| {
                display.now().windows = windows;
                display.hub.programs();
            });
            let mut now = display.now();
            // It is being started again, or was, otherwise.
            if now.phase == Phase::On && now.session.as_ref().is_some_and(|current| current.pid == session.pid) {
                now.phase = Phase::Off;
                now.windows.clear();
                drop(now);
                display.hub.programs();
            }
        });
    }

    /// Ends the session, if there is one. False when it would not end.
    pub async fn stop(&self) -> bool {
        let stopped = match Session::last(&self.dir) {
            Some(session) => session.stop(&self.dir).await,
            None => true,
        };
        if stopped {
            {
                let mut now = self.now();
                now.session = None;
                now.windows.clear();
            }
            self.set(Phase::Off, None);
        }
        stopped
    }
}

#[test]
fn only_a_lost_display_number_requires_a_new_terminal() {
    let dir = tempfile::tempdir().unwrap();
    let display = Display::new(dir.path().into(), Arc::default());
    display.taken("taken".into());
    let lost = display.report(Some(250), false);
    assert_eq!(lost["state"], "failed");
    assert_eq!(lost["needs_terminal"], true);
    assert!(display.begin());
    assert!(display.report(Some(251), false).get("needs_terminal").is_none());
    display.failed("other failure".into());
    assert!(display.report(Some(251), false).get("needs_terminal").is_none());
}
