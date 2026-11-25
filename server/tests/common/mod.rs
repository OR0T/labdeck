#![allow(dead_code)]
use std::path::PathBuf;
use std::sync::Arc;

use std::sync::atomic::{AtomicI64, Ordering};

use labdeck::app::{self, AppState};
use labdeck::auth::Clock;
use labdeck::config::Config;

pub const PASSWORD: &str = "correct horse 1!";

pub struct TestClock(AtomicI64);

impl TestClock {
    pub fn advance(&self, seconds: i64) {
        self.0.fetch_add(seconds, Ordering::SeqCst);
    }
}

impl Clock for TestClock {
    fn now(&self) -> i64 {
        self.0.load(Ordering::SeqCst)
    }
}

pub struct TestApp {
    pub port: u16,
    pub base_url: String,
    pub client: reqwest::Client,
    pub state_dir: tempfile::TempDir,
    pub claude_dir: tempfile::TempDir,
    pub state: AppState,
    pub clock: Arc<TestClock>,
}

pub fn tmux_bin() -> PathBuf {
    if let Some(path) = std::env::var_os("LABDECK_TMUX") {
        return PathBuf::from(path);
    }
    let local = PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local/bin/tmux");
    if local.exists() { local } else { PathBuf::from("tmux") }
}

pub fn client() -> reqwest::Client {
    reqwest::Client::builder().cookie_store(true).build().unwrap()
}

pub async fn spawn_app() -> TestApp {
    spawn_app_with(|_| {}).await
}

pub async fn spawn_app_with(adjust: impl FnOnce(&mut Config)) -> TestApp {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let state_dir = tempfile::tempdir().unwrap();
    let claude_dir = tempfile::tempdir().unwrap();
    let mut config = Config {
        port,
        tmux: tmux_bin(),
        tmux_socket: None,
        state_dir: state_dir.path().to_path_buf(),
        claude_dir: claude_dir.path().to_path_buf(),
    };
    adjust(&mut config);
    let instance = labdeck::config::prepare_state_dir(&config.state_dir).unwrap();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
    let clock = Arc::new(TestClock(AtomicI64::new(now)));
    let state = AppState::new(config, instance, clock.clone()).unwrap();
    let served = state.clone();
    tokio::spawn(async move {
        axum::serve(listener, app::build(served)).await.unwrap();
    });
    TestApp { port, base_url: format!("http://127.0.0.1:{port}"), client: client(), state_dir, claude_dir, state, clock }
}

impl TestApp {
    pub fn setup_code(&self) -> String {
        labdeck::auth::create_setup_code(&self.state.store, self.clock.now()).unwrap()
    }

    /// Sets the password with a fresh setup code and returns a signed-in client.
    pub async fn login(&self) -> reqwest::Client {
        let client = client();
        let body = serde_json::json!({"code": self.setup_code(), "password": PASSWORD, "remember": true});
        let response = client.post(self.url("/api/auth/setup")).json(&body).send().await.unwrap();
        assert_eq!(response.status(), 204);
        client
    }

    /// Signs in another device with the existing password.
    pub async fn login_again(&self) -> reqwest::Client {
        let client = client();
        let body = serde_json::json!({"password": PASSWORD, "remember": false});
        let response = client.post(self.url("/api/auth/login")).json(&body).send().await.unwrap();
        assert_eq!(response.status(), 204);
        client
    }

    pub fn url(&self, path: &str) -> String {
        format!("{}{}", self.base_url, path)
    }
}
