//! Text a keyboard cannot type goes into a program by the clipboard.
//!
//! The owner's page mirrors the clipboard of the display, and must not take the agent's text
//! for the owner's. So xpra, which asks for it on the page's behalf, is given no text at all,
//! only the name `application/x-labdeck-agent` in the list of what there is.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use x11rb::connection::Connection;
use x11rb::protocol::xproto::*;
use x11rb::protocol::Event;
use x11rb::wrapper::ConnectionExt as _;
use x11rb::{COPY_DEPTH_FROM_PARENT, CURRENT_TIME, NONE};

use super::x::X;
use super::act::HOLD;
use super::{Stop, Workspace, R};

const LONGEST: usize = 200_000;
const FOREVER: Duration = Duration::from_secs(1 << 25);

/// The clipboard while labdeck has it; dropped, it is empty.
pub struct Clip {
    x: Arc<X>,
    /// Each selection with the window that has it: with its window gone it is given up.
    selections: Vec<(Atom, Window)>,
    offered: Arc<Mutex<Offered>>,
}

struct Offered {
    text: String,
    /// The agent pastes now, and its program gets the text. Everybody else, and also that one
    /// before and after, gets what the owner had copied.
    pasting: bool,
    taken: Option<Instant>,
    /// What the owner had copied or marked before, in a program or in the page.
    before: Vec<(Atom, String)>,
}

impl Clip {
    /// Takes the clipboard for a text that the process `program` is to get. None: it cannot be had
    /// at this moment.
    pub fn offer(workspace: &Workspace, text: &str, primary: bool, program: Option<u32>, quiet: impl Fn() -> bool) -> R<Option<Clip>> {
        if text.len() > LONGEST {
            return Err(Stop::new("the text is too long to paste; write it to a file"));
        }
        let x = Arc::new(X::open(workspace.display, &workspace.xauthority, Duration::from_secs(10))?);
        let xpra = x.xpra_pid();
        let (mut selections, mut owners, mut before) = (Vec::new(), Vec::new(), Vec::new());
        for selection in [Some(x.atoms.CLIPBOARD), primary.then_some(AtomEnum::PRIMARY.into())].into_iter().flatten() {
            let window = x.c.generate_id()?;
            x.c.create_window(COPY_DEPTH_FROM_PARENT, window, x.root, -10, -10, 1, 1, 0, WindowClass::INPUT_ONLY, 0, &CreateWindowAux::new())?.check()?;
            x.c.change_property8(PropMode::REPLACE, window, AtomEnum::WM_NAME, AtomEnum::STRING, b"labdeck-agent")?;
            let owner = x.c.get_selection_owner(selection)?.reply()?.owner;
            before.extend(kept(&x, window, selection, owner, xpra)?.map(|text| (selection, text)));
            selections.push((selection, window));
            owners.push(owner);
        }
        x.limit(HOLD);
        // What the page sent within the last second may not have reached the display yet, and
        // would be taken for an older copy then.
        let took = (|| -> R<bool> {
            x.c.grab_server()?;
            let mut free = quiet();
            for ((selection, _), owner) in selections.iter().zip(owners) {
                free &= x.c.get_selection_owner(*selection)?.reply()?.owner == owner;
            }
            for (selection, window) in selections.iter().filter(|_| free) {
                x.c.set_selection_owner(*window, *selection, CURRENT_TIME)?.ignore_error();
            }
            x.c.ungrab_server()?;
            x.c.sync()?;
            Ok(free)
        })();
        // Held for too long, the connection is closed, and the clipboard is empty as before a copy.
        if !took.unwrap_or(false) {
            return Ok(None);
        }
        x.limit(FOREVER);
        let offered = Arc::new(Mutex::new(Offered { text: text.to_string(), pasting: false, taken: None, before }));
        let (serving, giving) = (x.clone(), offered.clone());
        // As long as the connection is there. When somebody copies something else, what was marked
        // is still asked for here.
        std::thread::spawn(move || {
            while let Ok(event) = serving.c.wait_for_event() {
                if let Event::SelectionRequest(asked) = event {
                    let _ = give(&serving, &asked, xpra, program, &giving);
                }
            }
        });
        Ok(Some(Clip { x, selections, offered }))
    }

    /// From now on the program gets the text. Called while `x` holds the server, with the paste.
    /// False when the clipboard is somebody else's again.
    pub fn arm(&self, x: &X) -> R<bool> {
        for (selection, window) in &self.selections {
            if x.c.get_selection_owner(*selection)?.reply()?.owner != *window {
                return Ok(false);
            }
        }
        self.offered.lock().unwrap().pasting = true;
        Ok(true)
    }

    /// Waits until the program has fetched the text; false when it does not.
    pub fn taken(&self) -> bool {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(3) {
            // A program may ask twice for one paste.
            if self.offered.lock().unwrap().taken.is_some_and(|at| at.elapsed() > Duration::from_millis(100)) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        false
    }

    /// What was copied and marked before is there again, for as long as the clip given back is kept.
    pub fn put_back(self) -> Option<Clip> {
        let mut offered = self.offered.lock().unwrap();
        offered.pasting = false;
        for (_, window) in self.selections.iter().filter(|(selection, _)| !offered.before.iter().any(|(kept, _)| kept == selection)) {
            let _ = self.x.c.destroy_window(*window).map(|asked| asked.ignore_error());
        }
        let _ = self.x.c.flush();
        let kept = !offered.before.is_empty();
        drop(offered);
        kept.then_some(self)
    }
}

impl Drop for Clip {
    fn drop(&mut self) {
        self.x.limit(Duration::ZERO);
    }
}

/// The text of a selection, to be given to whoever asks after the paste. What the owner copied in
/// the browser is xpra's, and the page sends it only once: it would be gone for the programs. What
/// cannot be kept is not taken away.
fn kept(x: &X, window: Window, selection: Atom, owner: Window, xpra: Option<u32>) -> R<Option<String>> {
    if owner == NONE {
        return Ok(None);
    }
    let string = Atom::from(AtomEnum::STRING);
    for target in [x.atoms.UTF8_STRING, string] {
        x.c.convert_selection(window, selection, target, x.atoms.LABDECK_TOOL, CURRENT_TIME)?;
        x.c.flush()?;
        let start = Instant::now();
        let given = loop {
            match x.c.poll_for_event()? {
                Some(Event::SelectionNotify(answer)) => break answer.property != NONE,
                Some(_) => {}
                None if start.elapsed() > Duration::from_secs(1) && x.pid(owner) == xpra => return Ok(None),
                None if start.elapsed() > Duration::from_secs(1) => {
                    return Err(Stop::look("the program that has what the owner copied or marked does not answer, and a paste would lose that. Nothing was sent. Try again later"));
                }
                None => std::thread::sleep(Duration::from_millis(2)),
            }
        };
        if given {
            let text = x.c.get_property(true, window, x.atoms.LABDECK_TOOL, AtomEnum::ANY, 0, 1 << 18)?.reply()?;
            if text.type_ == target {
                return Ok(Some(if target == string { text.value.iter().map(|byte| char::from(*byte)).collect() } else { String::from_utf8_lossy(&text.value).into_owned() }));
            }
            break;
        }
    }
    // xpra has nothing when nothing was copied in the browser, and a program keeps the mark when what
    // was marked is gone.
    if x.pid(owner) == xpra || selection != x.atoms.CLIPBOARD {
        return Ok(None);
    }
    Err(Stop::look("what the owner copied is not a short text, and a paste would lose it. Nothing was sent. Ask the owner"))
}

fn give(x: &X, asked: &SelectionRequestEvent, xpra: Option<u32>, program: Option<u32>, offered: &Mutex<Offered>) -> R<()> {
    let atoms = &x.atoms;
    let asks = x.pid(asked.requestor);
    let for_the_page = xpra.is_some() && asks == xpra;
    let mut guard = offered.lock().unwrap();
    let offered = &mut *guard;
    let agents = offered.pasting && (program.is_none() || asks == program);
    let text = if agents { Some(&offered.text) } else { offered.before.iter().find(|(selection, _)| *selection == asked.selection).map(|(_, text)| text) };
    let property = if asked.property == NONE { asked.target } else { asked.property };
    let mut given = true;
    if asked.target == atoms.TARGETS && (for_the_page || text.is_some()) {
        let list: &[Atom] = if for_the_page { &[atoms.AGENT_PASTE] } else { &[atoms.TARGETS, atoms.UTF8_STRING, atoms.TEXT_PLAIN, AtomEnum::STRING.into()] };
        x.c.change_property32(PropMode::REPLACE, asked.requestor, property, AtomEnum::ATOM, list)?;
    } else if let Some(text) = text.filter(|text| !for_the_page && (asked.target == atoms.UTF8_STRING || asked.target == atoms.TEXT_PLAIN || (asked.target == Atom::from(AtomEnum::STRING) && text.is_ascii()))) {
        x.c.change_property8(PropMode::REPLACE, asked.requestor, property, asked.target, text.as_bytes())?;
        if agents {
            offered.taken = Some(Instant::now());
        }
    } else {
        given = false;
    }
    let answer = SelectionNotifyEvent {
        response_type: SELECTION_NOTIFY_EVENT,
        sequence: 0,
        time: asked.time,
        requestor: asked.requestor,
        selection: asked.selection,
        target: asked.target,
        property: if given { property } else { NONE },
    };
    x.c.send_event(false, asked.requestor, EventMask::NO_EVENT, answer)?;
    x.c.flush()?;
    Ok(())
}
