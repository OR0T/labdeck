//! `/ws/term`: one pane, live, in both directions.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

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
use crate::tmux::graphics::{Image, Kept};
use crate::tmux::ids::{PaneId, SessionId, WindowId};
use crate::tmux::{Tmux, TmuxError};

const COLS: std::ops::RangeInclusive<u32> = 20..=500;
const ROWS: std::ops::RangeInclusive<u32> = 5..=200;
/// How much output is put into one WebSocket frame.
const FRAME: usize = 64 * 1024;
/// How often labdeck looks for a tmux server while none runs. While one runs, tmux tells the
/// session readers when sessions come and go, and nothing is asked on a timer.
const NO_SERVER: Duration = Duration::from_secs(5);
/// A reader that stopped while its session lasted starts again after this, doubled each time it
/// stops again soon, up to `LONGEST_RETRY`; one that ran for `STEADY` starts over at the first.
const FIRST_RETRY: Duration = Duration::from_millis(250);
const LONGEST_RETRY: Duration = Duration::from_secs(30);
const STEADY: Duration = Duration::from_secs(60);
/// How long a page waits for its pane's next reader before it is told the pane is gone.
const FIND_READER: Duration = Duration::from_secs(5);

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

/// One tmux client reads each session, whether or not a page shows one of its panes: a picture
/// comes once, in the output, and one drawn while nobody looked would be lost.
pub struct Registry {
    tmux: Tmux,
    sessions: Mutex<HashMap<SessionId, Arc<Session>>>,
    /// Outlives the tmux clients, which a restarted tmux server or a killed client replaces.
    pictures: Arc<Kept>,
    fits: tokio::sync::Mutex<HashMap<WindowId, Fit>>,
    /// Told when sessions may have come or gone, or a reader stopped.
    changed: Arc<tokio::sync::Notify>,
    /// The pid of the tmux server read, which tells a new server whose pane ids start over.
    server: Mutex<Option<String>>,
    /// Sessions whose reader stopped while they lasted: how often in a row, and when to start the next.
    retries: Mutex<HashMap<SessionId, (u32, Instant)>>,
    /// The client that sizes a session's windows while pages that size them look, and how many.
    sizers: Mutex<HashMap<SessionId, (Arc<Session>, usize)>>,
    /// Set by `shutdown` so `keep_reading` stops instead of restarting the readers just stopped.
    stopped: AtomicBool,
}

struct Place {
    session: SessionId,
    window: WindowId,
}

impl Registry {
    pub fn new(tmux: Tmux) -> Registry {
        Registry {
            tmux,
            sessions: Mutex::new(HashMap::new()),
            pictures: Arc::new(Kept::default()),
            fits: tokio::sync::Mutex::new(HashMap::new()),
            changed: Arc::new(tokio::sync::Notify::new()),
            server: Mutex::new(None),
            retries: Mutex::new(HashMap::new()),
            sizers: Mutex::new(HashMap::new()),
            stopped: AtomicBool::new(false),
        }
    }

    /// A page that sizes windows (fit, tile) comes to a session.
    fn sizer_comes(&self, session: &SessionId) {
        let mut sizers = self.sizers.lock().unwrap_or_else(|p| p.into_inner());
        if let Some((_, count)) = sizers.get_mut(session) {
            *count += 1;
            return;
        }
        match Session::start_sizer(&self.tmux, session.clone(), self.pictures.clone()) {
            Ok(sizer) => {
                sizers.insert(session.clone(), (sizer, 1));
            }
            Err(error) => tracing::warn!(%error, "cannot start a tmux control client"),
        }
    }

    /// Such a page goes; with the last, its client goes, and tmux sizes the windows as before.
    fn sizer_goes(&self, session: &SessionId) {
        let mut sizers = self.sizers.lock().unwrap_or_else(|p| p.into_inner());
        let Some((sizer, count)) = sizers.get_mut(session) else { return };
        *count -= 1;
        if *count == 0 {
            sizer.stop();
            sizers.remove(session);
        }
    }

    /// Sizes a window for the pages that look at it.
    async fn resize(&self, session: &SessionId, window: &WindowId, cols: u32, rows: u32) {
        let sizer = {
            let mut sizers = self.sizers.lock().unwrap_or_else(|p| p.into_inner());
            let Some((sizer, _)) = sizers.get_mut(session) else { return };
            if !sizer.alive() {
                // Killed, or tmux restarted: another, as the reader has.
                match Session::start_sizer(&self.tmux, session.clone(), self.pictures.clone()) {
                    Ok(next) => *sizer = next,
                    Err(_) => return,
                }
            }
            sizer.clone()
        };
        sizer.resize(window, cols, rows).await;
    }

    /// The pictures every pane has sent.
    pub fn pictures(&self) -> &Kept {
        &self.pictures
    }

    /// Sessions may have come or gone: look again.
    pub fn changed(&self) {
        self.changed.notify_one();
    }

    /// How many sessions a client reads now.
    pub fn readers(&self) -> usize {
        self.sessions.lock().unwrap_or_else(|p| p.into_inner()).values().filter(|s| s.alive()).count()
    }

    /// How many pages look at a pane now.
    pub fn viewers(&self) -> usize {
        self.sessions.lock().unwrap_or_else(|p| p.into_inner()).values().map(|s| s.viewers()).sum()
    }

    /// Keeps a client reading every session of the tmux server, for as long as labdeck runs.
    pub async fn keep_reading(self: Arc<Self>) {
        while !self.stopped.load(Ordering::SeqCst) {
            let wait = self.sync().await;
            if self.stopped.load(Ordering::SeqCst) {
                break;
            }
            match wait {
                Some(wait) => {
                    tokio::select! {
                        _ = self.changed.notified() => {}
                        _ = tokio::time::sleep(wait) => {}
                    }
                }
                None => self.changed.notified().await,
            }
        }
    }

    /// Starts a reader for each session that has none, stops those whose session is gone, and
    /// forgets the pictures of panes that are gone. Gives how long until it should look again
    /// without being told, or `None` when nothing is waiting on a timer.
    async fn sync(&self) -> Option<Duration> {
        let listed = match self.tmux.run(&["list-sessions", "-F", "#{session_id} #{pid}:#{start_time}"]).await {
            Ok(text) => text,
            Err(TmuxError::NoServer) => {
                self.forget_server();
                return Some(NO_SERVER);
            }
            Err(error) => {
                tracing::warn!(%error, "cannot list tmux sessions");
                return Some(NO_SERVER);
            }
        };
        let mut listed_ids = HashSet::new();
        let mut pid = None;
        for line in listed.lines() {
            let mut parts = line.split_whitespace();
            if let Some(Ok(id)) = parts.next().map(str::parse::<SessionId>) {
                listed_ids.insert(id);
            }
            pid = parts.next().map(str::to_string).or(pid);
        }
        let new_server = {
            let mut server = self.server.lock().unwrap_or_else(|p| p.into_inner());
            let new = server.is_some() && *server != pid;
            *server = pid;
            new
        };
        if new_server {
            // Its panes and sessions are numbered from the start again.
            self.forget_server();
        }
        let now = Instant::now();
        // A server may go on without a session, and then has no reader to tell of the next one.
        let mut wait = listed_ids.is_empty().then_some(NO_SERVER);
        let mut sooner = |d: Duration| wait = Some(wait.map_or(d, |cur| cur.min(d)));
        {
            let mut sessions = self.sessions.lock().unwrap_or_else(|p| p.into_inner());
            let mut retries = self.retries.lock().unwrap_or_else(|p| p.into_inner());
            sessions.retain(|id, reader| {
                let keep = listed_ids.contains(id) && reader.alive();
                if !keep {
                    reader.stop();
                    if listed_ids.contains(id) {
                        // Stopped while its session lasts: start again, later each time it stops soon.
                        let failures = match retries.get(id) {
                            Some((failures, _)) if reader.age() < STEADY => failures + 1,
                            _ => 1,
                        };
                        let delay = FIRST_RETRY.saturating_mul(1 << (failures - 1).min(10)).min(LONGEST_RETRY);
                        retries.insert(id.clone(), (failures, now + delay));
                    }
                }
                keep
            });
            retries.retain(|id, _| listed_ids.contains(id));
            if self.stopped.load(Ordering::SeqCst) {
                return None;
            }
            for id in &listed_ids {
                if sessions.contains_key(id) {
                    continue;
                }
                if let Some((_, next)) = retries.get(id) {
                    if *next > now {
                        sooner(*next - now);
                        continue;
                    }
                }
                match Session::start(&self.tmux, id.clone(), self.pictures.clone(), self.changed.clone()) {
                    Ok(reader) => {
                        sessions.insert(id.clone(), reader);
                    }
                    Err(error) => {
                        tracing::warn!(%error, "cannot start a tmux control client");
                        sooner(LONGEST_RETRY);
                    }
                }
            }
        }
        // Snapshot the tracked panes first, so a brand-new pane drawing while `list-panes` is in
        // flight is never pruned as gone.
        let candidates = self.pictures.panes();
        if !candidates.is_empty() {
            if let Ok(panes) = self.tmux.run(&["list-panes", "-a", "-F", "#{pane_id}"]).await {
                let alive: HashSet<&str> = panes.lines().map(str::trim).collect();
                self.pictures.retain(|pane| !candidates.contains(pane) || alive.contains(pane.as_str()));
            }
        }
        wait
    }

    /// The tmux server is gone, or another took its place: its readers and pictures go.
    fn forget_server(&self) {
        let readers: Vec<Arc<Session>> = self.sessions.lock().unwrap_or_else(|p| p.into_inner()).drain().map(|(_, s)| s).collect();
        for reader in readers {
            reader.stop();
        }
        for (sizer, _) in self.sizers.lock().unwrap_or_else(|p| p.into_inner()).values() {
            sizer.stop();
        }
        self.retries.lock().unwrap_or_else(|p| p.into_inner()).clear();
        self.pictures.retain(|_| false);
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
                let control = Session::start(&self.tmux, session.clone(), self.pictures.clone(), self.changed.clone())
                    .map_err(|error| tracing::warn!(%error, "cannot start a tmux control client"))
                    .ok()?;
                sessions.insert(session.clone(), control.clone());
                control
            }
        };
        let subscription = control.subscribe(pane);
        Some((control, subscription))
    }

    /// A viewer goes. The session's reader stays, and reads on for the next one.
    fn release(&self, control: &Arc<Session>, pane: &PaneId, viewer: u64) {
        control.unsubscribe(pane, viewer);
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
        self.stopped.store(true, Ordering::SeqCst);
        self.changed.notify_one();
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
        for (_, (sizer, _)) in self.sizers.lock().unwrap_or_else(|p| p.into_inner()).drain() {
            sizer.stop();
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
    Redraw,
}

async fn serve(state: AppState, mut socket: WebSocket, params: Params, device: i64) {
    let mut liveness = Liveness::new(&state, device);
    let registry = state.terminals.clone();
    let pane = params.pane;
    let Some(mut place) = registry.locate(&pane).await else {
        send_closed(&mut socket, "gone").await;
        return;
    };
    let fit = params.mode == Mode::Fit;
    let sizes = params.mode != Mode::Native;
    if fit {
        registry.enter_fit(&place, &pane).await;
    }
    if sizes {
        registry.sizer_comes(&place.session);
        if let (Some(cols), Some(rows)) = (params.cols, params.rows) {
            if valid_size(cols, rows) {
                registry.resize(&place.session, &place.window, cols, rows).await;
            }
        }
    }
    let Some((mut control, mut subscription)) = registry.subscribe(&place.session, &pane) else {
        if sizes {
            registry.sizer_goes(&place.session);
        }
        if fit {
            registry.leave_fit(&place.window).await;
        }
        send_closed(&mut socket, "gone").await;
        return;
    };
    // Typing into the terminal of a workspace holds its agent off the prompt.
    let owner = state.workspaces.terminal_at(&state.tmux, &state.config.proc_dir, &pane).await;
    // Readers found again in a row without a screen from them: a session that cannot be read is gone.
    let mut found_again = 0;

    // The pictures this socket has had, by serial: a picture's bytes go to it once.
    let mut sent = HashSet::new();
    let reason = loop {
        tokio::select! {
            event = subscription.events.recv() => {
                if subscription.flags.lagged.load(Ordering::SeqCst) {
                    // Too much output for this connection. Skip what is queued and redraw.
                    tokio::time::sleep(Duration::from_millis(250)).await;
                    subscription = control.subscribe(&pane);
                    continue;
                }
                if matches!(event, Some(Event::Screen { .. })) {
                    found_again = 0;
                }
                match event {
                    None if subscription.flags.ended.load(Ordering::SeqCst) && found_again < 5 => {
                        // The reader stopped (killed, or tmux restarted): the next one takes over.
                        found_again += 1;
                        match registry.find_again(&pane).await {
                            Some((next_place, next, again)) => {
                                registry.moved(&mut place, next_place, &pane, params.mode).await;
                                control = next;
                                subscription = again;
                            }
                            None => break Some("gone"),
                        }
                    }
                    Some(Event::Output(mut data)) => {
                        let mut after = None;
                        while data.len() < FRAME {
                            match subscription.events.try_recv() {
                                Ok(Event::Output(more)) => data.extend_from_slice(&more),
                                Ok(other) => {
                                    after = Some(other);
                                    break;
                                }
                                Err(_) => break,
                            }
                        }
                        if !liveness.send(&mut socket, Message::Binary(data.into())).await {
                            break None;
                        }
                        if let Some(other) = after {
                            if !send_event(&liveness, &mut socket, other, params.mode, &mut sent).await {
                                break None;
                            }
                        }
                    }
                    Some(other) => {
                        if !send_event(&liveness, &mut socket, other, params.mode, &mut sent).await {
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
                    Some(Ok(Message::Binary(bytes))) => {
                        if let Some(owner) = &owner {
                            owner.typed(&bytes);
                        }
                        if !bytes.is_empty() {
                            state.answering.typed(pane.as_str());
                        }
                        control.input(&pane, &bytes);
                    }
                    Some(Ok(Message::Text(text))) => {
                        if let Some(pong) = live::answer(&text) {
                            if socket.send(pong).await.is_err() {
                                break None;
                            }
                        } else if let Ok(incoming) = serde_json::from_str::<Incoming>(&text) {
                            match incoming {
                                Incoming::Resize { cols, rows } if sizes && valid_size(cols, rows) => {
                                    // The pane may have been moved to another window meanwhile (prefix !).
                                    if let Some(next) = registry.locate(&pane).await.filter(|next| next.window != place.window) {
                                        registry.moved(&mut place, next, &pane, params.mode).await;
                                    }
                                    registry.resize(&place.session, &place.window, cols, rows).await;
                                    registry.release_viewer_only(&control, &pane, subscription.id);
                                    subscription = control.subscribe(&pane);
                                }
                                Incoming::Resize { .. } => {}
                                Incoming::Redraw => control.request_redraw(&pane),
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
    if sizes {
        registry.sizer_goes(&place.session);
    }
    if fit {
        registry.leave_fit(&place.window).await;
    }
    if let Some(reason) = reason {
        send_closed(&mut socket, reason).await;
    }
}

/// Sends one event; false once the socket is gone. A picture's bytes go only to a socket that
/// has not had them (`sent`), whatever else is sent again.
async fn send_event(live: &Liveness, socket: &mut WebSocket, event: Event, mode: Mode, sent: &mut HashSet<u64>) -> bool {
    async fn text(live: &Liveness, socket: &mut WebSocket, value: serde_json::Value) -> bool {
        live.send(socket, Message::Text(value.to_string().into())).await
    }
    async fn picture(live: &Liveness, socket: &mut WebSocket, image: &Image, sent: &mut HashSet<u64>) -> bool {
        if !sent.insert(image.serial) {
            return text(live, socket, json!({"type": "image-place", "id": image.id, "cols": image.cols, "rows": image.rows})).await;
        }
        let frame = json!({"type": "image", "id": image.id, "cols": image.cols, "rows": image.rows, "width": image.width, "height": image.height, "png": &*image.png});
        text(live, socket, frame).await
    }
    match event {
        Event::Screen { cols, rows, data, images } => {
            let reset = json!({"type": "reset", "cols": cols, "rows": rows, "mode": mode.name()});
            if !text(live, socket, reset).await || !live.send(socket, Message::Binary(data.into())).await {
                return false;
            }
            // The pictures the pane has now; the page forgets any other it holds, and so does `sent`.
            let ids: Vec<u32> = images.iter().map(|image| image.id).collect();
            sent.retain(|serial| images.iter().any(|image| image.serial == *serial));
            if !text(live, socket, json!({"type": "images", "ids": ids})).await {
                return false;
            }
            for one in images {
                if !picture(live, socket, &one, sent).await {
                    return false;
                }
            }
            true
        }
        Event::Output(data) => live.send(socket, Message::Binary(data.into())).await,
        Event::Image(one) => picture(live, socket, &one, sent).await,
        Event::ImagePlace { id, cols, rows } => text(live, socket, json!({"type": "image-place", "id": id, "cols": cols, "rows": rows})).await,
        Event::ImageGone(id) => text(live, socket, json!({"type": "image-gone", "id": id})).await,
    }
}

impl Registry {
    /// Drops one viewer, because the caller subscribes again at once.
    fn release_viewer_only(&self, control: &Arc<Session>, pane: &PaneId, viewer: u64) {
        control.unsubscribe(pane, viewer);
    }

    /// A page goes on at the place where its pane is now.
    async fn moved(&self, place: &mut Place, next: Place, pane: &PaneId, mode: Mode) {
        if mode != Mode::Native && next.session != place.session {
            self.sizer_goes(&place.session);
            self.sizer_comes(&next.session);
        }
        if mode == Mode::Fit && next.window != place.window {
            self.leave_fit(&place.window).await;
            self.enter_fit(&next, pane).await;
        }
        *place = next;
    }

    /// The reader a viewer had stopped: the viewer goes on with the session's next one, or finds
    /// the pane gone.
    async fn find_again(&self, pane: &PaneId) -> Option<(Place, Arc<Session>, Subscription)> {
        let deadline = Instant::now() + FIND_READER;
        while Instant::now() < deadline {
            tokio::time::sleep(FIRST_RETRY).await;
            let place = self.locate(pane).await?;
            let Some((control, subscription)) = self.subscribe(&place.session, pane) else { continue };
            if !control.alive() {
                continue;
            }
            return Some((place, control, subscription));
        }
        None
    }
}
