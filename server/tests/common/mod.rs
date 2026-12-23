#![allow(dead_code)]
pub mod claude;
pub mod tmux;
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
    pub proc_dir: tempfile::TempDir,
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
    let proc_dir = tempfile::tempdir().unwrap();
    let mut config = Config {
        port,
        tmux: tmux_bin(),
        tmux_socket: None,
        state_dir: state_dir.path().to_path_buf(),
        claude_dir: claude_dir.path().to_path_buf(),
        proc_dir: proc_dir.path().to_path_buf(),
        pods_dir: Some(state_dir.path().join("pods")),
        pods_name: "ncloud".into(),
        home: state_dir.path().to_path_buf(),
        account: state_dir.path().to_path_buf(),
        upload_limit: labdeck::config::UPLOAD_LIMIT,
        nvidia_smi: None,
        agy: None,
        public_host: None,
        tool_ports: Vec::new(),
        cloudflared: None,
        update: false,
        sunlight_site: None,
        gpu_wait: labdeck::config::GPU_WAIT,
        disks: vec![state_dir.path().to_path_buf()],
        sample_gap: labdeck::config::SAMPLE_GAP,
        tools_dir: state_dir.path().join("tools"),
        papers_dir: state_dir.path().join("papers"),
        ping: labdeck::config::PING,
        door_wait: std::time::Duration::ZERO,
    };
    adjust(&mut config);
    let instance = labdeck::config::prepare_state_dir(&config.state_dir).unwrap();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
    let clock = Arc::new(TestClock(AtomicI64::new(now)));
    let state = AppState::new(config, instance, clock.clone()).unwrap();
    app::start_background(&state);
    let served = state.clone();
    tokio::spawn(async move {
        axum::serve(listener, app::build(served)).await.unwrap();
    });
    TestApp { port, base_url: format!("http://127.0.0.1:{port}"), client: client(), state_dir, claude_dir, proc_dir, state, clock }
}

pub type Ws = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

impl TestApp {
    /// A session cookie for a new device. The password must already be set.
    pub async fn cookie(&self) -> String {
        let body = serde_json::json!({"password": PASSWORD, "remember": false});
        let response = client().post(self.url("/api/auth/login")).json(&body).send().await.unwrap();
        assert_eq!(response.status(), 204);
        let header = response.headers()[reqwest::header::SET_COOKIE].to_str().unwrap();
        header.split(';').next().unwrap().to_string()
    }

    pub fn ws_request(&self, path: &str, cookie: Option<&str>) -> tokio_tungstenite::tungstenite::handshake::client::Request {
        use tokio_tungstenite::tungstenite::client::IntoClientRequest;
        let mut request = format!("ws://127.0.0.1:{}{}", self.port, path).into_client_request().unwrap();
        if let Some(cookie) = cookie {
            request.headers_mut().insert("cookie", cookie.parse().unwrap());
        }
        request
    }

    /// Opens a WebSocket as a signed-in device.
    pub async fn ws(&self, path: &str) -> Ws {
        let cookie = self.cookie().await;
        tokio_tungstenite::connect_async(self.ws_request(path, Some(&cookie))).await.unwrap().0
    }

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
