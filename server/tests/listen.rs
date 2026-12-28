//! Where the server listens. A browser may take `localhost` to be `::1` as well as `127.0.0.1`,
//! and whatever answers there has labdeck's origin, with the page's key in its storage.

mod common;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use common::tmux::TestTmux;

const BIN: &str = env!("CARGO_BIN_EXE_labdeck");

/// A port free on both loopback addresses.
fn free_port() -> u16 {
    loop {
        let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        if std::net::TcpListener::bind(("::1", port)).is_ok() {
            return port;
        }
    }
}

struct Server {
    child: Child,
    _dir: tempfile::TempDir,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn serve(tmux: &TestTmux, port: u16) -> Server {
    let dir = tempfile::tempdir().unwrap();
    let child = Command::new(BIN)
        .args(["serve", "--port", &port.to_string(), "--tmux-socket", &tmux.socket])
        .arg("--tmux").arg(common::tmux_bin())
        .arg("--state-dir").arg(dir.path().join("state"))
        .arg("--claude-dir").arg(dir.path().join("claude"))
        .arg("--proc-dir").arg(dir.path().join("proc"))
        .env("HOME", dir.path())
        // The server keeps tools up; with a site named, it would start one installed for every user.
        .env_remove("SUNLIGHT_SITE")
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    Server { child, _dir: dir }
}

async fn health(address: &str, port: u16) -> Option<u16> {
    let client = reqwest::Client::new();
    let response = client.get(format!("http://{address}:{port}/api/health")).header("host", format!("localhost:{port}")).send().await.ok()?;
    Some(response.status().as_u16())
}

#[tokio::test]
async fn the_server_answers_on_both_loopback_addresses() {
    let tmux = TestTmux::start();
    let port = free_port();
    let _server = serve(&tmux, port);
    let until = Instant::now() + Duration::from_secs(10);
    while health("127.0.0.1", port).await != Some(200) {
        assert!(Instant::now() < until, "never answered");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(health("[::1]", port).await, Some(200), "another account could take ::1 otherwise");
}

#[tokio::test]
async fn another_program_on_ipv6_does_not_keep_labdeck_down_and_the_owner_is_told() {
    let tmux = TestTmux::start();
    let port = free_port();
    let _other = std::net::TcpListener::bind(("::1", port)).unwrap();
    let mut server = serve(&tmux, port);
    let until = Instant::now() + Duration::from_secs(10);
    while health("127.0.0.1", port).await != Some(200) {
        assert!(server.child.try_wait().unwrap().is_none(), "labdeck gave up");
        assert!(Instant::now() < until, "never answered");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    // The page says so, signed in or not: a browser on this server is to use 127.0.0.1.
    let state: serde_json::Value = reqwest::Client::new()
        .get(format!("http://127.0.0.1:{port}/api/auth/state"))
        .header("host", format!("127.0.0.1:{port}"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(state["ipv6_held"], port, "{state}");
    // And the log, which is what the server writes to stderr.
    let _ = server.child.kill();
    let _ = server.child.wait();
    let mut said = String::new();
    std::io::Read::read_to_string(server.child.stderr.as_mut().unwrap(), &mut said).unwrap();
    assert!(said.contains(&format!("[::1]:{port}")) && said.contains(&format!("http://127.0.0.1:{port}")), "{said}");
}

#[tokio::test]
async fn where_ipv6_is_free_it_is_taken_and_where_there_is_none_labdeck_goes_on_without() {
    use labdeck::app::{listen_v6, V6};
    // Have the kernel choose a free port and keep it for the Held check.
    // Closing and rebinding leaves a race with the other server tests.
    let V6::Bound(listener) = listen_v6("::1".parse().unwrap(), 0).await else {
        panic!("could not bind IPv6 loopback");
    };
    let port = listener.local_addr().unwrap().port();
    assert_ne!(port, 0);
    assert!(matches!(listen_v6("::1".parse().unwrap(), port).await, V6::Held));
    // An address this machine does not have, as ::1 is on a machine without IPv6.
    assert!(matches!(listen_v6("2001:db8::1".parse().unwrap(), port).await, V6::Missing));
}
