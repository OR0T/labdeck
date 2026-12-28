//! Windows shell. Keep browser and menu accelerators out of terminal input.
use super::*;
use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use windows_sys::Win32::{
    Foundation::{GetLastError, ERROR_ALREADY_EXISTS, WAIT_OBJECT_0},
    System::Threading::{CreateEventW, SetEvent, WaitForSingleObject, INFINITE},
};

pub const CONNECTION_SCREEN: &str = "http://tauri.localhost/index.html";
pub const MENU_GUIDE: &str = "windows_guide";

pub(super) fn return_to_setup(app: &AppHandle, state: &AppState) {
    let was_connected = state.loaded_url.lock().unwrap().take().is_some();
    if was_connected {
        if let Some(main) = app.get_webview_window("main") {
            let _ = main.navigate(Url::parse(CONNECTION_SCREEN).unwrap());
            let _ = main.set_title("labdeck");
        }
    }
}

#[tauri::command(async)]
pub fn show_windows_help(app: AppHandle) -> Result<(), String> {
    if let Some(guide) = app.get_webview_window("windows-help") {
        let _ = guide.unminimize();
        let _ = guide.show();
        return guide.set_focus().map_err(|e| e.to_string());
    }
    WebviewWindowBuilder::new(
        &app,
        "windows-help",
        WebviewUrl::App("windows-help.html".into()),
    )
    .title("labdeck · Windows 사용법")
    .inner_size(960.0, 730.0)
    .min_inner_size(400.0, 420.0)
    .center()
    .on_navigation(|url| {
        url.origin().ascii_serialization() == "http://tauri.localhost"
            && url.path() == "/windows-help.html"
    })
    .build()
    .map(|_| ())
    .map_err(|e| e.to_string())
}

pub fn acquire_instance() -> io::Result<Option<OwnedHandle>> {
    acquire(r"Local\dev.labdeck.windows.activate")
}

// A named auto-reset event both elects the first process and queues a request
// to show its window, including when the second launch happens during setup.
fn acquire(name: &str) -> io::Result<Option<OwnedHandle>> {
    let name: Vec<_> = name.encode_utf16().chain(Some(0)).collect();
    // SAFETY: null requests default security. The name is a live UTF-16 string.
    let raw = unsafe { CreateEventW(std::ptr::null(), 0, 0, name.as_ptr()) };
    if raw.is_null() {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: no intervening OS calls since CreateEventW.
    let existing = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    // SAFETY: the successful call returned an owned reference even on reopen.
    let event = unsafe { OwnedHandle::from_raw_handle(raw) };
    if existing {
        // SAFETY: the handle remains owned throughout the call.
        if unsafe { SetEvent(event.as_raw_handle()) } == 0 {
            return Err(io::Error::last_os_error());
        }
        return Ok(None);
    }
    Ok(Some(event))
}

pub fn listen_for_activation(event: OwnedHandle, app: AppHandle) {
    std::thread::spawn(move || {
        // SAFETY: this thread owns the event for the lifetime of the process.
        while unsafe { WaitForSingleObject(event.as_raw_handle(), INFINITE) } == WAIT_OBJECT_0 {
            if let Some(win) = app.get_webview_window("main") {
                let _ = win.unminimize();
                let _ = win.show();
                let _ = win.set_focus();
            }
        }
    });
}

pub(super) fn build_app_menu(
    app: &AppHandle,
    state: &Arc<AppState>,
) -> tauri::Result<tauri::menu::Menu<tauri::Wry>> {
    let status = MenuItemBuilder::with_id(
        MENU_CONN_STATUS,
        format_menu_status(&state.tunnel.snapshot()),
    )
    .enabled(false)
    .build(app)?;
    *state.status_menu_item.lock().unwrap() = Some(status.clone());
    let connection = SubmenuBuilder::new(app, "연결")
        .item(&status)
        .separator()
        .text(MENU_CONN_CHOOSE, "서버 선택 및 상태…")
        .text(MENU_CONN_RECONNECT, "다시 연결")
        .build()?;
    let view = SubmenuBuilder::new(app, "보기")
        .text(MENU_VIEW_RELOAD, "새로고침")
        .separator()
        .text(MENU_VIEW_ZOOM_RESET, "실제 크기")
        .text(MENU_VIEW_ZOOM_IN, "확대")
        .text(MENU_VIEW_ZOOM_OUT, "축소")
        .build()?;
    let label = state.updates.phase().label();
    let update = MenuItemBuilder::with_id(MENU_UPDATE, label).build(app)?;
    state.updates.attach(update.clone());
    let help = SubmenuBuilder::new(app, "도움말")
        .text(MENU_GUIDE, "Windows 사용법")
        .separator()
        .item(&update)
        .build()?;
    MenuBuilder::new(app)
        .item(&connection)
        .item(&view)
        .item(&help)
        .build()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn second_launch_wakes_the_first_instance() {
        let name = format!(r"Local\labdeck.test.{}", std::process::id());
        let event = acquire(&name).unwrap().unwrap();
        assert!(acquire(&name).unwrap().is_none());
        // SAFETY: event owns the handle for the duration of this non-blocking wait.
        assert_eq!(
            unsafe { WaitForSingleObject(event.as_raw_handle(), 0) },
            WAIT_OBJECT_0
        );
        drop(event);
        assert!(acquire(&name).unwrap().is_some());
    }

    #[test]
    fn disconnect_returns_to_webview2_while_unknown_schemes_stay_blocked() {
        let screen = Url::parse(CONNECTION_SCREEN).unwrap();
        assert_eq!(
            decide_navigation(&screen, None, false),
            NavigationDecision::AllowInWebview
        );
        assert_eq!(
            decide_navigation(&screen, None, true),
            NavigationDecision::Stay
        );
        let url = Url::parse("file:///C:/example.txt").unwrap();
        assert_eq!(
            decide_navigation(&url, Some(8770), true),
            NavigationDecision::Stay
        );
    }
}
