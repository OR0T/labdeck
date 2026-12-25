use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use x11rb::connection::Connection;
use x11rb::protocol::xproto::*;
use x11rb::protocol::xtest::ConnectionExt as _;
use x11rb::rust_connection::{DefaultStream, RustConnection};
use x11rb::wrapper::ConnectionExt as _;

/// The owner's side of a display: a connection that sends input as xpra does for the page.
pub struct Person {
    pub c: RustConnection,
    root: Window,
}

impl Person {
    pub fn on(display: u32, xauthority: &Path) -> Person {
        let stream = UnixStream::connect(format!("/tmp/.X11-unix/X{display}")).unwrap();
        let (stream, _) = DefaultStream::from_unix_stream(stream).unwrap();
        // The file has one entry, which ends with the key.
        let file = std::fs::read(xauthority).unwrap();
        let c = RustConnection::connect_to_stream_with_auth_info(stream, 0, b"MIT-MAGIC-COOKIE-1".to_vec(), file[file.len() - 16..].to_vec()).unwrap();
        let root = c.setup().roots[0].root;
        Person { c, root }
    }
    pub fn fake(&self, event: u8, detail: u8, x: i16, y: i16) {
        self.c.xtest_fake_input(event, detail, 0, self.root, x, y, 0).unwrap().check().unwrap();
    }
    pub fn go(&self, x: i16, y: i16) {
        self.fake(MOTION_NOTIFY_EVENT, 0, x, y);
    }
    pub fn click(&self, x: i16, y: i16, button: u8) {
        self.go(x, y);
        self.fake(BUTTON_PRESS_EVENT, button, 0, 0);
        self.fake(BUTTON_RELEASE_EVENT, button, 0, 0);
    }
    pub fn types(&self, text: &str) {
        for key in text.chars().map(|c| self.key(c)) {
            self.fake(KEY_PRESS_EVENT, key, 0, 0);
            self.fake(KEY_RELEASE_EVENT, key, 0, 0);
        }
    }
    /// Where the inside of a window is on the screen.
    pub fn at(&self, title: &str) -> (i16, i16) {
        let at = self.c.translate_coordinates(self.client(title), self.root, 0, 0).unwrap().reply().unwrap();
        (at.dst_x, at.dst_y)
    }
    pub fn buttons(&self) -> u16 {
        u16::from(self.c.query_pointer(self.root).unwrap().reply().unwrap().mask) & 0x1f00
    }
    pub fn keys_down(&self) -> bool {
        self.c.query_keymap().unwrap().reply().unwrap().keys.iter().any(|b| *b != 0)
    }
    /// The key of a letter, or of another symbol of X11's by its number.
    pub fn key(&self, symbol: impl Into<u32>) -> u8 {
        let symbol = symbol.into();
        let map = self.c.get_keyboard_mapping(8, 248).unwrap().reply().unwrap();
        8 + map.keysyms.chunks(map.keysyms_per_keycode.into()).position(|key| key[0] == symbol).unwrap() as u8
    }
    pub fn client(&self, title: &str) -> Window {
        let mut all = vec![self.root];
        while let Some(window) = all.pop() {
            let name = self.c.get_property(false, window, AtomEnum::WM_NAME, AtomEnum::ANY, 0, 100).unwrap().reply();
            if name.is_ok_and(|name| name.value == title.as_bytes()) {
                return window;
            }
            if let Ok(tree) = self.c.query_tree(window).unwrap().reply() {
                all.extend(tree.children);
            }
        }
        panic!("no window {title}");
    }
    /// The window's frame, and its place in the order from bottom to top.
    pub fn frame(&self, title: &str) -> (Window, usize) {
        let mut at = self.client(title);
        loop {
            let tree = self.c.query_tree(at).unwrap().reply().unwrap();
            if tree.parent == self.root {
                let all = self.c.query_tree(self.root).unwrap().reply().unwrap().children;
                return (at, all.iter().position(|w| *w == at).unwrap());
            }
            at = tree.parent;
        }
    }
    /// As xpra does it for the page.
    pub fn raise(&self, title: &str) {
        let frame = self.frame(title).0;
        let unmanaged = |yes| ChangeWindowAttributesAux::new().override_redirect(yes);
        self.c.change_window_attributes(frame, &unmanaged(1)).unwrap().check().unwrap();
        self.c.configure_window(frame, &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE)).unwrap().check().unwrap();
        self.c.change_window_attributes(frame, &unmanaged(0)).unwrap().check().unwrap();
    }
    pub fn place(&self, title: &str, x: i32, y: i32) {
        self.c.configure_window(self.client(title), &ConfigureWindowAux::new().x(x).y(y)).unwrap().check().unwrap();
        std::thread::sleep(Duration::from_millis(300));
    }
    pub fn focus(&self, title: &str) {
        self.c.set_input_focus(InputFocus::PARENT, self.client(title), 0u32).unwrap().check().unwrap();
        self.c.sync().unwrap();
    }

    /// The text on the clipboard, as a program gets it.
    pub fn clipboard(&self) -> Option<String> {
        self.selection("CLIPBOARD")
    }

    /// The same for `PRIMARY`, what somebody marked.
    pub fn selection(&self, name: &str) -> Option<String> {
        let atom = |name: &str| self.c.intern_atom(false, name.as_bytes()).unwrap().reply().unwrap().atom;
        let (selection, utf8, place) = (atom(name), atom("UTF8_STRING"), atom("TEST_TEXT"));
        let window = self.c.generate_id().unwrap();
        self.c.create_window(0, window, self.root, 0, 0, 1, 1, 0, WindowClass::INPUT_ONLY, 0, &CreateWindowAux::new()).unwrap();
        self.c.convert_selection(window, selection, utf8, place, 0u32).unwrap();
        self.c.flush().unwrap();
        let start = std::time::Instant::now();
        let mut answer = None;
        while answer.is_none() && start.elapsed() < Duration::from_secs(1) {
            match self.c.poll_for_event().unwrap() {
                Some(x11rb::protocol::Event::SelectionNotify(given)) if given.requestor == window => answer = Some(given.property != 0),
                Some(_) => {}
                None => std::thread::sleep(Duration::from_millis(1)),
            }
        }
        let text = (answer == Some(true)).then(|| String::from_utf8(self.c.get_property(true, window, place, AtomEnum::ANY, 0, 1000).unwrap().reply().unwrap().value).unwrap());
        self.c.destroy_window(window).unwrap();
        text
    }
}

/// The clipboard as the page has it: what the owner copied there is xpra's in the display.
pub struct Copied {
    c: Arc<RustConnection>,
    window: Window,
    clipboard: Atom,
    text: Arc<Mutex<String>>,
}

impl Copied {
    pub fn on(display: u32, xauthority: &Path) -> Copied {
        let Person { c, root } = Person::on(display, xauthority);
        let c = Arc::new(c);
        let window = c.generate_id().unwrap();
        c.create_window(0, window, root, 0, 0, 1, 1, 0, WindowClass::INPUT_ONLY, 0, &CreateWindowAux::new()).unwrap().check().unwrap();
        let atom = |name: &str| c.intern_atom(false, name.as_bytes()).unwrap().reply().unwrap().atom;
        let (clipboard, targets, utf8) = (atom("CLIPBOARD"), atom("TARGETS"), atom("UTF8_STRING"));
        let text: Arc<Mutex<String>> = Arc::default();
        let (serving, given) = (c.clone(), text.clone());
        std::thread::spawn(move || {
            while let Ok(event) = serving.wait_for_event() {
                let x11rb::protocol::Event::SelectionRequest(asked) = event else { continue };
                let property = if asked.target == targets {
                    serving.change_property32(PropMode::REPLACE, asked.requestor, asked.property, AtomEnum::ATOM, &[targets, utf8]).unwrap();
                    asked.property
                } else if asked.target == utf8 {
                    serving.change_property8(PropMode::REPLACE, asked.requestor, asked.property, utf8, given.lock().unwrap().as_bytes()).unwrap();
                    asked.property
                } else {
                    0
                };
                let (time, requestor, selection, target) = (asked.time, asked.requestor, asked.selection, asked.target);
                let answer = SelectionNotifyEvent { response_type: SELECTION_NOTIFY_EVENT, sequence: 0, time, requestor, selection, target, property };
                serving.send_event(false, requestor, EventMask::NO_EVENT, answer).unwrap();
                serving.flush().unwrap();
            }
        });
        Copied { c, window, clipboard, text }
    }

    pub fn copy(&self, text: &str) {
        *self.text.lock().unwrap() = text.to_string();
        self.c.set_selection_owner(self.window, self.clipboard, 0u32).unwrap().check().unwrap();
    }
}
