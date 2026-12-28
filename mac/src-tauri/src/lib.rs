#[cfg(not(windows))]
mod close;
mod config;
#[cfg(target_os = "macos")]
pub mod dialogs;
mod proxy;
mod ssh_config;
mod tunnel;
#[cfg_attr(windows, path = "windows_update.rs")]
mod update;
mod url_policy;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
mod windows_server;
#[cfg(windows)]
mod windows_ssh;

#[cfg(not(windows))]
use close::{Closing, OnClose};
use config::{load_config, save_config, AppConfig, DEFAULT_REMOTE_PORT};
use serde::Serialize;
use ssh_config::{read_default_ssh_hosts, SshHost};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, Weak};
#[cfg(not(windows))]
use tauri::menu::PredefinedMenuItem;
use tauri::menu::{MenuBuilder, MenuItem, MenuItemBuilder, SubmenuBuilder};
use tauri::webview::NewWindowResponse;
use tauri::{AppHandle, Emitter, Manager, RunEvent, Url, WebviewUrl, WebviewWindowBuilder, WindowEvent};
use tauri_plugin_opener::OpenerExt;
use tunnel::{TunnelManager, TunnelSnapshot, TunnelStatus};
use update::Updates;
use url_policy::{decide_navigation, decide_new_window, NavigationDecision, NewWindowDecision};
#[cfg(windows)]
use windows::build_app_menu;

const MENU_SETTINGS: &str = "settings";
const MENU_UPDATE: &str = "update";
const MENU_CONN_STATUS: &str = "conn_status";
const MENU_CONN_RECONNECT: &str = "conn_reconnect";
const MENU_CONN_CHOOSE: &str = "conn_choose";
const MENU_VIEW_RELOAD: &str = "view_reload";
const MENU_VIEW_ZOOM_RESET: &str = "view_zoom_reset";
const MENU_VIEW_ZOOM_IN: &str = "view_zoom_in";
const MENU_VIEW_ZOOM_OUT: &str = "view_zoom_out";

const EVENT_STATE_CHANGED: &str = "tunnel-state-changed";

struct AppState {
    config_dir: PathBuf,
    config: Mutex<AppConfig>,
    tunnel: TunnelManager,
    zoom: Mutex<f64>,
    loaded_url: Mutex<Option<String>>,
    status_menu_item: Mutex<Option<MenuItem<tauri::Wry>>>,
    updates: Arc<Updates>,
}

#[derive(Debug, Clone, Serialize)]
struct FullState {
    config: AppConfig,
    tunnel: TunnelSnapshot,
}

#[tauri::command]
fn get_state(state: tauri::State<'_, Arc<AppState>>) -> FullState {
    FullState {
        config: state.config.lock().unwrap().clone(),
        tunnel: state.tunnel.snapshot(),
    }
}

#[tauri::command]
fn list_ssh_hosts() -> Vec<SshHost> {
    read_default_ssh_hosts()
}

#[tauri::command]
fn connect_host(
    app: AppHandle,
    state: tauri::State<'_, Arc<AppState>>,
    host: String,
    remote_port: Option<u16>,
) -> Result<FullState, String> {
    let trimmed = host.trim().to_string();
    if trimmed.is_empty() {
        return Err("접속할 SSH 호스트를 입력해 주세요.".into());
    }
    let port = remote_port.unwrap_or(DEFAULT_REMOTE_PORT);
    #[cfg(windows)]
    windows_ssh::validate_target(&trimmed, port)?;
    let next_cfg = AppConfig {
        host: Some(trimmed.clone()),
        remote_port: port,
    };
    save_config(&state.config_dir, &next_cfg)?;
    *state.config.lock().unwrap() = next_cfg.clone();
    #[cfg(windows)]
    windows::return_to_setup(&app, &state);
    #[cfg(not(windows))]
    { *state.loaded_url.lock().unwrap() = None; }

    state.tunnel.connect(trimmed, port);

    // Ensure main window is visible if user triggered connect from Settings.
    if let Some(main_win) = app.get_webview_window("main") {
        let _ = main_win.show();
    }

    Ok(FullState {
        config: next_cfg,
        tunnel: state.tunnel.snapshot(),
    })
}

#[tauri::command]
fn reconnect(state: tauri::State<'_, Arc<AppState>>) {
    state.tunnel.reconnect();
}

#[tauri::command]
fn disconnect(app: AppHandle, state: tauri::State<'_, Arc<AppState>>) {
    state.tunnel.disconnect();
    *state.loaded_url.lock().unwrap() = None;
    if let Some(main_win) = app.get_webview_window("main") {
        #[cfg(windows)]
        let screen = windows::CONNECTION_SCREEN;
        #[cfg(not(windows))]
        let screen = "tauri://localhost/index.html";
        if let Ok(local) = Url::parse(screen) {
            let _ = main_win.navigate(local);
            #[cfg(windows)]
            let _ = main_win.set_title("labdeck");
        }
    }
}

#[cfg_attr(windows, tauri::command(async))]
#[cfg_attr(not(windows), tauri::command)]
fn open_settings_window(app: AppHandle) -> Result<(), String> {
    show_or_create_settings(&app)
}

fn format_menu_status(snap: &TunnelSnapshot) -> String {
    match snap.status {
        TunnelStatus::Idle => match &snap.host {
            Some(h) => format!("연결 안 됨 ({h})"),
            None => "서버 미설정".into(),
        },
        TunnelStatus::Connecting => match &snap.host {
            Some(h) => format!("연결 중: {h}…"),
            None => "연결 중…".into(),
        },
        TunnelStatus::Connected => match (&snap.host, snap.local_port) {
            (Some(h), Some(p)) if snap.shared_tunnel => {
                format!("연결됨: {h} (localhost:{p}, 기존 터널 공유)")
            }
            (Some(h), Some(p)) if snap.port_fallback => {
                format!("연결됨: {h} (localhost:{p}, 대체 포트)")
            }
            (Some(h), Some(p)) => format!("연결됨: {h} (localhost:{p})"),
            _ => "연결됨".into(),
        },
        TunnelStatus::Reconnecting => match &snap.host {
            Some(h) => format!("재연결 중: {h}…"),
            None => "재연결 중…".into(),
        },
        TunnelStatus::Error => match &snap.host {
            Some(h) => format!("오류: {h}"),
            None => "연결 오류".into(),
        },
    }
}

fn handle_tunnel_change(app: &AppHandle, state: &Arc<AppState>, snap: TunnelSnapshot) {
    #[cfg(windows)]
    if snap.status == TunnelStatus::Error {
        windows::return_to_setup(app, state);
    }
    if let Some(item) = state.status_menu_item.lock().unwrap().as_ref() {
        let _ = item.set_text(format_menu_status(&snap));
    }

    let payload = FullState {
        config: state.config.lock().unwrap().clone(),
        tunnel: snap.clone(),
    };
    let _ = app.emit(EVENT_STATE_CHANGED, &payload);

    if snap.status == TunnelStatus::Connected {
        if let Some(target_url) = snap.url.clone() {
            let should_navigate = {
                let mut loaded = state.loaded_url.lock().unwrap();
                if loaded.as_deref() != Some(target_url.as_str()) {
                    *loaded = Some(target_url.clone());
                    true
                } else {
                    false
                }
            };
            if should_navigate {
                if let Some(main_win) = app.get_webview_window("main") {
                    if let Ok(parsed) = Url::parse(&target_url) {
                        let _ = main_win.navigate(parsed);
                    }
                    let title = match (&snap.host, snap.local_port) {
                        (Some(h), Some(p)) if snap.port_fallback => {
                            format!("labdeck — {h} (:{p})")
                        }
                        (Some(h), _) => format!("labdeck — {h}"),
                        _ => "labdeck".into(),
                    };
                    let _ = main_win.set_title(&title);
                }
                // Close settings window automatically only if it isn't needed for a fallback notice
                if !snap.port_fallback {
                    if let Some(settings_win) = app.get_webview_window("settings") {
                        let _ = settings_win.close();
                    }
                }
            }
        }
    }
}

#[cfg(not(windows))]
fn build_app_menu(app: &AppHandle, state: &Arc<AppState>) -> tauri::Result<tauri::menu::Menu<tauri::Wry>> {
    let settings_item = MenuItemBuilder::with_id(MENU_SETTINGS, "설정…")
        .accelerator("CmdOrCtrl+,")
        .build(app)?;

    let update_item = MenuItemBuilder::with_id(MENU_UPDATE, state.updates.phase().label()).build(app)?;
    state.updates.attach(update_item.clone());

    let app_submenu = SubmenuBuilder::new(app, "labdeck")
        .item(&PredefinedMenuItem::about(app, Some("labdeck에 관하여"), None)?)
        .item(&update_item)
        .separator()
        .item(&settings_item)
        .separator()
        .item(&PredefinedMenuItem::services(app, None)?)
        .separator()
        .item(&PredefinedMenuItem::hide(app, Some("labdeck 가리기"))?)
        .item(&PredefinedMenuItem::hide_others(app, Some("기타 가리기"))?)
        .item(&PredefinedMenuItem::show_all(app, Some("모두 보기"))?)
        .separator()
        .item(&PredefinedMenuItem::quit(app, Some("labdeck 종료"))?)
        .build()?;

    let status_item = MenuItemBuilder::with_id(MENU_CONN_STATUS, format_menu_status(&state.tunnel.snapshot()))
        .enabled(false)
        .build(app)?;
    *state.status_menu_item.lock().unwrap() = Some(status_item.clone());

    let reconnect_item = MenuItemBuilder::with_id(MENU_CONN_RECONNECT, "다시 연결")
        .accelerator("CmdOrCtrl+Shift+R")
        .build(app)?;
    let choose_item = MenuItemBuilder::with_id(MENU_CONN_CHOOSE, "서버 선택 및 상태…")
        .build(app)?;

    let conn_submenu = SubmenuBuilder::new(app, "연결")
        .item(&status_item)
        .separator()
        .item(&reconnect_item)
        .item(&choose_item)
        .build()?;

    let edit_submenu = SubmenuBuilder::new(app, "편집")
        .item(&PredefinedMenuItem::undo(app, None)?)
        .item(&PredefinedMenuItem::redo(app, None)?)
        .separator()
        .item(&PredefinedMenuItem::cut(app, None)?)
        .item(&PredefinedMenuItem::copy(app, None)?)
        .item(&PredefinedMenuItem::paste(app, None)?)
        .item(&PredefinedMenuItem::select_all(app, None)?)
        .build()?;

    let reload_item = MenuItemBuilder::with_id(MENU_VIEW_RELOAD, "새로고침")
        .accelerator("CmdOrCtrl+R")
        .build(app)?;
    let zoom_reset = MenuItemBuilder::with_id(MENU_VIEW_ZOOM_RESET, "실제 크기")
        .accelerator("CmdOrCtrl+0")
        .build(app)?;
    let zoom_in = MenuItemBuilder::with_id(MENU_VIEW_ZOOM_IN, "확대")
        .accelerator("CmdOrCtrl+=")
        .build(app)?;
    let zoom_out = MenuItemBuilder::with_id(MENU_VIEW_ZOOM_OUT, "축소")
        .accelerator("CmdOrCtrl+-")
        .build(app)?;

    let view_submenu = SubmenuBuilder::new(app, "보기")
        .item(&reload_item)
        .separator()
        .item(&zoom_reset)
        .item(&zoom_in)
        .item(&zoom_out)
        .separator()
        .item(&PredefinedMenuItem::fullscreen(app, None)?)
        .build()?;

    let window_submenu = SubmenuBuilder::new(app, "윈도우")
        .item(&PredefinedMenuItem::minimize(app, None)?)
        .item(&PredefinedMenuItem::maximize(app, None)?)
        .separator()
        .item(&PredefinedMenuItem::close_window(app, None)?)
        .build()?;

    MenuBuilder::new(app)
        .item(&app_submenu)
        .item(&conn_submenu)
        .item(&edit_submenu)
        .item(&view_submenu)
        .item(&window_submenu)
        .build()
}

fn show_or_create_settings(app: &AppHandle) -> Result<(), String> {
    if let Some(existing) = app.get_webview_window("settings") {
        #[cfg(windows)]
        let _ = existing.unminimize();
        let _ = existing.show();
        let _ = existing.set_focus();
        return Ok(());
    }

    WebviewWindowBuilder::new(
        app,
        "settings",
        WebviewUrl::App("index.html#settings".into()),
    )
    .title("labdeck 설정")
    .inner_size(480.0, 560.0)
    .min_inner_size(420.0, 440.0)
    .center()
    .build()
    .map_err(|e| format!("failed to open settings window: {e}"))?;

    Ok(())
}

fn create_main_window(app: &AppHandle, state: &Arc<AppState>) -> tauri::Result<()> {
    let nav_app = app.clone();
    let nav_state = Arc::clone(state);
    let nw_app = app.clone();
    let nw_state = Arc::clone(state);

    let builder = WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
        .title("labdeck")
        .inner_size(1360.0, 880.0)
        .min_inner_size(420.0, 480.0)
        .center()
        .on_navigation(move |url| {
            let active_port = nav_state.tunnel.snapshot().local_port;
            let labdeck_shown = nav_state.loaded_url.lock().unwrap().is_some();
            match decide_navigation(url, active_port, labdeck_shown) {
                NavigationDecision::AllowInWebview => true,
                NavigationDecision::Stay => false,
                NavigationDecision::OpenExternalBrowser => {
                    let _ = nav_app.opener().open_url(url.as_str(), None::<&str>);
                    false
                }
            }
        })
        .on_new_window(move |url, _features| {
            let active_port = nw_state.tunnel.snapshot().local_port;
            match decide_new_window(&url, active_port) {
                NewWindowDecision::AllowPopup => NewWindowResponse::Allow,
                NewWindowDecision::OpenExternalBrowser => {
                    let _ = nw_app.opener().open_url(url.as_str(), None::<&str>);
                    NewWindowResponse::Deny
                }
                NewWindowDecision::Ignore => NewWindowResponse::Deny,
            }
        });
    // Let the page handle terminal shortcuts and HTML file drops in WebView2.
    #[cfg(windows)]
    let builder = builder
        .disable_drag_drop_handler()
        .browser_accelerator_keys(false);
    let win = builder.build()?;

    #[cfg(target_os = "macos")]
    win.with_webview(|view| {
        // SAFETY: on macOS `inner` is the window's WKWebView, and this runs on the main thread.
        dialogs::install(unsafe { &*view.inner().cast::<objc2_web_kit::WKWebView>() });
    })?;

    #[cfg(windows)]
    {
        let handle = app.clone();
        win.on_window_event(move |event| {
            if matches!(event, WindowEvent::CloseRequested { .. }) {
                // Closing the main window also closes a separate settings window.
                handle.exit(0);
            }
        });
    }
    #[cfg(not(windows))]
    hide_on_close(&win);
    Ok(())
}

// On macOS, clicking the red close button hides the main window instead of quitting.
#[cfg(not(windows))]
fn hide_on_close(win: &tauri::WebviewWindow) {
    let win_for_close = win.clone();
    let closing = Closing::default();
    win.on_window_event(move |event| match event {
        WindowEvent::CloseRequested { api, .. } => {
            api.prevent_close();
            let full_screen = win_for_close.is_fullscreen().unwrap_or(false);
            match closing.close_requested(full_screen) {
                OnClose::Hide => {
                    let _ = win_for_close.hide();
                }
                OnClose::LeaveFullScreen => {
                    let _ = win_for_close.set_fullscreen(false);
                }
            }
        }
        WindowEvent::Resized(_) => {
            let full_screen = win_for_close.is_fullscreen().unwrap_or(false);
            if closing.resized(full_screen) {
                let _ = win_for_close.hide();
            }
        }
        _ => {}
    });
}

fn apply_zoom(app: &AppHandle, state: &Arc<AppState>, delta: Option<f64>) {
    let next = {
        let mut z = state.zoom.lock().unwrap();
        *z = match delta {
            Some(d) => (*z + d).clamp(0.5, 2.5),
            None => 1.0,
        };
        *z
    };
    if let Some(main_win) = app.get_webview_window("main") {
        let _ = main_win.set_zoom(next);
    }
}

pub fn run() {
    #[cfg(windows)]
    let Some(activation) = windows::acquire_instance().expect("failed to register labdeck") else {
        return;
    };
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .setup(move |app| {
            let handle = app.handle().clone();
            let config_dir = handle
                .path()
                .app_config_dir()
                .unwrap_or_else(|_| PathBuf::from("."));
            let initial_cfg = load_config(&config_dir);
            #[cfg(windows)]
            let initial_cfg = match initial_cfg.host.as_deref() {
                Some(host) if windows_ssh::validate_target(host, initial_cfg.remote_port).is_err() =>
                    AppConfig::default(),
                _ => initial_cfg,
            };

            let state_holder: Arc<Mutex<Weak<AppState>>> = Arc::new(Mutex::new(Weak::new()));
            let holder_for_cb = Arc::clone(&state_holder);
            let app_for_cb = handle.clone();

            let tunnel = TunnelManager::new(Arc::new(move |snap| {
                let maybe_state = holder_for_cb.lock().unwrap().upgrade();
                if let Some(state) = maybe_state {
                    handle_tunnel_change(&app_for_cb, &state, snap);
                }
            }));

            let state = Arc::new(AppState {
                config_dir,
                config: Mutex::new(initial_cfg.clone()),
                tunnel,
                zoom: Mutex::new(1.0),
                loaded_url: Mutex::new(None),
                status_menu_item: Mutex::new(None),
                updates: Updates::new(),
            });
            *state_holder.lock().unwrap() = Arc::downgrade(&state);
            app.manage(Arc::clone(&state));

            let menu = build_app_menu(&handle, &state)?;
            app.set_menu(menu)?;

            create_main_window(&handle, &state)?;
            #[cfg(windows)]
            windows::listen_for_activation(activation, handle.clone());
            state.updates.watch(&handle);

            if let Some(host) = initial_cfg.host {
                state.tunnel.connect(host, initial_cfg.remote_port);
            }

            Ok(())
        })
        .on_menu_event(|app, event| {
            let state = app.state::<Arc<AppState>>();
            match event.id().as_ref() {
                #[cfg(windows)]
                windows::MENU_GUIDE => {
                    let handle = app.clone();
                    tauri::async_runtime::spawn_blocking(move || windows::show_windows_help(handle));
                }
                MENU_SETTINGS | MENU_CONN_CHOOSE => {
                    // WebView2 window creation must not block a synchronous UI callback.
                    #[cfg(windows)]
                    {
                        let handle = app.clone();
                        tauri::async_runtime::spawn_blocking(move || show_or_create_settings(&handle));
                    }
                    #[cfg(not(windows))]
                    let _ = show_or_create_settings(app);
                }
                MENU_UPDATE => {
                    if state.updates.clicked(app) {
                        state.tunnel.shutdown();
                        app.restart();
                    }
                }
                MENU_CONN_RECONNECT => {
                    state.tunnel.reconnect();
                }
                MENU_VIEW_RELOAD => {
                    if let Some(main_win) = app.get_webview_window("main") {
                        let _ = main_win.reload();
                    }
                }
                MENU_VIEW_ZOOM_RESET => apply_zoom(app, &state, None),
                MENU_VIEW_ZOOM_IN => apply_zoom(app, &state, Some(0.1)),
                MENU_VIEW_ZOOM_OUT => apply_zoom(app, &state, Some(-0.1)),
                _ => {}
            }
        })
        .invoke_handler(tauri::generate_handler![
            get_state,
            list_ssh_hosts,
            connect_host,
            reconnect,
            disconnect,
            open_settings_window,
            #[cfg(windows)]
            windows::show_windows_help,
            #[cfg(windows)]
            windows_server::check_windows_server
        ])
        .build(tauri::generate_context!())
        .expect("error while building labdeck");

    app.run(|app_handle, event| match event {
        #[cfg(target_os = "macos")]
        RunEvent::Reopen { .. } => {
            if let Some(main_win) = app_handle.get_webview_window("main") {
                let _ = main_win.show();
                let _ = main_win.set_focus();
            }
        }
        RunEvent::ExitRequested { .. } | RunEvent::Exit => {
            if let Some(state) = app_handle.try_state::<Arc<AppState>>() {
                state.tunnel.shutdown();
            }
        }
        _ => {}
    });
}
