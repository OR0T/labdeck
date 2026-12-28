//! What every open WebSocket is held to: its device stays signed in, and the other end answers.

use std::time::Duration;

use axum::extract::ws::{CloseFrame, Message, WebSocket};
use tokio::sync::watch;
use tokio::time::{Instant, Interval, MissedTickBehavior};

use crate::app::AppState;
use crate::auth;

/// The close code that tells the app its session is over, so it shows the sign-in screen.
pub const SIGNED_OUT: u16 = 4401;
/// A socket that has sent nothing for this many ping periods is taken to be dead.
const SILENT_PERIODS: u32 = 3;

pub struct Liveness {
    device: i64,
    sign_outs: watch::Receiver<u64>,
    tick: Interval,
    heard: Instant,
    limit: Duration,
}

impl Liveness {
    pub fn new(state: &AppState, device: i64) -> Liveness {
        let period = state.config.ping;
        let mut tick = tokio::time::interval_at(Instant::now() + period, period);
        tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
        Liveness { device, sign_outs: state.sign_outs.subscribe(), tick, heard: Instant::now(), limit: period * SILENT_PERIODS }
    }

    /// Call for every frame that arrives, pongs included.
    pub fn heard(&mut self) {
        self.heard = Instant::now();
    }

    /// Sends a frame. False when the socket is gone, or takes nothing for as long as it may be
    /// silent: until this ends nothing else about the socket is looked at.
    pub async fn send(&self, socket: &mut WebSocket, frame: Message) -> bool {
        matches!(tokio::time::timeout(self.limit, socket.send(frame)).await, Ok(Ok(())))
    }

    /// Waits until the socket is due a look: a ping period passed, or a device was signed out.
    pub async fn due(&mut self) -> Due {
        tokio::select! {
            _ = self.sign_outs.changed() => Due::SignOut,
            _ = self.tick.tick() => Due::Ping,
        }
    }

    /// Does what is due. Returns false when the socket has to go; it has then been told
    /// why if it can still be told anything.
    pub async fn keep(&mut self, due: Due, state: &AppState, socket: &mut WebSocket) -> bool {
        if due == Due::Ping {
            if self.heard.elapsed() > self.limit {
                return false;
            }
            // The protocol ping is answered by the browser itself; the text frame is
            // for the page, which cannot see protocol pings and needs a sign of life.
            if !self.send(socket, Message::Ping(Default::default())).await || !self.send(socket, Message::Text(r#"{"type":"ping"}"#.into())).await {
                return false;
            }
        }
        // Checked on every ping as well, which also counts the open socket as use of the session.
        if auth::device_signed_in(state, self.device) {
            return true;
        }
        let frame = CloseFrame { code: SIGNED_OUT, reason: "signed out".into() };
        let _ = socket.send(Message::Close(Some(frame))).await;
        false
    }
}

/// The answer to a ping from the page, which asks when it is shown again: the way here may have
/// died while it was hidden, and only an answer on this socket says it did not.
pub fn answer(text: &str) -> Option<Message> {
    let asked: serde_json::Value = serde_json::from_str(text).ok()?;
    (asked["type"] == "ping").then(|| Message::Text(r#"{"type":"pong"}"#.into()))
}

#[derive(PartialEq, Eq)]
pub enum Due {
    Ping,
    SignOut,
}
