#![allow(dead_code)]
use std::path::PathBuf;
use std::sync::Arc;

use labdeck::app::{self, AppState};
use labdeck::config::Config;

pub struct TestApp {
    pub port: u16,
    pub base_url: String,
    pub client: reqwest::Client,
    pub state_dir: tempfile::TempDir,
    pub claude_dir: tempfile::TempDir,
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
    let state = AppState { config: Arc::new(config), instance };
    tokio::spawn(async move {
        axum::serve(listener, app::build(state)).await.unwrap();
    });
    TestApp { port, base_url: format!("http://127.0.0.1:{port}"), client: client(), state_dir, claude_dir }
}

impl TestApp {
    pub fn url(&self, path: &str) -> String {
        format!("{}{}", self.base_url, path)
    }
}
