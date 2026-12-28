//! A page asks with `confirm()`, `alert()` and `prompt()`, from a frame of another site as a review
//! page is in labdeck, and gets what is pressed in the real boxes. AppKit runs on the main thread
//! only, so this has no test harness.

#[cfg(not(target_os = "macos"))]
fn main() {}

#[cfg(target_os = "macos")]
fn main() {
    mac::run();
}

#[cfg(target_os = "macos")]
mod mac {
    use block2::RcBlock;
    use objc2::rc::Retained;
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSApplication, NSButton, NSTextField, NSView};
    use objc2_foundation::{NSRunLoop, NSRunLoopCommonModes, NSString, NSTimer};
    use objc2_web_kit::WKWebView;
    use std::cell::Cell;
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::time::Duration;
    use tauri::{WebviewUrl, WebviewWindowBuilder};

    const ASKS: &str = r#"<script>setTimeout(() => {
        const got = [confirm("first?"), confirm("second?"), alert("told") === undefined,
            prompt("name?", "a.txt"), prompt("other name?", "b.txt")];
        fetch("/got", { method: "POST", body: JSON.stringify(got) });
    }, 300)</script>"#;

    /// What each box says, the words its field starts with and is given, and the button pressed.
    const BOXES: [(&str, Option<(&str, &str)>, &str); 5] = [
        ("first?", None, "확인"),
        ("second?", None, "취소"),
        ("told", None, "확인"),
        ("name?", Some(("a.txt", "새 이름.txt")), "확인"),
        ("other name?", Some(("b.txt", "c.txt")), "취소"),
    ];
    const GOT: &str = r#"[true,false,true,"새 이름.txt",null]"#;

    pub fn run() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            listener
                .incoming()
                .for_each(|stream| answer(stream.unwrap(), port))
        });
        std::thread::spawn(|| {
            std::thread::sleep(Duration::from_secs(90));
            eprintln!("the page never sent what it got");
            std::process::exit(1);
        });

        tauri::Builder::default()
            .setup(move |app| {
                let url = format!("http://127.0.0.1:{port}/").parse().unwrap();
                let win =
                    WebviewWindowBuilder::new(app, "main", WebviewUrl::External(url)).build()?;
                win.with_webview(|view| {
                    // SAFETY: on macOS `inner` is the window's WKWebView, and this runs on the main thread.
                    labdeck_mac_lib::dialogs::install(unsafe {
                        &*view.inner().cast::<WKWebView>()
                    });
                })?;
                press_buttons();
                Ok(())
            })
            .run(tauri::generate_context!(test = true))
            .unwrap();
    }

    fn answer(mut stream: TcpStream, port: u16) {
        let mut request = Vec::new();
        let mut chunk = [0; 4096];
        loop {
            let n = stream.read(&mut chunk).unwrap_or(0);
            request.extend_from_slice(&chunk[..n]);
            let text = String::from_utf8_lossy(&request).into_owned();
            if let Some((head, body)) = text.split_once("\r\n\r\n") {
                if head.starts_with("POST /got") {
                    if body.ends_with(']') {
                        println!("the page got {body}");
                        std::process::exit(if body == GOT { 0 } else { 1 });
                    }
                } else {
                    let page = if head.starts_with("GET /asks") {
                        ASKS.to_string()
                    } else {
                        format!(r#"<iframe src="http://localhost:{port}/asks"></iframe>"#)
                    };
                    let head = "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nConnection: close";
                    let _ = write!(
                        stream,
                        "{head}\r\nContent-Length: {}\r\n\r\n{page}",
                        page.len()
                    );
                    return;
                }
            }
            if n == 0 {
                return;
            }
        }
    }

    /// Presses the button of each box as it comes. The timer also runs while a box is open.
    fn press_buttons() {
        let next = Cell::new(0);
        let look = RcBlock::new(move |_: std::ptr::NonNull<NSTimer>| {
            let mtm = MainThreadMarker::new().unwrap();
            let Some(view) = NSApplication::sharedApplication(mtm)
                .modalWindow()
                .and_then(|w| w.contentView())
            else {
                return;
            };
            let Some((says, typing, press)) = BOXES.get(next.get()) else {
                return;
            };
            let (mut fields, mut buttons) = (Vec::new(), Vec::new());
            collect(&view, &mut fields, &mut buttons);
            if !fields
                .iter()
                .any(|field| field.stringValue().to_string() == *says)
            {
                return;
            }
            if let Some((from, to)) = typing {
                let field = fields
                    .iter()
                    .find(|field| field.isEditable())
                    .expect("a field to type in");
                assert_eq!(field.stringValue().to_string(), *from);
                field.setStringValue(&NSString::from_str(to));
            }
            let button = buttons
                .iter()
                .find(|button| button.title().to_string() == *press)
                .expect("the button");
            next.set(next.get() + 1);
            println!("box {says:?}: {press}");
            // SAFETY: an ordinary press, on the main thread.
            unsafe { button.performClick(None) };
        });
        // SAFETY: the timer is made and runs on the main thread.
        unsafe {
            let timer = NSTimer::timerWithTimeInterval_repeats_block(0.2, true, &look);
            NSRunLoop::mainRunLoop().addTimer_forMode(&timer, NSRunLoopCommonModes);
        }
    }

    fn collect(
        view: &NSView,
        fields: &mut Vec<Retained<NSTextField>>,
        buttons: &mut Vec<Retained<NSButton>>,
    ) {
        for child in view.subviews() {
            collect(&child, fields, buttons);
            match child.downcast::<NSButton>() {
                Ok(button) => buttons.push(button),
                Err(other) => fields.extend(other.downcast::<NSTextField>().ok()),
            }
        }
    }
}
