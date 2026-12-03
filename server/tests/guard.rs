mod common;
use common::spawn_app;
use reqwest::header::{HOST, ORIGIN};

#[tokio::test]
async fn health_answers_without_login() {
    let app = spawn_app().await;
    let response = app.client.get(app.url("/api/health")).send().await.unwrap();
    assert_eq!(response.status(), 200);
    let body: serde_json::Value = response.json().await.unwrap();
    assert_eq!(body["app"], "labdeck");
    let instance = body["instance"].as_str().unwrap();
    assert_eq!(instance.len(), 32);
    assert!(instance.bytes().all(|b| b.is_ascii_hexdigit()));
}

#[tokio::test]
async fn foreign_host_is_rejected() {
    let app = spawn_app().await;
    let response = app
        .client
        .get(app.url("/api/health"))
        .header(HOST, format!("evil.example:{}", app.port))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 403);
}

#[tokio::test]
async fn localhost_and_loopback_hosts_are_accepted() {
    let app = spawn_app().await;
    for host in ["localhost", "127.0.0.1"] {
        let response = app
            .client
            .get(app.url("/api/health"))
            .header(HOST, format!("{host}:{}", app.port))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200, "{host}");
    }
}

#[tokio::test]
async fn host_with_another_port_is_rejected() {
    let app = spawn_app().await;
    let response = app.client.get(app.url("/api/health")).header(HOST, "localhost:1").send().await.unwrap();
    assert_eq!(response.status(), 403);
}

#[tokio::test]
async fn post_with_foreign_origin_is_rejected() {
    let app = spawn_app().await;
    let response = app
        .client
        .post(app.url("/api/auth/logout"))
        .header(ORIGIN, "http://evil.example")
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 403);
}

#[tokio::test]
async fn post_with_own_origin_passes_the_guard() {
    let app = spawn_app().await;
    let response = app
        .client
        .post(app.url("/api/auth/logout"))
        .header(ORIGIN, format!("http://localhost:{}", app.port))
        .send()
        .await
        .unwrap();
    assert_ne!(response.status(), 403);
}

#[tokio::test]
async fn post_without_origin_from_curl_is_accepted_by_guard() {
    let app = spawn_app().await;
    let response = app.client.post(app.url("/api/auth/logout")).send().await.unwrap();
    assert_ne!(response.status(), 403);
}

#[tokio::test]
async fn unknown_api_path_is_json_404_not_the_app_page() {
    let app = spawn_app().await;
    let response = app.client.get(app.url("/api/nope")).send().await.unwrap();
    assert_eq!(response.status(), 404);
    let body: serde_json::Value = response.json().await.unwrap();
    assert_eq!(body["error"], "not_found");
}

#[tokio::test]
async fn responses_carry_security_headers() {
    let app = spawn_app().await;
    let response = app.client.get(app.url("/api/health")).send().await.unwrap();
    let headers = response.headers();
    assert!(headers["content-security-policy"].to_str().unwrap().contains("default-src 'self'"));
    // The web build inlines small font files as data: addresses.
    assert!(headers["content-security-policy"].to_str().unwrap().contains("font-src 'self' data:"));
    // The review servers on other loopback ports are opened inside the app.
    assert!(headers["content-security-policy"].to_str().unwrap().contains("frame-src 'self' blob: http://localhost:* http://127.0.0.1:* http://*.localhost:*;"));
    assert_eq!(headers["x-content-type-options"], "nosniff");
    assert_eq!(headers["referrer-policy"], "no-referrer");
}

#[test]
fn busy_port_exits_with_port_in_message() {
    let holder = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = holder.local_addr().unwrap().port();
    let state = tempfile::tempdir().unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_labdeck"))
        .args(["serve", "--port", &port.to_string(), "--state-dir"])
        .arg(state.path())
        .arg("--tmux")
        .arg(common::tmux_bin())
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains(&port.to_string()));
}

#[test]
fn old_tmux_is_refused_at_start() {
    if !std::path::Path::new("/usr/bin/tmux").exists() {
        return;
    }
    let version = std::process::Command::new("/usr/bin/tmux").arg("-V").output().unwrap();
    if !String::from_utf8_lossy(&version.stdout).starts_with("tmux 3.0") {
        return;
    }
    let state = tempfile::tempdir().unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_labdeck"))
        .args(["serve", "--port", "0", "--tmux", "/usr/bin/tmux", "--state-dir"])
        .arg(state.path())
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("3.2"));
}
