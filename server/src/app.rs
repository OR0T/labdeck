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
use crate::{api, assets, events, guard, term};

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
    pub reviews: Arc<crate::reviews::Projects>,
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
    /// Held while a choice is checked against the screen and sent: one tap at a time.
    pub answering: Arc<tokio::sync::Mutex<()>>,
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
        Ok(AppState {
            claude: Arc::new(Claude::default()),
            machine: Arc::default(),
            reviews: Arc::default(),
            relay: Arc::default(),
            usage: Arc::default(),
            outside: Arc::default(),
            doors: Arc::default(),
            ports: Arc::default(),
            sending: Arc::default(),
            answering: Arc::default(),
            tools: Arc::new(crate::tools::load(&config.tools_dir)),
            sign_outs: tokio::sync::watch::Sender::new(0),
            terminals: Arc::new(Registry::new(tmux.clone())),
            tmux,
            hub: Arc::new(Hub::default()),
            config: Arc::new(config),
            instance,
            store: Arc::new(store),
            clock,
            limiter: Arc::new(Limiter::default()),
            outside_limiter: Arc::new(Limiter::outside()),
        })
    }
}

/// Starts the tasks that run for the life of the server. Call once, inside the runtime.
pub fn start_background(state: &AppState) {
    tokio::spawn(events::poll(state.clone()));
    if let Some(site) = api::papers::sets_up_sunlight(state) {
        tokio::spawn(crate::sunlight::keep_up(state.config.account.clone(), state.config.port, site));
    }
    let state_dir = state.config.state_dir.clone();
    tokio::task::spawn_blocking(move || api::files::remove_old_attachments(&state_dir));
}

pub fn build(state: AppState) -> Router {
    Router::new()
        .route("/api/health", get(health))
        .merge(api::auth::routes())
        .merge(api::commands::routes())
        .merge(api::files::routes())
        .merge(api::machine::routes())
        .merge(api::outside::routes())
        .merge(api::desk::routes())
        .merge(api::pods::routes())
        .merge(api::papers::routes())
        .merge(api::reviews::routes())
        .merge(crate::relay::routes())
        .merge(api::tmux::routes())
        .merge(api::panes::routes())
        .merge(api::wallpaper::routes())
        .route("/ws/events", get(events::socket))
        .route("/ws/term", get(term::socket))
        .fallback(assets::serve)
        .layer(middleware::from_fn_with_state(state.clone(), guard::check))
        // Outside the guard: a relay name is not one of the app's own, and answers for itself.
        .layer(middleware::from_fn_with_state(state.clone(), crate::relay::route))
        .with_state(state)
}

async fn health(State(state): State<AppState>) -> Json<Value> {
    Json(json!({"app": "labdeck", "instance": state.instance}))
}
