//! Pushes tmux changes to every open app over `/ws/events`.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::extract::ws::{Message, WebSocket};
use axum::extract::{State, WebSocketUpgrade};
use axum::response::Response;
use serde_json::json;
use tokio::sync::{broadcast, Notify};

use crate::app::AppState;
use crate::auth::Authed;
use crate::claude::transcript;
use crate::live::{self, Liveness};
use crate::tmux::ids::PaneId;
use crate::tmux::list;

const POLL: Duration = Duration::from_secs(2);
/// How often the transcripts of watched panes are checked for new lines.
const FOLLOW: Duration = Duration::from_millis(250);
const MAX_WATCHED: usize = 4;
/// The least time between two `programs` events.
const PROGRAMS: Duration = Duration::from_millis(300);

/// A ready-to-send JSON frame.
pub type Frame = Arc<str>;

pub struct Hub {
    sender: broadcast::Sender<Frame>,
    refresh: Notify,
    programs: Notify,
    last_tmux: Mutex<Option<Frame>>,
}

impl Default for Hub {
    fn default() -> Self {
        Hub { sender: broadcast::channel(64).0, refresh: Notify::new(), programs: Notify::new(), last_tmux: Mutex::new(None) }
    }
}

impl Hub {
    pub fn subscribe(&self) -> broadcast::Receiver<Frame> {
        self.sender.subscribe()
    }

    pub fn publish(&self, frame: Frame) {
        let _ = self.sender.send(frame);
    }

    /// Sends a tmux listing to every page when it is not the last one they had. Says whether it was sent.
    fn listed(&self, frame: Frame) -> bool {
        let mut last = self.last_tmux.lock().unwrap_or_else(|p| p.into_inner());
        let changed = last.as_deref() != Some(&*frame);
        if changed {
            *last = Some(frame.clone());
            self.publish(frame);
        }
        changed
    }

    /// Asks for a fresh tmux listing now instead of at the next poll.
    pub fn refresh(&self) {
        self.refresh.notify_one();
    }

    /// Something of the Programs screen changed. The pages are told, and ask for it themselves.
    pub fn programs(&self) {
        self.programs.notify_one();
    }

    fn listeners(&self) -> usize {
        self.sender.receiver_count()
    }
}

/// Tells the pages of changes on the Programs screen, several that come together once.
pub async fn programs(state: AppState) {
    loop {
        state.hub.programs.notified().await;
        state.hub.publish(json!({"type": "programs"}).to_string().into());
        tokio::time::sleep(PROGRAMS).await;
    }
}

pub async fn tmux_frame(state: &AppState) -> Option<Frame> {
    match list::snapshot(&state.tmux).await {
        Ok(mut snapshot) => {
            crate::claude::annotate(state, &mut snapshot).await;
            state.workspaces.look(&state.hub, &snapshot);
            Some(json!({"type": "tmux", "snapshot": snapshot}).to_string().into())
        }
        Err(error) => {
            tracing::warn!(%error, "cannot list tmux panes");
            None
        }
    }
}

/// Lists tmux every two seconds while someone is connected and sends the listing when it changed.
pub async fn poll(state: AppState) {
    loop {
        tokio::select! {
            _ = tokio::time::sleep(POLL) => {}
            _ = state.hub.refresh.notified() => {}
        }
        if state.hub.listeners() == 0 {
            continue;
        }
        if let Some(frame) = tmux_frame(&state).await {
            state.hub.listed(frame);
        }
    }
}

pub async fn socket(State(state): State<AppState>, Authed(device): Authed, upgrade: WebSocketUpgrade) -> Response {
    upgrade.on_upgrade(move |socket| serve(state, socket, device.id))
}

#[derive(serde::Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
enum Incoming {
    /// The panes whose conversations this app is showing.
    Watch { panes: Vec<PaneId> },
}

/// Where reading stopped in the transcript of a watched pane.
struct Follow {
    pane: PaneId,
    at: Option<(PathBuf, u64)>,
}

/// New conversation items of one watched pane, as a frame, if there are any.
/// Runs file I/O on the blocking pool so async worker threads stay free.
async fn follow(state: &AppState, watched: &mut Follow) -> Option<String> {
    let info = state.claude.info(&watched.pane)?;
    let path = info.located.transcript;
    if path.as_os_str().is_empty() {
        // Remember the pending thread so its first real rollout triggers a reset.
        watched.at = Some((path, 0));
        return None;
    }
    let known = watched.at.as_ref().filter(|(known, _)| *known == path).map(|(_, offset)| *offset);
    let reading = path.clone();
    let offset = match known {
        Some(offset) if tokio::task::spawn_blocking(move || transcript::goes_on(&reading, offset)).await.unwrap_or(true) => offset,
        // A session this connection has not followed yet: begin at its present end.
        _ => {
            // The pane went on with another session (after /clear or a resume), or its file was
            // written anew: what the app shows is the old one, so it is told to read again.
            let changed = watched.at.is_some();
            let reading = path.clone();
            let end = tokio::task::spawn_blocking(move || transcript::read_tail(&reading, None, 0).map(|page| page.end).unwrap_or(0))
                .await
                .unwrap_or(0);
            watched.at = Some((path, end));
            return changed.then(|| json!({"type": "conversation", "pane": watched.pane, "session_id": info.located.session_id, "reset": true, "items": []}).to_string());
        }
    };
    let reading = path.clone();
    let (items, next) = tokio::task::spawn_blocking(move || transcript::read_new(&reading, offset)).await.ok()?.ok()?;
    watched.at = Some((path, next));
    if items.is_empty() {
        return None;
    }
    Some(json!({"type": "conversation", "pane": watched.pane, "session_id": info.located.session_id, "items": items}).to_string())
}

async fn serve(state: AppState, mut socket: WebSocket, device: i64) {
    let mut liveness = Liveness::new(&state, device);
    let mut events = state.hub.subscribe();
    let mut watching: Vec<Follow> = Vec::new();
    let mut tick = tokio::time::interval(FOLLOW);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    if let Some(frame) = tmux_frame(&state).await {
        // One that every page is sent comes to this one with the others.
        if !state.hub.listed(frame.clone()) && socket.send(Message::Text(frame.to_string().into())).await.is_err() {
            return;
        }
    }
    loop {
        tokio::select! {
            event = events.recv() => {
                let frame = match event {
                    Ok(frame) => frame,
                    // This client fell behind; the current listing replaces what it missed.
                    Err(broadcast::error::RecvError::Lagged(_)) => match tmux_frame(&state).await {
                        Some(frame) => frame,
                        None => continue,
                    },
                    Err(broadcast::error::RecvError::Closed) => return,
                };
                if socket.send(Message::Text(frame.to_string().into())).await.is_err() {
                    return;
                }
            }
            due = liveness.due() => {
                if !liveness.keep(due, &state, &mut socket).await {
                    return;
                }
            }
            incoming = socket.recv() => {
                liveness.heard();
                match incoming {
                    Some(Ok(Message::Close(_))) | Some(Err(_)) | None => return,
                    Some(Ok(Message::Text(text))) => {
                        if let Some(pong) = live::answer(&text) {
                            if socket.send(pong).await.is_err() {
                                return;
                            }
                        } else if let Ok(Incoming::Watch { panes }) = serde_json::from_str(&text) {
                            let mut requested = Vec::with_capacity(MAX_WATCHED);
                            for pane in panes {
                                if !requested.contains(&pane) { requested.push(pane); }
                                if requested.len() == MAX_WATCHED { break; }
                            }
                            watching.retain(|w| requested.contains(&w.pane));
                            for pane in requested {
                                if !watching.iter().any(|w| w.pane == pane) {
                                    // Find its session now, so following starts from this moment.
                                    crate::claude::inspect(&state, &pane).await;
                                    // The app reads the talk itself meanwhile: what it already has read is where to go on.
                                    let mut watched = Follow { at: state.claude.just_read(device, &pane), pane };
                                    if watched.at.is_none() {
                                        follow(&state, &mut watched).await;
                                    }
                                    watching.push(watched);
                                }
                            }
                        }
                    }
                    Some(Ok(_)) => {}
                }
            }
            _ = tick.tick(), if !watching.is_empty() => {
                for watched in &mut watching {
                    if let Some(frame) = follow(&state, watched).await {
                        if socket.send(Message::Text(frame.into())).await.is_err() {
                            return;
                        }
                    }
                }
            }
        }
    }
}
