use std::sync::Arc;

use axum::extract::State;
use axum::routing::get;
use axum::{middleware, Json, Router};
use serde_json::{json, Value};

use crate::auth::{Clock, Limiter};
use crate::claude::Claude;
use crate::config::Config;
use crate::events::Hub;
use crate::tmux::Tmux;
use crate::store::Store;
use crate::term::Registry;
use crate::{api, assets, events, guard, packed, term};

/// One message or answer at a time in each pane. Another pane's does not wait for it.
#[derive(Default)]
pub struct Turns(std::sync::Mutex<std::collections::HashMap<String, Queue>>);

#[derive(Default)]
struct Queue {
    gate: Arc<tokio::sync::Mutex<()>>,
    input: u64,
}

// A PaneId is '%' and digits. tmux treats %01 and %1 as the same pane.
fn pane_key(pane: &str) -> &str {
    pane.strip_prefix('%').unwrap_or(pane).trim_start_matches('0')
}

impl Turns {
    // Direct terminal input is never held up by a paste. Let the sender know
    // the editor may have changed, even if a collapsed paste still looks right.
    pub(crate) fn typed(&self, pane: &str) {
        let mut turns = self.0.lock().unwrap_or_else(|broken| broken.into_inner());
        if let Some(turn) = turns.get_mut(pane_key(pane)) {
            turn.input = turn.input.wrapping_add(1);
        }
    }

    pub(crate) fn input_count(&self, pane: &str) -> u64 {
        let turns = self.0.lock().unwrap_or_else(|broken| broken.into_inner());
        turns.get(pane_key(pane)).map_or(0, |turn| turn.input)
    }

    pub async fn take(&self, pane: &str) -> tokio::sync::OwnedMutexGuard<()> {
        let pane = pane_key(pane);
        let turn = {
            let mut turns = self.0.lock().unwrap_or_else(|broken| broken.into_inner());
            // Those nobody holds or waits for.
            turns.retain(|_, turn| Arc::strong_count(&turn.gate) > 1);
            turns.entry(pane.to_owned()).or_default().gate.clone()
        };
        turn.lock_owned().await
    }
}

#[derive(Clone)]
pub struct AppState {
    pub config: Arc<Config>,
    pub instance: String,
    pub store: Arc<Store>,
    pub clock: Arc<dyn Clock>,
    pub limiter: Arc<Limiter>,
    /// The same for attempts that come in under the outside name.
    pub outside_limiter: Arc<Limiter>,
    pub tmux: Tmux,
    pub hub: Arc<Hub>,
    pub terminals: Arc<Registry>,
    pub claude: Arc<Claude>,
    pub machine: Arc<crate::machine::Sampler>,
    pub homes: Arc<crate::machine::homes::Homes>,
    pub reviews: Arc<crate::reviews::Projects>,
    pub xpra: Arc<crate::xpra::Xpra>,
    pub workspaces: Arc<crate::workspaces::Workspaces>,
    pub tools: Arc<Vec<crate::tools::Tool>>,
    pub relay: Arc<crate::relay::Relay>,
    pub usage: Arc<crate::usage::Agy>,
    /// The tunnel to an address outside, while the owner has one open.
    pub outside: Arc<crate::outside::Outside>,
    /// The tunnels tools have outside, one for each that a device opened there.
    pub doors: Arc<crate::doors::Doors>,
    pub ports: Arc<crate::ports::Ports>,
    /// Held while a paper is on its way to the reader tool: one at a time.
    pub sending: Arc<tokio::sync::Mutex<()>>,
    /// Held while a choice is checked against the screen and sent, or a message is pasted and
    /// submitted: one at a time in a pane.
    pub answering: Arc<Turns>,
    /// The downloads devices have asked for, each good once.
    pub tickets: Arc<crate::api::files::Tickets>,
    /// The layouts that are open, so that panning does not read them again.
    pub gds: Arc<crate::api::files::GdsCache>,
    /// The port, when another program holds it on ::1: a browser that takes `localhost` to be
    /// ::1 reaches that program, and the owner is told to use 127.0.0.1.
    pub ipv6_held: Arc<std::sync::OnceLock<u16>>,
    /// Bumped whenever a device is signed out, so its open sockets find out at once.
    pub sign_outs: tokio::sync::watch::Sender<u64>,
}

impl AppState {
    /// Whether the server has a name outside right now: one set for good, or the open door's.
    pub fn reached_from_outside(&self) -> bool {
        self.config.public_host.is_some() || self.outside.name().is_some()
    }

    pub fn new(config: Config, instance: String, clock: Arc<dyn Clock>) -> Result<AppState, String> {
        // A server that was killed could not take its note of the address away.
        let _ = std::fs::remove_file(crate::outside::note(&config.state_dir));
        let store = Store::open(&config.state_dir).map_err(|e| format!("cannot open the database: {e}"))?;
        let tmux = Tmux { bin: config.tmux.clone(), socket: config.tmux_socket.clone() };
        let hub = Arc::new(Hub::default());
        Ok(AppState {
            workspaces: Arc::new(crate::workspaces::Workspaces::load(&config, &hub)),
            claude: Arc::new(Claude::default()),
            machine: Arc::default(),
            homes: Arc::default(),
            reviews: Arc::default(),
            xpra: Arc::default(),
            relay: Arc::default(),
            usage: Arc::default(),
            outside: Arc::default(),
            doors: Arc::default(),
            ports: Arc::default(),
            sending: Arc::default(),
            answering: Arc::default(),
            tickets: Arc::default(),
            gds: Arc::default(),
            ipv6_held: Arc::default(),
            tools: Arc::new(crate::tools::load(&config.tools_dir)),
            sign_outs: tokio::sync::watch::Sender::new(0),
            terminals: Arc::new(Registry::new(tmux.clone())),
            tmux,
            hub,
            config: Arc::new(config),
            instance,
            store: Arc::new(store),
            clock,
            limiter: Arc::new(Limiter::default()),
            outside_limiter: Arc::new(Limiter::outside()),
        })
    }
}

/// What came of listening on the IPv6 loopback address as well as on 127.0.0.1.
pub enum V6 {
    Bound(tokio::net::TcpListener),
    /// Another program holds the port there.
    Held,
    /// The machine has no such address.
    Missing,
}

/// Listens on `address` (::1), where a browser may take `localhost` to be. Whatever answers there
/// has labdeck's origin, with the page's key in its storage.
pub async fn listen_v6(address: std::net::Ipv6Addr, port: u16) -> V6 {
    match tokio::net::TcpListener::bind((address, port)).await {
        Ok(listener) => V6::Bound(listener),
        Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => V6::Held,
        Err(_) => V6::Missing,
    }
}

/// Starts the tasks that run for the life of the server. Call once, inside the runtime.
pub fn start_background(state: &AppState) {
    tokio::spawn(events::poll(state.clone()));
    tokio::spawn(events::programs(state.clone()));
    crate::workspaces::resume(state);
    tokio::spawn(api::outside::reopen(state.clone()));
    if let Some(site) = api::papers::sets_up_sunlight(state) {
        tokio::spawn(crate::sunlight::keep_up(state.config.account.clone(), state.config.port, site));
    }
    let state_dir = state.config.state_dir.clone();
    tokio::task::spawn_blocking(move || api::files::remove_old_attachments(&state_dir));
}

pub fn build(state: AppState) -> Router {
    Router::new()
        .route("/api/health", get(health))
        .merge(api::agents::routes())
        .merge(api::auth::routes())
        .merge(api::commands::routes())
        .merge(api::files::routes())
        .merge(api::machine::routes())
        .merge(api::outside::routes())
        .merge(api::desk::routes())
        .merge(api::pods::routes())
        .merge(api::papers::routes())
        .merge(api::programs::routes())
        .merge(api::reviews::routes())
        .merge(crate::relay::routes())
        .merge(api::tmux::routes())
        .merge(api::panes::routes())
        .merge(api::wallpaper::routes())
        .route("/ws/events", get(events::socket))
        .route("/ws/term", get(term::socket))
        .fallback(assets::serve)
        .layer(middleware::from_fn(packed::answers))
        .layer(middleware::from_fn_with_state(state.clone(), guard::check))
        // Outside the guard: a relay name is not one of the app's own, and answers for itself.
        .layer(middleware::from_fn_with_state(state.clone(), crate::relay::route))
        .with_state(state)
}

async fn health(State(state): State<AppState>) -> Json<Value> {
    Json(json!({"app": "labdeck", "instance": state.instance}))
}

#[cfg(test)]
mod turns {
    use super::Turns;
    use std::time::Duration;

    #[tokio::test]
    async fn only_the_same_pane_waits() {
        let turns = Turns::default();
        let held = turns.take("%1").await;
        turns.typed("%01");
        assert_eq!(turns.input_count("%1"), 1);
        assert_eq!(turns.input_count("%2"), 0);
        let _other = tokio::time::timeout(Duration::from_secs(1), turns.take("%2")).await.expect("another pane goes on");
        assert!(tokio::time::timeout(Duration::from_millis(50), turns.take("%1")).await.is_err());
        assert!(tokio::time::timeout(Duration::from_millis(50), turns.take("%01")).await.is_err());
        drop(held);
        tokio::time::timeout(Duration::from_secs(1), turns.take("%1")).await.expect("its turn came");
    }
}
