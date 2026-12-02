//! `/ws/term`: one pane, live, in both directions.

use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::extract::ws::{Message, WebSocket};
use axum::extract::{Query, State, WebSocketUpgrade};
use axum::response::Response;
use serde::Deserialize;
use serde_json::json;

use crate::app::AppState;
use crate::auth::Authed;
use crate::error::ApiError;
use crate::live::{self, Liveness};
use crate::tmux::control::{Event, Session, Subscription};
use crate::tmux::ids::{PaneId, SessionId, WindowId};
use crate::tmux::Tmux;

const COLS: std::ops::RangeInclusive<u32> = 20..=500;
const ROWS: std::ops::RangeInclusive<u32> = 5..=200;
/// How much output is put into one WebSocket frame.
const FRAME: usize = 64 * 1024;

#[derive(Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// The window is resized to the viewer's screen.
    Fit,
    /// The window keeps its size; the viewer scrolls.
    Native,
    /// One pane of a split window that is shown whole: the window is resized to the
    /// viewer's screen through any of its panes, and no pane is zoomed.
    Tile,
}

impl Mode {
    fn name(self) -> &'static str {
        match self {
            Mode::Fit => "fit",
            Mode::Native => "native",
            Mode::Tile => "tile",
        }
    }
}

struct Fit {
    viewers: usize,
    /// The pane labdeck zoomed, if it was labdeck that zoomed the window.
    zoomed: Option<PaneId>,
}

pub struct Registry {
    tmux: Tmux,
    sessions: Mutex<HashMap<SessionId, Arc<Session>>>,
    fits: tokio::sync::Mutex<HashMap<WindowId, Fit>>,
}

struct Place {
    session: SessionId,
    window: WindowId,
}

impl Registry {
    pub fn new(tmux: Tmux) -> Registry {
        Registry { tmux, sessions: Mutex::new(HashMap::new()), fits: tokio::sync::Mutex::new(HashMap::new()) }
    }

    async fn locate(&self, pane: &PaneId) -> Option<Place> {
        let format = "#{session_id} #{window_id}";
        let out = self.tmux.run(&["display-message", "-p", "-t", pane.as_str(), format]).await.ok()?;
        let mut parts = out.split_whitespace();
        Some(Place { session: parts.next()?.parse().ok()?, window: parts.next()?.parse().ok()? })
    }

    /// Subscribes under the lock that `release` takes, so a session is never stopped
    /// between being picked and being used.
    fn subscribe(&self, session: &SessionId, pane: &PaneId) -> Option<(Arc<Session>, Subscription)> {
        let mut sessions = self.sessions.lock().unwrap_or_else(|p| p.into_inner());
        if sessions.get(session).is_some_and(|s| !s.alive()) {
            sessions.remove(session);
        }
        let control = match sessions.get(session) {
            Some(control) => control.clone(),
            None => {
                let control = Session::start(&self.tmux, session.clone())
                    .map_err(|error| tracing::warn!(%error, "cannot start a tmux control client"))
                    .ok()?;
                sessions.insert(session.clone(), control.clone());
                control
            }
        };
        let subscription = control.subscribe(pane);
        Some((control, subscription))
    }

    fn release(&self, control: &Arc<Session>, pane: &PaneId, viewer: u64) {
        let mut sessions = self.sessions.lock().unwrap_or_else(|p| p.into_inner());
        control.unsubscribe(pane, viewer);
        if control.viewers() == 0 {
            if sessions.get(&control.id).is_some_and(|s| Arc::ptr_eq(s, control)) {
                sessions.remove(&control.id);
            }
            control.stop();
        }
    }

    async fn zoom_flag(&self, window: &WindowId) -> Option<bool> {
        let out = self.tmux.run(&["display-message", "-p", "-t", window.as_str(), "#{window_zoomed_flag}"]).await.ok()?;
        Some(out.trim() == "1")
    }

    async fn toggle_zoom(&self, pane: &PaneId) {
        let _ = self.tmux.run(&["resize-pane", "-Z", "-t", pane.as_str()]).await;
    }

    /// A split window is zoomed onto the pane being watched, so the pane gets the whole screen.
    async fn enter_fit(&self, place: &Place, pane: &PaneId) {
        let mut fits = self.fits.lock().await;
        let fit = fits.entry(place.window.clone()).or_insert(Fit { viewers: 0, zoomed: None });
        fit.viewers += 1;
        // Read under the lock: a viewer that is leaving undoes its zoom under the same lock,
        // and a flag read before that would look like a zoom the user made.
        let format = "#{window_panes} #{window_zoomed_flag}";
        let Ok(out) = self.tmux.run(&["display-message", "-p", "-t", place.window.as_str(), format]).await else { return };
        let Some((panes, zoomed)) = out.trim().split_once(' ') else { return };
        if panes.parse::<u32>().map_or(true, |count| count < 2) {
            return;
        }
        let zoomed = zoomed == "1";
        match &fit.zoomed {
            Some(current) if current == pane => {}
            Some(_) => {
                // Zoomed by labdeck onto another pane of this window: move the zoom.
                self.toggle_zoom(pane).await;
                if self.zoom_flag(&place.window).await == Some(false) {
                    self.toggle_zoom(pane).await;
                }
                fit.zoomed = Some(pane.clone());
            }
            None if !zoomed => {
                self.toggle_zoom(pane).await;
                fit.zoomed = Some(pane.clone());
            }
            None => {} // the user zoomed it; leave it alone
        }
    }

    async fn leave_fit(&self, window: &WindowId) {
        let mut fits = self.fits.lock().await;
        let Some(fit) = fits.get_mut(window) else { return };
        fit.viewers = fit.viewers.saturating_sub(1);
        if fit.viewers > 0 {
            return;
        }
        let zoomed = fits.remove(window).and_then(|fit| fit.zoomed);
        if let Some(pane) = zoomed {
            if self.zoom_flag(window).await == Some(true) {
                self.toggle_zoom(&pane).await;
            }
        }
    }

    /// Undoes every zoom labdeck made. Called when the server stops.
    pub async fn shutdown(&self) {
        let mut fits = self.fits.lock().await;
        for (window, fit) in fits.drain() {
            if let Some(pane) = fit.zoomed {
                if self.zoom_flag(&window).await == Some(true) {
                    self.toggle_zoom(&pane).await;
                }
            }
        }
        let sessions: Vec<Arc<Session>> =
            self.sessions.lock().unwrap_or_else(|p| p.into_inner()).drain().map(|(_, s)| s).collect();
        for session in sessions {
            session.stop();
        }
    }
}

#[derive(Deserialize)]
pub struct Params {
    pane: PaneId,
    mode: Mode,
    cols: Option<u32>,
    rows: Option<u32>,
}

pub async fn socket(
    State(state): State<AppState>,
    Authed(device): Authed,
    params: Result<Query<Params>, axum::extract::rejection::QueryRejection>,
    upgrade: WebSocketUpgrade,
) -> Result<Response, ApiError> {
    let Query(params) = params.map_err(|_| ApiError::bad_request("bad_request", "pane 또는 mode가 올바르지 않습니다."))?;
    Ok(upgrade.on_upgrade(move |socket| serve(state, socket, params, device.id)))
}

async fn send_closed(socket: &mut WebSocket, reason: &str) {
    let _ = socket.send(Message::Text(json!({"type": "closed", "reason": reason}).to_string().into())).await;
}

fn valid_size(cols: u32, rows: u32) -> bool {
    COLS.contains(&cols) && ROWS.contains(&rows)
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
enum Incoming {
    Resize { cols: u32, rows: u32 },
}

async fn serve(state: AppState, mut socket: WebSocket, params: Params, device: i64) {
    let mut liveness = Liveness::new(&state, device);
    let registry = state.terminals.clone();
    let pane = params.pane;
    let Some(place) = registry.locate(&pane).await else {
        send_closed(&mut socket, "gone").await;
        return;
    };
    let fit = params.mode == Mode::Fit;
    let sizes = params.mode != Mode::Native;
    if fit {
        registry.enter_fit(&place, &pane).await;
    }
    let Some((control, mut subscription)) = registry.subscribe(&place.session, &pane) else {
        if fit {
            registry.leave_fit(&place.window).await;
        }
        send_closed(&mut socket, "gone").await;
        return;
    };
    if let (true, Some(cols), Some(rows)) = (sizes, params.cols, params.rows) {
        if valid_size(cols, rows) {
            control.resize(&place.window, cols, rows).await;
            // The screen was captured at the old size; take it again.
            registry.release_viewer_only(&control, &pane, subscription.id);
            subscription = control.subscribe(&pane);
        }
    }

    let reason = loop {
        tokio::select! {
            event = subscription.events.recv() => {
                if subscription.flags.lagged.load(Ordering::SeqCst) {
                    // Too much output for this connection. Skip what is queued and redraw.
                    tokio::time::sleep(Duration::from_millis(250)).await;
                    subscription = control.subscribe(&pane);
                    continue;
                }
                match event {
                    Some(Event::Screen { cols, rows, data }) => {
                        let reset = json!({"type": "reset", "cols": cols, "rows": rows, "mode": params.mode.name()});
                        if socket.send(Message::Text(reset.to_string().into())).await.is_err()
                            || socket.send(Message::Binary(data.into())).await.is_err()
                        {
                            break None;
                        }
                    }
                    Some(Event::Output(mut data)) => {
                        while data.len() < FRAME {
                            match subscription.events.try_recv() {
                                Ok(Event::Output(more)) => data.extend_from_slice(&more),
                                _ => break,
                            }
                        }
                        if socket.send(Message::Binary(data.into())).await.is_err() {
                            break None;
                        }
                    }
                    None => break Some("gone"),
                }
            }
            due = liveness.due() => {
                if !liveness.keep(due, &state, &mut socket).await {
                    break None;
                }
            }
            incoming = socket.recv() => {
                liveness.heard();
                match incoming {
                    Some(Ok(Message::Binary(bytes))) => control.input(&pane, &bytes),
                    Some(Ok(Message::Text(text))) => {
                        if let Some(pong) = live::answer(&text) {
                            if socket.send(pong).await.is_err() {
                                break None;
                            }
                        } else if let (true, Ok(Incoming::Resize { cols, rows })) = (sizes, serde_json::from_str(&text)) {
                            if valid_size(cols, rows) {
                                control.resize(&place.window, cols, rows).await;
                                registry.release_viewer_only(&control, &pane, subscription.id);
                                subscription = control.subscribe(&pane);
                            }
                        }
                    }
                    Some(Ok(Message::Close(_))) | Some(Err(_)) | None => break None,
                    Some(Ok(_)) => {}
                }
            }
        }
    };

    registry.release(&control, &pane, subscription.id);
    if fit {
        registry.leave_fit(&place.window).await;
    }
    if let Some(reason) = reason {
        send_closed(&mut socket, reason).await;
    }
}

impl Registry {
    /// Drops one viewer without stopping the control client, because the caller subscribes again at once.
    fn release_viewer_only(&self, control: &Arc<Session>, pane: &PaneId, viewer: u64) {
        control.unsubscribe(pane, viewer);
    }
}
