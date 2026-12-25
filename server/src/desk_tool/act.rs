//! Clicks and keys. Every one is sent while the X server is held, after a look at what is
//! under the point and at whether anybody holds a key or a button: nothing of the owner's can
//! come in between, and nothing goes to another window than the one meant. What the agent has
//! decided it on, its last picture, must still be so at that moment; else nothing is sent.
//!
//! A covered program is raised for that moment only, and the order of the windows is then as
//! before. xpra is not asked to raise it: it would tell the page, which would give the window
//! the keyboard the owner is typing on.

use std::cell::Cell;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use x11rb::connection::Connection;
use x11rb::protocol::xproto::*;
use x11rb::protocol::xtest::ConnectionExt as _;
use x11rb::wrapper::ConnectionExt as _;
use x11rb::{COPY_DEPTH_FROM_PARENT, CURRENT_TIME, NONE};

use super::clip::Clip;
use super::effect::Watch;
use super::hands::Hands;
use super::picture::Picture;
use super::x::{Kind, Placed, Stack, Win, Windows, X};
use super::{allowed, lock, Stop, Workspace, R};

/// The longest the X server is held. It is a millisecond or a few; this ends a mistake.
pub const HOLD: Duration = Duration::from_millis(250);
/// The owner has the tool to themselves for this long after the last touch.
pub const QUIET: Duration = Duration::from_secs(1);
pub const PATIENCE: Duration = Duration::from_secs(30);
/// Longer text goes by the clipboard, in one piece.
const TYPED: usize = 500;
const SLOW_STEPS: i32 = 24;
const SLOW_STEP: Duration = Duration::from_millis(25);

/// Two points as close as this are one place.
const NEAR: u32 = 16;

const LOCK: u16 = 1 << 1;
const LAYOUT: u16 = 3 << 13;
const BUTTONS: u16 = 0x1f00;

#[derive(Clone, Copy, PartialEq)]
pub enum Pointer {
    Move,
    Click { button: u8, times: u8 },
    Scroll { dx: i32, dy: i32 },
    Drag { slow: bool },
}

pub enum Keys<'a> {
    Text(&'a str),
    Chord(&'a str),
}

pub struct Act<'a> {
    pub workspace: &'a Workspace,
    pub hands: &'a dyn Hands,
    /// What the owner had copied before the agent pasted.
    pub clip: &'a Mutex<Option<Clip>>,
    /// Nobody waits for the answer any more, or labdeck stops.
    pub gone: &'a dyn Fn() -> bool,
    /// What the agent has decided this on.
    pub picture: &'a Picture,
}

/// Why the server was let go again without anything sent.
enum Not {
    Yet(String),
    Held,
}

impl Act<'_> {
    /// Whether the owner has kept their hands off since the picture, and nobody has stopped this.
    /// What they did in the second before it may not be in it yet.
    fn untouched(&self) -> R<()> {
        allowed(self.hands, self.gone)?;
        if self.hands.last_used().is_some_and(|ago| ago < self.picture.at.elapsed() + QUIET) {
            return Err(Stop::look("the owner has used the display since your last picture. Nothing was sent. Look at the new one and decide again"));
        }
        Ok(())
    }

    /// Whether, besides, the program's windows are those of the picture.
    pub fn still(&self, windows: &Windows) -> R<()> {
        self.untouched()?;
        if self.picture.holds(windows) {
            return Ok(());
        }
        Err(Stop::look(format!("the windows are no longer as in picture {}: one came, went or has another number. Nothing was sent", self.picture.id)))
    }

    /// Mouse work at points of the picture.
    pub fn pointer(&self, points: &[(i32, i32)], mods: &[String], what: Pointer) -> R<()> {
        let picture = self.picture;
        let mut at = Vec::new();
        for (x, y) in points {
            let (sx, sy) = picture.on_screen(*x, *y)?;
            let seen = picture.top_at(sx, sy).ok_or_else(|| Stop::new(format!("there is no window at {x},{y} in picture {}", picture.id)))?;
            at.push((sx, sy, seen));
        }
        let keymap = Keymap::read(&self.open()?)?;
        let mods = mods.iter().map(|name| modifier(&keymap, name)).collect::<R<Vec<u8>>>()?;
        let check = |windows: &Windows| {
            for (sx, sy, seen) in &at {
                let same = windows.by_id(seen.id).is_some_and(|now| now.same_place(seen));
                if !same || windows.top_at(picture.program, *sx, *sy).map(|w| w.id) != Some(seen.id) {
                    return Err(Stop::look(format!("the windows are no longer as in picture {}. Nothing was sent. Look at the new picture and give its coordinates", picture.id)));
                }
            }
            Ok(at.iter().map(|(sx, sy, seen)| (*sx as i16, *sy as i16, seen.id)).collect())
        };
        let (sx, sy, target) = (at[0].0 as i16, at[0].1 as i16, at[0].2);
        let held = Held::mark(self.workspace)?;
        let slow = what == Pointer::Drag { slow: true };
        let (x, order, ()) = self.with_server(slow, check, |x, windows, _| {
            // A button can become another one without a new window.
            let place = (at[0].0, at[0].1);
            let presses = matches!(what, Pointer::Click { .. } | Pointer::Drag { .. });
            let moves = picture.moving.is_some_and(|(mx, my)| mx.abs_diff(place.0).max(my.abs_diff(place.1)) < NEAR);
            if presses && !moves && !picture.same_at(x, windows, place.0, place.1) {
                return Err(Stop { moving: Some(place), ..Stop::look(format!("what is shown at that place has changed since picture {}. Nothing was sent. If the new picture still has there what you want, do it again", picture.id)) });
            }
            // As the click of a person: the window gets the keyboard, unless a program has it.
            if target.kind != Kind::Menu && focused(x, windows)?.is_none() {
                x.c.set_input_focus(InputFocus::PARENT, target.id, CURRENT_TIME)?.ignore_error();
            }
            held.down.set(true);
            for key in &mods {
                fake(x, KEY_PRESS_EVENT, *key)?;
            }
            go(x, sx, sy)?;
            match what {
                Pointer::Move => {}
                Pointer::Click { button, times } => {
                    for _ in 0..times {
                        press(x, button)?;
                    }
                }
                Pointer::Scroll { dx, dy } => {
                    for (steps, less, more) in [(dy, 4, 5), (dx, 6, 7)] {
                        for _ in 0..steps.abs() {
                            press(x, if steps < 0 { less } else { more })?;
                        }
                    }
                }
                Pointer::Drag { slow } => {
                    fake(x, BUTTON_PRESS_EVENT, 1)?;
                    if !slow {
                        for pair in at.windows(2) {
                            for step in 1..=12 {
                                let (px, py) = between(&pair[0], &pair[1], step, 12);
                                go(x, px, py)?;
                            }
                        }
                        fake(x, BUTTON_RELEASE_EVENT, 1)?;
                    }
                }
            }
            if !slow {
                for key in mods.iter().rev() {
                    fake(x, KEY_RELEASE_EVENT, *key)?;
                }
            }
            Ok(())
        })?;
        if slow {
            let mut from = (sx, sy);
            for pair in at.windows(2) {
                for step in 1..=SLOW_STEPS {
                    std::thread::sleep(SLOW_STEP);
                    let to = between(&pair[0], &pair[1], step, SLOW_STEPS);
                    self.drag_on(&x, &held, &mods, order.as_ref(), from, Some(to))?;
                    from = to;
                }
            }
            std::thread::sleep(SLOW_STEP);
            self.drag_on(&x, &held, &mods, order.as_ref(), from, None)?;
        }
        held.down.set(false);
        Ok(())
    }

    /// One step of a slow drag, or its end. The button is up before anything else happens
    /// when the owner comes, pauses, or nobody waits for the drag any more.
    fn drag_on(&self, x: &X, held: &Held, mods: &[u8], order: Option<&Stack>, from: (i16, i16), to: Option<(i16, i16)>) -> R<()> {
        x.limit(HOLD);
        x.c.grab_server()?;
        let (pointer, keys) = (x.c.query_pointer(x.root)?, x.c.query_keymap()?);
        let (pointer, keys) = (pointer.reply()?, keys.reply()?);
        let mut down: Vec<u8> = (8..=255).filter(|key| keys.keys[usize::from(key / 8)] & 1 << (key % 8) != 0).collect();
        down.retain(|key| !mods.contains(key));
        let why = if self.hands.paused() {
            Some("멈춤 상태 (paused): the owner has stopped you. Do nothing more and tell the owner")
        } else if (self.gone)() {
            Some("stopped")
        } else if (pointer.root_x, pointer.root_y) != from
            || u16::from(pointer.mask) & BUTTONS != u16::from(KeyButMask::BUTTON1)
            || !down.is_empty()
            || self.hands.last_used().is_some_and(|ago| ago < QUIET)
        {
            Some("the owner took the mouse or the keyboard")
        } else {
            None
        };
        if let (None, Some((px, py))) = (why, to) {
            go(x, px, py)?;
        } else {
            fake(x, BUTTON_RELEASE_EVENT, 1)?;
            for key in mods.iter().rev() {
                fake(x, KEY_RELEASE_EVENT, *key)?;
            }
            if let Some(order) = order {
                put_back(x, order)?;
            }
        }
        x.c.ungrab_server()?;
        x.c.sync()?;
        x.limit(PATIENCE);
        held.down.set(why.is_none() && to.is_some());
        match why {
            Some(why) => Err(Stop::look(format!("{why}: the drag ended on its way and the button is released"))),
            None => Ok(()),
        }
    }

    /// Text or a key for a window of the picture.
    pub fn keys(&self, target: &Win, keys: &Keys) -> R<()> {
        let held = Held::mark(self.workspace)?;
        let (_, _, sent) = self.with_server(false, |windows| there(windows, target), |x, windows, mask| {
            let keymap = Keymap::read(x)?;
            let strokes = match keys {
                Keys::Chord(_) if mask & LAYOUT != 0 => return Err(Stop::look("the keyboard has another layout just now, in which this would be another key. Nothing was sent. Use the mouse, or ask the owner to switch the layout")),
                Keys::Chord(chord) if mask & LOCK != 0 && matches!(chord.as_bytes(), [letter] if letter.is_ascii_alphabetic()) => {
                    return Err(Stop::look("caps lock is on, so this would be another key. Nothing was sent. Use the mouse, or ask the owner to switch it off"));
                }
                Keys::Chord(chord) => vec![keymap.chord(chord)?],
                // Caps lock or a second layout would make other letters of the same keys.
                Keys::Text(text) if text.chars().count() > TYPED || mask & (LOCK | LAYOUT) != 0 => return Ok(false),
                Keys::Text(text) => match text.chars().map(|c| keymap.stroke(character(c))).collect::<Option<Vec<_>>>() {
                    Some(strokes) => strokes,
                    None => return Ok(false),
                },
            };
            lend(x, &held, windows, target.id, &strokes)?;
            Ok(true)
        })?;
        if let (false, Keys::Text(text)) = (sent, keys) {
            self.paste(&held, target, text)?;
        }
        held.down.set(false);
        Ok(())
    }

    /// Text by the clipboard. The owner's page uses it too: composed Hangul goes to a program as
    /// a text on the clipboard and Ctrl+V a moment later. So it is taken only after a quiet
    /// second, and gives the agent's text to this one program, for this one paste.
    fn paste(&self, held: &Held, target: &Win, text: &str) -> R<()> {
        let terminal = target.class.to_lowercase().contains("term");
        let chord = if terminal { "shift+insert" } else { "ctrl+v" };
        for _ in 0..3 {
            self.untouched()?;
            let quiet = || self.untouched().is_ok();
            let Some(clip) = Clip::offer(self.workspace, text, terminal, target.pid, quiet)? else { continue };
            let sending = self.with_server(false, |windows| there(windows, target), |x, windows, _| {
                // The owner has copied something since.
                if !clip.arm(x)? {
                    return Ok(false);
                }
                lend(x, held, windows, target.id, &[Keymap::read(x)?.chord(chord)?]).map(|()| true)
            });
            let pasted = sending.map(|(_, _, pasted)| pasted);
            let sent = held.down.get();
            let taken = matches!(pasted, Ok(true)) && clip.taken();
            // One that is slow could still fetch it, and must not get the owner's text then.
            let over = !sent || taken || self.answers(target).unwrap_or(false);
            *lock(self.clip) = if over { clip.put_back() } else { None };
            if !pasted? {
                continue;
            }
            held.down.set(false);
            if !taken {
                return Err(Stop::look("the program did not take the pasted text: the place with the keyboard may not take text"));
            }
            return Ok(());
        }
        Err(Stop::look("the clipboard is in use by the owner or the display is slow. Nothing was sent. You can try again"))
    }

    /// Whether the program has worked off what it was sent.
    fn answers(&self, window: &Win) -> R<bool> {
        let x = self.open()?;
        let windows = x.windows()?;
        Ok(Watch::new(x, &windows, window.program)?.answers(window.id, Duration::from_secs(1))? == Some(true))
    }

    fn open(&self) -> R<X> {
        X::open(self.workspace.display, &self.workspace.xauthority, PATIENCE)
    }

    /// Holds the X server while `act` sends its events. `check` says of the windows as they
    /// are which of the program's must be on top at which points; it is asked again each time
    /// something moved. Gives the connection back, let go. With
    /// `stay` a program raised for this stays up, and the order to put back comes along.
    #[allow(clippy::type_complexity)]
    fn with_server<T>(&self, stay: bool, check: impl Fn(&Windows) -> R<Vec<(i16, i16, Window)>>, act: impl FnOnce(&X, &Windows, u16) -> R<T>) -> R<(X, Option<Stack>, T)> {
        let mut x = self.open()?;
        let start = Instant::now();
        loop {
            x.limit(PATIENCE);
            let windows = x.windows()?;
            self.still(&windows)?;
            let points = check(&windows)?;
            // Taken before the server is held: a pause that waits for this must not wait for that.
            let sending = self.hands.sending();
            x.limit(HOLD);
            x.c.grab_server()?;
            let looked = self.look(&x, &windows, &points);
            if let Ok(Ok((mask, raised))) = looked {
                let mut done = act(&x, &windows, mask);
                if raised && !(stay && done.is_ok()) {
                    done = put_back(&x, &windows.stack).and(done);
                }
                if x.c.ungrab_server().is_err() || x.c.sync().is_err() {
                    return Err(Stop::look("the display took too long and the action was cut off: it may have happened in part. Look before you go on"));
                }
                x.limit(PATIENCE);
                return done.map(|done| (x, (stay && raised).then_some(windows.stack), done));
            }
            let free = x.c.ungrab_server().is_ok() && x.c.sync().is_ok();
            let short = Duration::from_secs(3);
            let (why, patience) = match looked {
                // Nothing was sent yet, so it can be tried again.
                _ if !free => {
                    x = self.open()?;
                    ("the display is too slow".to_string(), short)
                }
                Err(e) => return Err(e),
                Ok(Err(Not::Held)) => ("the owner holds a key or a mouse button".to_string(), PATIENCE),
                Ok(Err(Not::Yet(why))) => (why, short),
                Ok(Ok(_)) => unreachable!("acted on above"),
            };
            if start.elapsed() > patience {
                return Err(Stop::look(format!("{why}. Nothing was sent")));
            }
            drop(sending);
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// With the server held: whether the action can be sent now. If so, the program is on top
    /// at the points; the second value tells whether it had to be raised for that.
    fn look(&self, x: &X, windows: &Windows, points: &[(i16, i16, Window)]) -> R<Result<(u16, bool), Not>> {
        let program = self.picture.program;
        let (pointer, keys) = (x.c.query_pointer(x.root)?, x.c.query_keymap()?);
        let (pointer, keys) = (pointer.reply()?, keys.reply()?);
        let mask = u16::from(pointer.mask);
        let modifiers = u16::from(KeyButMask::SHIFT | KeyButMask::CONTROL | KeyButMask::MOD1 | KeyButMask::MOD4);
        if mask & (BUTTONS | modifiers) != 0 || keys.keys.iter().any(|byte| *byte != 0) {
            // The page that pressed it is gone, and xpra has left it down.
            if !self.hands.watched() {
                up(x, &pointer, &keys)?;
            }
            return Ok(Err(Not::Held));
        }
        if x.stack()? != windows.stack {
            return Ok(Err(Not::Yet("the windows keep moving".into())));
        }
        // While a menu or a password window holds the mouse or the keyboard, everything goes to it.
        // A menu of the program's own is one that the agent has seen: it is in the picture.
        if taken(x)? {
            let menu = |own: bool| windows.list.iter().find(|w| w.kind == Kind::Menu && (w.program == program) == own);
            match (menu(false), menu(true)) {
                (Some(menu), _) => return Ok(Err(Not::Yet(format!("{} has a menu open, which would get this", menu.program_name())))),
                (None, None) => return Ok(Err(Not::Yet("a window that holds the keyboard or the mouse, as password windows do, would get this".into()))),
                (None, Some(_)) => {}
            }
        }
        self.untouched()?;
        let covered = || -> R<bool> {
            for (px, py, id) in points {
                let top = x.c.translate_coordinates(x.root, x.root, *px, *py)?.reply()?.child;
                if windows.by_id(*id).map(|w| w.frame) != Some(top) {
                    return Ok(true);
                }
            }
            Ok(false)
        };
        if !covered()? {
            return Ok(Ok((mask, false)));
        }
        raise(x, windows.stack.iter().filter(|placed| windows.of(program).any(|w| w.shown && w.frame == placed.window)))?;
        if covered()? {
            put_back(x, &windows.stack)?;
            return Ok(Err(Not::Yet("something that cannot be moved away covers the point".into())));
        }
        Ok(Ok((mask, true)))
    }
}

/// That a window for keys is on the screen; it need not be on top anywhere.
fn there(windows: &Windows, target: &Win) -> R<Vec<(i16, i16, Window)>> {
    match windows.by_id(target.id) {
        Some(window) if window.shown => Ok(Vec::new()),
        _ => Err(Stop::look("the window to type into is not there any more. Nothing was sent")),
    }
}

/// Whether somebody holds the keyboard or the mouse. Asked for with a window that is not on the
/// screen, neither is ever given to us, so no program notices.
fn taken(x: &X) -> R<bool> {
    let hidden = x.c.generate_id()?;
    x.c.create_window(COPY_DEPTH_FROM_PARENT, hidden, x.root, 0, 0, 1, 1, 0, WindowClass::INPUT_ONLY, 0, &CreateWindowAux::new())?.ignore_error();
    let mouse = x.c.grab_pointer(false, hidden, EventMask::NO_EVENT, GrabMode::ASYNC, GrabMode::ASYNC, NONE, NONE, CURRENT_TIME)?;
    let keyboard = x.c.grab_keyboard(false, hidden, CURRENT_TIME, GrabMode::ASYNC, GrabMode::ASYNC)?;
    let free = mouse.reply()?.status == GrabStatus::NOT_VIEWABLE && keyboard.reply()?.status == GrabStatus::NOT_VIEWABLE;
    x.c.destroy_window(hidden)?.ignore_error();
    Ok(!free)
}

fn between(from: &(i32, i32, &Win), to: &(i32, i32, &Win), step: i32, steps: i32) -> (i16, i16) {
    ((from.0 + (to.0 - from.0) * step / steps) as i16, (from.1 + (to.1 - from.1) * step / steps) as i16)
}

/// Puts windows on top, one after the other. A request for a window of xpra's own would go to
/// xpra, unless the window counts for that moment as one that no window manager looks after.
fn raise<'a>(x: &X, windows: impl Iterator<Item = &'a Placed>) -> R<()> {
    let unmanaged = |yes: bool| ChangeWindowAttributesAux::new().override_redirect(u32::from(yes));
    for placed in windows {
        if !placed.popup {
            x.c.change_window_attributes(placed.window, &unmanaged(true))?.ignore_error();
        }
        x.c.configure_window(placed.window, &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE))?.ignore_error();
        if !placed.popup {
            x.c.change_window_attributes(placed.window, &unmanaged(false))?.ignore_error();
        }
    }
    Ok(())
}

/// The windows in the order they had; those that came since stay over them.
fn put_back(x: &X, order: &Stack) -> R<()> {
    let now = x.stack()?;
    let new = now.iter().filter(|placed| !order.iter().any(|old| old.window == placed.window));
    raise(x, order.iter().chain(new))
}

fn fake(x: &X, event: u8, detail: u8) -> R<()> {
    x.c.xtest_fake_input(event, detail, CURRENT_TIME, NONE, 0, 0, 0)?.ignore_error();
    Ok(())
}

fn go(x: &X, px: i16, py: i16) -> R<()> {
    x.c.xtest_fake_input(MOTION_NOTIFY_EVENT, 0, CURRENT_TIME, x.root, px, py, 0)?.ignore_error();
    Ok(())
}

fn press(x: &X, button: u8) -> R<()> {
    fake(x, BUTTON_PRESS_EVENT, button)?;
    fake(x, BUTTON_RELEASE_EVENT, button)
}

/// The program's window that has the keyboard; None when no program has it.
fn focused(x: &X, windows: &Windows) -> R<Option<Window>> {
    let mut at = x.c.get_input_focus()?.reply()?.focus;
    while at > 1 && at != x.root {
        if let Some(window) = windows.by_id(at) {
            return Ok(Some(window.id));
        }
        at = x.c.query_tree(at)?.reply()?.parent;
    }
    Ok(None)
}

/// Presses keys for a window. One that did not have the keyboard gets it for that long: xpra
/// remembers which window it gave it to, and what the owner types next would go astray. When
/// no program had it, the window keeps it.
fn lend(x: &X, held: &Held, windows: &Windows, target: Window, strokes: &[Vec<u8>]) -> R<()> {
    // An open menu of the program's has the keyboard, and would lose it.
    if taken(x)? {
        return strike(x, held, strokes);
    }
    let before = focused(x, windows)?;
    let old = x.c.get_input_focus()?.reply()?;
    if before != Some(target) {
        x.c.set_input_focus(InputFocus::PARENT, target, CURRENT_TIME)?.check()?;
    }
    strike(x, held, strokes)?;
    if before.is_some_and(|before| before != target) {
        x.c.set_input_focus(old.revert_to, old.focus, CURRENT_TIME)?.ignore_error();
    }
    Ok(())
}

fn strike(x: &X, held: &Held, strokes: &[Vec<u8>]) -> R<()> {
    held.down.set(true);
    for stroke in strokes {
        for key in stroke {
            fake(x, KEY_PRESS_EVENT, *key)?;
        }
        for key in stroke.iter().rev() {
            fake(x, KEY_RELEASE_EVENT, *key)?;
        }
    }
    Ok(())
}

/// A note on disk from before a button or key goes down until it is up again. The X server
/// keeps them down when their sender dies, so whoever finds the note lets everything go.
struct Held {
    workspace: Workspace,
    /// Something of ours may be down right now.
    down: Cell<bool>,
}

fn note(workspace: &Workspace) -> PathBuf {
    workspace.folder.join("held")
}

impl Held {
    fn mark(workspace: &Workspace) -> R<Held> {
        super::private_file(&note(workspace))?;
        Ok(Held { workspace: workspace.clone(), down: Cell::new(false) })
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        if self.down.get() {
            let _ = release(&self.workspace);
        } else {
            let _ = std::fs::remove_file(note(&self.workspace));
        }
    }
}

/// Lets go of what an action that ended badly may have left pressed, in this labdeck or in one
/// that was killed.
pub fn release(workspace: &Workspace) -> R<()> {
    let note = note(workspace);
    if note.exists() {
        let_go(workspace)?;
        std::fs::remove_file(note)?;
    }
    Ok(())
}

/// Releases every button and key that is down, whoever pressed it.
fn let_go(workspace: &Workspace) -> R<()> {
    let x = X::open(workspace.display, &workspace.xauthority, Duration::from_secs(2))?;
    up(&x, &x.c.query_pointer(x.root)?.reply()?, &x.c.query_keymap()?.reply()?)?;
    x.c.sync()?;
    Ok(())
}

/// The same when no page shows the display: what is down then is nobody's. Of a page that comes
/// just now nothing can arrive while the server is held.
pub fn nobodys(workspace: &Workspace, hands: &dyn Hands) -> R<()> {
    let x = X::open(workspace.display, &workspace.xauthority, HOLD)?;
    x.c.grab_server()?;
    let (pointer, keys) = (x.c.query_pointer(x.root)?, x.c.query_keymap()?);
    let (pointer, keys) = (pointer.reply()?, keys.reply()?);
    if !hands.watched() {
        up(&x, &pointer, &keys)?;
    }
    x.c.ungrab_server()?;
    x.c.sync()?;
    Ok(())
}

fn up(x: &X, pointer: &QueryPointerReply, keys: &QueryKeymapReply) -> R<()> {
    for button in (1..=5).filter(|button| u16::from(pointer.mask) & 0x80 << button != 0) {
        fake(x, BUTTON_RELEASE_EVENT, button)?;
    }
    for key in (8..=255u8).filter(|key| keys.keys[usize::from(key / 8)] & 1 << (key % 8) != 0) {
        fake(x, KEY_RELEASE_EVENT, key)?;
    }
    Ok(())
}

/// Which key makes which character.
struct Keymap {
    first: u8,
    wide: usize,
    symbols: Vec<u32>,
}

const SHIFT: u32 = 0xffe1;

impl Keymap {
    fn read(x: &X) -> R<Keymap> {
        let (first, last) = (x.c.setup().min_keycode, x.c.setup().max_keycode);
        let map = x.c.get_keyboard_mapping(first, last - first + 1)?.reply()?;
        Ok(Keymap { first, wide: map.keysyms_per_keycode.into(), symbols: map.keysyms })
    }

    /// The keys to press, in order: Shift too where the character needs it.
    fn stroke(&self, symbol: u32) -> Option<Vec<u8>> {
        for column in 0..2 {
            let found = self.symbols.chunks(self.wide).position(|key| key.get(column) == Some(&symbol));
            if let Some(key) = found.map(|i| self.first + i as u8) {
                return Some(if column == 1 { vec![self.stroke(SHIFT)?[0], key] } else { vec![key] });
            }
        }
        None
    }

    /// `ctrl+shift+s`: all of them, pressed one after the other.
    fn chord(&self, chord: &str) -> R<Vec<u8>> {
        // The last one may be the plus sign itself.
        let (mods, last) = match chord.strip_suffix('+') {
            Some(before) => (before.strip_suffix('+').unwrap_or(before), "+"),
            None => chord.rsplit_once('+').unwrap_or(("", chord)),
        };
        let mut keys = Vec::new();
        for name in mods.split('+').filter(|name| !name.is_empty()) {
            keys.push(modifier(self, name)?);
        }
        let symbol = named(last).ok_or_else(|| Stop::new(format!("no key is called {last:?}")))?;
        for key in self.stroke(symbol).ok_or_else(|| Stop::new(format!("the keyboard has no {last:?} now")))? {
            if !keys.contains(&key) {
                keys.push(key);
            }
        }
        Ok(keys)
    }
}

fn modifier(keymap: &Keymap, name: &str) -> R<u8> {
    let symbol = match name.trim().to_lowercase().as_str() {
        "ctrl" | "control" => 0xffe3,
        "shift" => SHIFT,
        "alt" => 0xffe9,
        "super" | "meta" => 0xffeb,
        _ => return Err(Stop::new(format!("{name:?} is not ctrl, shift, alt or super"))),
    };
    keymap.stroke(symbol).map(|keys| keys[0]).ok_or_else(|| Stop::new(format!("the keyboard has no {name} key")))
}

fn character(c: char) -> u32 {
    match c {
        '\n' | '\r' => 0xff0d,
        '\t' => 0xff09,
        c if (c as u32) < 256 => c as u32,
        c => 0x0100_0000 | c as u32,
    }
}

fn named(name: &str) -> Option<u32> {
    let mut letters = name.chars();
    if let (Some(one), None) = (letters.next(), letters.next()) {
        return Some(character(one));
    }
    let name = name.to_lowercase();
    if let Some(n) = name.strip_prefix('f').and_then(|n| n.parse::<u32>().ok()).filter(|n| (1..=12).contains(n)) {
        return Some(0xffbd + n);
    }
    Some(match name.as_str() {
        "enter" | "return" => 0xff0d,
        "tab" => 0xff09,
        "escape" | "esc" => 0xff1b,
        "backspace" => 0xff08,
        "delete" | "del" => 0xffff,
        "insert" => 0xff63,
        "home" => 0xff50,
        "end" => 0xff57,
        "left" => 0xff51,
        "up" => 0xff52,
        "right" => 0xff53,
        "down" => 0xff54,
        "pageup" => 0xff55,
        "pagedown" => 0xff56,
        "space" => 0x20,
        "plus" => u32::from('+'),
        "minus" => u32::from('-'),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keymap() -> Keymap {
        // Keys from 10 on: Shift, Control, s, =, plus on the shifted level.
        let keys = [[SHIFT, 0], [0xffe3, 0], [0x73, 0x53], [0x3d, 0x2b]];
        Keymap { first: 10, wide: 2, symbols: keys.concat() }
    }

    #[test]
    fn a_chord_presses_its_modifiers_first_and_shift_only_once() {
        let map = keymap();
        assert_eq!(map.chord("ctrl+s").unwrap(), [11, 12]);
        assert_eq!(map.chord("Ctrl+Shift+S").unwrap(), [11, 10, 12]);
        assert_eq!(map.chord("S").unwrap(), [10, 12]);
        assert_eq!(map.chord("+").unwrap(), [10, 13]);
        assert_eq!(map.chord("ctrl++").unwrap(), [11, 10, 13]);
        assert!(map.chord("ctrl+hello").is_err() && map.chord("s+s").is_err() && map.chord("f5").is_err());
        assert_eq!(map.stroke(character('한')), None);
    }
}
