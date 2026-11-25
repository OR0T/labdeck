//! Pushes tmux changes to every open app over `/ws/events`.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::extract::ws::{Message, WebSocket};
use axum::extract::{State, WebSocketUpgrade};
use axum::response::Response;
use serde_json::json;
use tokio::sync::{broadcast, Notify};

use crate::app::AppState;
use crate::auth::Authed;
use crate::tmux::list;

const POLL: Duration = Duration::from_secs(2);

/// A ready-to-send JSON frame.
pub type Frame = Arc<str>;

pub struct Hub {
    sender: broadcast::Sender<Frame>,
    refresh: Notify,
    last_tmux: Mutex<Option<Frame>>,
}

impl Default for Hub {
    fn default() -> Self {
        Hub { sender: broadcast::channel(64).0, refresh: Notify::new(), last_tmux: Mutex::new(None) }
    }
}

impl Hub {
    pub fn subscribe(&self) -> broadcast::Receiver<Frame> {
        self.sender.subscribe()
    }

    pub fn publish(&self, frame: Frame) {
        let _ = self.sender.send(frame);
    }

    /// Asks for a fresh tmux listing now instead of at the next poll.
    pub fn refresh(&self) {
        self.refresh.notify_one();
    }

    fn listeners(&self) -> usize {
        self.sender.receiver_count()
    }
}

pub async fn tmux_frame(state: &AppState) -> Option<Frame> {
    match list::snapshot(&state.tmux).await {
        Ok(snapshot) => Some(json!({"type": "tmux", "snapshot": snapshot}).to_string().into()),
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
        let Some(frame) = tmux_frame(&state).await else { continue };
        let changed = {
            let mut last = state.hub.last_tmux.lock().unwrap_or_else(|p| p.into_inner());
            let changed = last.as_deref() != Some(&*frame);
            *last = Some(frame.clone());
            changed
        };
        if changed {
            state.hub.publish(frame);
        }
    }
}

pub async fn socket(State(state): State<AppState>, Authed(_): Authed, upgrade: WebSocketUpgrade) -> Response {
    upgrade.on_upgrade(move |socket| serve(state, socket))
}

async fn serve(state: AppState, mut socket: WebSocket) {
    let mut events = state.hub.subscribe();
    if let Some(frame) = tmux_frame(&state).await {
        *state.hub.last_tmux.lock().unwrap_or_else(|p| p.into_inner()) = Some(frame.clone());
        if socket.send(Message::Text(frame.to_string().into())).await.is_err() {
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
            incoming = socket.recv() => {
                match incoming {
                    Some(Ok(Message::Close(_))) | Some(Err(_)) | None => return,
                    Some(Ok(_)) => {}
                }
            }
        }
    }
}
