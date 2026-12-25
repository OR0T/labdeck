//! What an action did: whether the program has answered, painted, opened or closed windows.

use std::time::{Duration, Instant};

use x11rb::connection::Connection;
use x11rb::protocol::damage::{ConnectionExt as _, ReportLevel};
use x11rb::protocol::xproto::*;
use x11rb::protocol::Event;
use x11rb::wrapper::ConnectionExt as _;
use x11rb::COPY_DEPTH_FROM_PARENT;

use super::x::{Windows, X};
use super::{Stop, R};

/// No painting for this long: done. A blinking cursor paints every half second.
const QUIET: Duration = Duration::from_millis(150);
/// Nothing at all for this long: nothing changed.
const NOTHING: Duration = Duration::from_millis(400);
/// A picture that keeps moving is taken as it is.
const MOVING: Duration = Duration::from_secs(3);
const BUSY: Duration = Duration::from_secs(10);

/// Listens to one program's windows, from before the action.
pub struct Watch {
    x: X,
    /// A window of our own, for the server's time.
    own: Window,
    time: u32,
    answered: Option<Instant>,
    active: Option<Instant>,
}

pub struct Effect {
    /// Something was painted, or a window came or went.
    pub any: bool,
    /// The program has not answered: it still works on it.
    pub busy: bool,
}

impl Watch {
    pub fn new(x: X, windows: &Windows, program: u32) -> R<Watch> {
        let own = x.c.generate_id()?;
        let events = CreateWindowAux::new().event_mask(EventMask::PROPERTY_CHANGE);
        x.c.create_window(COPY_DEPTH_FROM_PARENT, own, x.root, -10, -10, 1, 1, 0, WindowClass::INPUT_ONLY, 0, &events)?.check()?;
        // Answers to a ping come to the root, for those who listen to both kinds of events.
        let events = ChangeWindowAttributesAux::new().event_mask(EventMask::SUBSTRUCTURE_NOTIFY | EventMask::STRUCTURE_NOTIFY);
        x.c.change_window_attributes(x.root, &events)?.check()?;
        let watch = Watch { x, own, time: 0, answered: None, active: None };
        for window in windows.of(program) {
            watch.listen(window.id)?;
        }
        watch.x.c.sync()?;
        while watch.x.c.poll_for_event()?.is_some() {}
        Ok(watch)
    }

    fn listen(&self, window: Window) -> R<()> {
        self.x.c.damage_create(self.x.c.generate_id()?, window, ReportLevel::RAW_RECTANGLES)?.ignore_error();
        Ok(())
    }

    /// Whether the program works off its events: it answers a ping when it comes to it. None:
    /// it does not know pings.
    pub fn answers(&mut self, window: Window, limit: Duration) -> R<Option<bool>> {
        if !self.ping(window)? {
            return Ok(None);
        }
        let start = Instant::now();
        while self.answered.is_none() && start.elapsed() < limit {
            self.events()?;
        }
        Ok(Some(self.answered.is_some()))
    }

    fn ping(&mut self, window: Window) -> R<bool> {
        self.answered = None;
        let (protocols, ping) = (self.x.atoms.WM_PROTOCOLS, self.x.atoms._NET_WM_PING);
        // A window that is gone has no protocols.
        if !self.x.numbers(window, protocols).is_ok_and(|known| known.contains(&ping)) {
            return Ok(false);
        }
        self.time = 0;
        self.x.c.change_property8(PropMode::REPLACE, self.own, ping, AtomEnum::STRING, b"x")?.check()?;
        // Without the server's time the answer would not be known.
        let start = Instant::now();
        while self.time == 0 {
            if start.elapsed() > BUSY {
                return Err(Stop::look("the display is too slow. Look before you go on"));
            }
            self.events()?;
        }
        let message = ClientMessageEvent::new(32, window, protocols, [ping, self.time, window, 0, 0]);
        self.x.c.send_event(false, window, EventMask::NO_EVENT, message)?.ignore_error();
        self.x.c.flush()?;
        Ok(true)
    }

    /// Takes in what came; waits a moment when nothing did.
    fn events(&mut self) -> R<()> {
        let mut none = true;
        while let Some(event) = self.x.c.poll_for_event()? {
            none = false;
            match event {
                Event::PropertyNotify(e) if e.window == self.own => self.time = e.time,
                Event::ClientMessage(e) if e.type_ == self.x.atoms.WM_PROTOCOLS && e.data.as_data32()[1] == self.time => self.answered = Some(Instant::now()),
                Event::DamageNotify(_) | Event::UnmapNotify(_) | Event::DestroyNotify(_) => self.active = Some(Instant::now()),
                Event::MapNotify(e) => {
                    self.active = Some(Instant::now());
                    self.listen(e.window)?;
                }
                // With no page connected a new window is not mapped; xpra takes it into a frame.
                Event::ReparentNotify(_) => self.active = Some(Instant::now()),
                _ => {}
            }
        }
        if none {
            std::thread::sleep(Duration::from_millis(1));
        }
        Ok(())
    }

    /// Waits until the program is done with what was sent to `window`.
    pub fn settle(&mut self, window: Window, gone: &dyn Fn() -> bool) -> R<Effect> {
        self.x.limit(BUSY * 2);
        self.active = None;
        // What came between the action and now counts too.
        self.events()?;
        let start = Instant::now();
        let mut pings = self.ping(window)?;
        loop {
            self.events()?;
            let answered = !pings || self.answered.is_some_and(|at| at.elapsed() > Duration::from_millis(50));
            let done = match self.active {
                Some(at) => at.elapsed() >= QUIET || start.elapsed() > MOVING,
                None => start.elapsed() >= NOTHING,
            };
            if (answered && done) || start.elapsed() > BUSY || gone() {
                return Ok(Effect { any: self.active.is_some(), busy: !answered });
            }
            // A window closed by the action answers nothing more.
            if pings && !answered && done && self.x.c.get_window_attributes(window)?.reply().is_err() {
                pings = false;
            }
        }
    }
}
