#![allow(dead_code)]
pub mod claude;
pub mod person;
pub mod tmux;
use std::path::PathBuf;
use std::sync::Arc;

use std::sync::atomic::{AtomicI64, Ordering};

use labdeck::app::{self, AppState};
use labdeck::auth::Clock;
use labdeck::config::Config;

pub const PASSWORD: &str = "correct horse 1!";
/// The header a page sends its device key in, beside the cookie.
pub const KEY_HEADER: &str = "x-labdeck-key";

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
        pods_hide_after: Default::default(),
        home: state_dir.path().to_path_buf(),
        account: state_dir.path().to_path_buf(),
        upload_limit: labdeck::config::UPLOAD_LIMIT,
        nvidia_smi: None,
        getent: None,
        agy: None,
        public_host: None,
        tool_ports: Vec::new(),
        shared_pages: false,
        cloudflared: None,
        xpra: None,
        xpra_html: None,
        xpra_displays: 300,
        update: false,
        sunlight_site: None,
        leaves_sunlight: false,
        gpu_wait: labdeck::config::GPU_WAIT,
        disks: vec![state_dir.path().to_path_buf()],
        sample_gap: labdeck::config::SAMPLE_GAP,
        tools_dir: state_dir.path().join("tools"),
        papers_dir: state_dir.path().join("papers"),
        ping: labdeck::config::PING,
        door_wait: std::time::Duration::ZERO,
        reopen_wait: std::time::Duration::from_millis(50),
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

/// A signed-in device as its browser holds it: the cookie, which goes to every port of the host,
/// and the key its page keeps for its own origin.
#[derive(Clone)]
pub struct Session {
    pub cookie: String,
    pub key: String,
}

impl Session {
    /// What a sign-in answered.
    pub fn from(response: &reqwest::Response) -> Session {
        let header = |name: &str| response.headers()[name].to_str().unwrap().to_string();
        Session { cookie: header("set-cookie").split(';').next().unwrap().to_string(), key: header(KEY_HEADER) }
    }

    /// The request with both, as labdeck's page sends it.
    pub fn on(&self, request: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        request.header("cookie", &self.cookie).header(KEY_HEADER, &self.key)
    }
}

pub type Ws = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

impl TestApp {
    /// A new device as its browser holds it. The password must already be set.
    pub async fn session(&self) -> Session {
        let body = serde_json::json!({"password": PASSWORD, "remember": false});
        let response = client().post(self.url("/api/auth/login")).json(&body).send().await.unwrap();
        assert_eq!(response.status(), 204);
        Session::from(&response)
    }

    /// The device's cookie goes as a cookie, and its key in the address, as the page sends it.
    pub fn ws_request(&self, path: &str, session: Option<&Session>) -> tokio_tungstenite::tungstenite::handshake::client::Request {
        use tokio_tungstenite::tungstenite::client::IntoClientRequest;
        let key = session.filter(|session| !session.key.is_empty()).map(|session| format!("{}key={}", if path.contains('?') { '&' } else { '?' }, session.key));
        let mut request = format!("ws://127.0.0.1:{}{}{}", self.port, path, key.unwrap_or_default()).into_client_request().unwrap();
        if let Some(session) = session {
            request.headers_mut().insert("cookie", session.cookie.parse().unwrap());
        }
        request
    }

    /// Opens a WebSocket as a signed-in device.
    pub async fn ws(&self, path: &str) -> Ws {
        let session = self.session().await;
        tokio_tungstenite::connect_async(self.ws_request(path, Some(&session))).await.unwrap().0
    }

    pub fn setup_code(&self) -> String {
        labdeck::auth::create_setup_code(&self.state.store, self.clock.now()).unwrap()
    }

    /// Sets the password with a fresh setup code and returns a signed-in client.
    pub async fn login(&self) -> reqwest::Client {
        let body = serde_json::json!({"code": self.setup_code(), "password": PASSWORD, "remember": true});
        self.signed_in("/api/auth/setup", body).await
    }

    /// Signs in another device with the existing password.
    pub async fn login_again(&self) -> reqwest::Client {
        let body = serde_json::json!({"password": PASSWORD, "remember": false});
        self.signed_in("/api/auth/login", body).await
    }

    /// A client that keeps the cookie it is given, and sends the key it is given with every
    /// request, as the page does.
    async fn signed_in(&self, path: &str, body: serde_json::Value) -> reqwest::Client {
        let jar = std::sync::Arc::new(reqwest::cookie::Jar::default());
        let first = reqwest::Client::builder().cookie_provider(jar.clone()).build().unwrap();
        let response = first.post(self.url(path)).json(&body).send().await.unwrap();
        assert_eq!(response.status(), 204);
        let mut headers = reqwest::header::HeaderMap::new();
        headers.insert(KEY_HEADER, response.headers()[KEY_HEADER].clone());
        reqwest::Client::builder().cookie_provider(jar).default_headers(headers).build().unwrap()
    }

    pub fn url(&self, path: &str) -> String {
        format!("{}{}", self.base_url, path)
    }
}
