use crate::proxy::PortProxy;
use crate::ssh_config::{read_default_ssh_hosts, SshHost};
use serde::Serialize;
use std::collections::VecDeque;
use std::net::TcpListener;
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use tokio::process::Command;
use tokio::sync::mpsc;

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TunnelStatus {
    Idle,
    Connecting,
    Connected,
    Reconnecting,
    Error,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct TunnelSnapshot {
    pub status: TunnelStatus,
    pub host: Option<String>,
    pub remote_port: u16,
    pub local_port: Option<u16>,
    pub port_fallback: bool,
    pub shared_tunnel: bool,
    pub url: Option<String>,
    pub message: Option<String>,
    pub last_error: Option<String>,
}

impl Default for TunnelSnapshot {
    fn default() -> Self {
        Self {
            status: TunnelStatus::Idle,
            host: None,
            remote_port: crate::config::DEFAULT_REMOTE_PORT,
            local_port: None,
            port_fallback: false,
            shared_tunnel: false,
            url: None,
            message: None,
            last_error: None,
        }
    }
}

enum ControlMsg {
    Connect { host: String, remote_port: u16 },
    Reconnect,
    Disconnect,
    Shutdown,
}

pub type StateCallback = Arc<dyn Fn(TunnelSnapshot) + Send + Sync>;

pub struct TunnelManager {
    tx: mpsc::UnboundedSender<ControlMsg>,
    snapshot: Arc<Mutex<TunnelSnapshot>>,
    /// Closed once the tunnel is shut down and its ssh has ended.
    ended: Mutex<std::sync::mpsc::Receiver<()>>,
}

impl TunnelManager {
    pub fn new(on_change: StateCallback) -> Self {
        let (tx, rx) = mpsc::unbounded_channel();
        let snapshot = Arc::new(Mutex::new(TunnelSnapshot::default()));
        let snap_clone = Arc::clone(&snapshot);
        let (running, ended) = std::sync::mpsc::channel();

        tauri::async_runtime::spawn(async move {
            run_supervisor(rx, snap_clone, on_change).await;
            drop(running);
        });

        Self { tx, snapshot, ended: Mutex::new(ended) }
    }

    pub fn snapshot(&self) -> TunnelSnapshot {
        self.snapshot.lock().unwrap().clone()
    }

    pub fn connect(&self, host: String, remote_port: u16) {
        let _ = self.tx.send(ControlMsg::Connect { host, remote_port });
    }

    pub fn reconnect(&self) {
        let _ = self.tx.send(ControlMsg::Reconnect);
    }

    pub fn disconnect(&self) {
        let _ = self.tx.send(ControlMsg::Disconnect);
    }

    /// Ends the tunnel and waits until its ssh is gone: the app quits or starts again right after,
    /// and an ssh left behind would hold the port.
    pub fn shutdown(&self) {
        let _ = self.tx.send(ControlMsg::Shutdown);
        let _ = self.ended.lock().unwrap().recv_timeout(Duration::from_secs(2));
    }
}

fn update_snapshot(
    shared: &Arc<Mutex<TunnelSnapshot>>,
    on_change: &StateCallback,
    next: TunnelSnapshot,
) {
    let changed = {
        let mut guard = shared.lock().unwrap();
        if *guard == next {
            false
        } else {
            *guard = next.clone();
            true
        }
    };
    if changed {
        on_change(next);
    }
}

fn is_port_free(port: u16) -> bool {
    TcpListener::bind(("127.0.0.1", port)).is_ok()
}

fn pick_local_port(preferred: u16) -> Result<(u16, bool), String> {
    if is_port_free(preferred) {
        return Ok((preferred, false));
    }
    for candidate in (preferred.saturating_add(1))..=(preferred.saturating_add(50)) {
        if is_port_free(candidate) {
            return Ok((candidate, true));
        }
    }
    let listener = TcpListener::bind(("127.0.0.1", 0))
        .map_err(|e| format!("failed to allocate local port: {e}"))?;
    let port = listener
        .local_addr()
        .map_err(|e| format!("failed to inspect local port: {e}"))?
        .port();
    Ok((port, true))
}

fn pick_ephemeral_port() -> Result<u16, String> {
    let listener = TcpListener::bind(("127.0.0.1", 0))
        .map_err(|e| format!("failed to allocate ephemeral port: {e}"))?;
    listener
        .local_addr()
        .map(|a| a.port())
        .map_err(|e| format!("failed to inspect ephemeral port: {e}"))
}

enum ProbeResult {
    Ready,
    RemoteRefused,
    NotListeningYet,
}

fn parse_http_status(buf: &[u8]) -> Option<u16> {
    let line = std::str::from_utf8(buf).ok()?;
    let rest = line.strip_prefix("HTTP/")?;
    let (_, after_ver) = rest.split_once(' ')?;
    after_ver.get(..3)?.parse::<u16>().ok()
}

fn is_ready_http_response(buf: &[u8]) -> bool {
    matches!(parse_http_status(buf), Some(code) if code < 500)
}

fn is_labdeck_auth_state_response(buf: &[u8]) -> bool {
    if parse_http_status(buf) != Some(200) {
        return false;
    }
    let Some(body_start) = buf.windows(4).position(|w| w == b"\r\n\r\n").map(|i| i + 4) else {
        return false;
    };
    let Ok(val) = serde_json::from_slice::<serde_json::Value>(&buf[body_start..]) else {
        return false;
    };
    val.get("configured").is_some() && val.get("authed").is_some()
}

/// Checks if a live labdeck instance is already reachable on `127.0.0.1:<port>`
/// (for example via an existing `ssh -L 8770:127.0.0.1:8770 <host>` session).
async fn probe_existing_labdeck(port: u16) -> bool {
    let Ok(Ok(mut stream)) = tokio::time::timeout(
        Duration::from_millis(400),
        TcpStream::connect(("127.0.0.1", port)),
    )
    .await
    else {
        return false;
    };

    let req = format!(
        "GET /api/auth/state HTTP/1.1\r\nHost: localhost:{port}\r\nConnection: close\r\n\r\n"
    );
    if stream.write_all(req.as_bytes()).await.is_err() {
        return false;
    }

    let mut buf = Vec::with_capacity(1024);
    let mut chunk = [0u8; 1024];
    let read_res = tokio::time::timeout(Duration::from_millis(800), async {
        loop {
            match stream.read(&mut chunk).await {
                Ok(0) => break,
                Ok(n) => {
                    buf.extend_from_slice(&chunk[..n]);
                    if buf.len() >= 8192 {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
    })
    .await;
    if read_res.is_err() && buf.is_empty() {
        return false;
    }
    is_labdeck_auth_state_response(&buf)
}

fn cmdline_conflicts_with_target(cmdline: &str, target_host: &str, known_hosts: &[SshHost]) -> bool {
    let lower = cmdline.to_ascii_lowercase();
    let target_lower = target_host.to_ascii_lowercase();
    let target_hostname = known_hosts
        .iter()
        .find(|h| h.alias.eq_ignore_ascii_case(target_host))
        .and_then(|h| h.hostname.as_deref())
        .map(|s| s.to_ascii_lowercase());

    let contains_token = |needle: &str| {
        lower
            .split(|c: char| c.is_ascii_whitespace() || c == '@' || c == ':' || c == '/')
            .any(|tok| tok == needle)
    };

    if contains_token(&target_lower)
        || target_hostname
            .as_deref()
            .is_some_and(|hn| contains_token(hn))
    {
        return false;
    }

    // If the listener belongs to an SSH session targeting a *different* known host, don't share it.
    for other in known_hosts {
        if other.alias.eq_ignore_ascii_case(target_host) {
            continue;
        }
        if contains_token(&other.alias.to_ascii_lowercase()) {
            return true;
        }
        if let Some(hn) = &other.hostname {
            if target_hostname.as_deref() != Some(hn.to_ascii_lowercase().as_str())
                && contains_token(&hn.to_ascii_lowercase())
            {
                return true;
            }
        }
    }
    false
}

async fn existing_tunnel_conflicts_with_host(port: u16, target_host: &str) -> bool {
    let arg = format!("-iTCP:{port}");
    let Ok(Ok(out)) = tokio::time::timeout(
        Duration::from_millis(500),
        Command::new("/usr/sbin/lsof")
            .args(["-nP", &arg, "-sTCP:LISTEN", "-t"])
            .output(),
    )
    .await
    else {
        return false;
    };
    if !out.status.success() {
        return false;
    }
    let known = read_default_ssh_hosts();
    let pids = String::from_utf8_lossy(&out.stdout);
    for pid in pids.lines().map(str::trim).filter(|s| !s.is_empty()) {
        let Ok(Ok(ps_out)) = tokio::time::timeout(
            Duration::from_millis(400),
            Command::new("/bin/ps").args(["-o", "args=", "-p", pid]).output(),
        )
        .await
        else {
            continue;
        };
        let cmdline = String::from_utf8_lossy(&ps_out.stdout);
        if cmdline_conflicts_with_target(&cmdline, target_host, &known) {
            return true;
        }
    }
    false
}

async fn probe_labdeck(ssh_local_port: u16, local_port: u16) -> ProbeResult {
    // First make sure ssh itself has bound its forwarding port before probing through PortProxy.
    if tokio::time::timeout(
        Duration::from_millis(400),
        TcpStream::connect(("127.0.0.1", ssh_local_port)),
    )
    .await
    .map(|r| r.is_ok())
    .unwrap_or(false)
        == false
    {
        return ProbeResult::NotListeningYet;
    }

    let Ok(Ok(mut stream)) = tokio::time::timeout(
        Duration::from_millis(600),
        TcpStream::connect(("127.0.0.1", local_port)),
    )
    .await
    else {
        return ProbeResult::NotListeningYet;
    };

    let req = format!(
        "HEAD / HTTP/1.1\r\nHost: localhost:{local_port}\r\nConnection: close\r\n\r\n"
    );
    if stream.write_all(req.as_bytes()).await.is_err() {
        return ProbeResult::RemoteRefused;
    }

    let mut buf = [0u8; 64];
    match tokio::time::timeout(Duration::from_secs(2), stream.read(&mut buf)).await {
        Ok(Ok(n)) if n > 0 && is_ready_http_response(&buf[..n]) => ProbeResult::Ready,
        Ok(Ok(n)) if n > 0 && parse_http_status(&buf[..n]) == Some(502) => {
            ProbeResult::NotListeningYet
        }
        Ok(Ok(0)) => ProbeResult::RemoteRefused,
        Ok(Err(_)) => ProbeResult::RemoteRefused,
        _ => ProbeResult::NotListeningYet,
    }
}

async fn run_supervisor(
    mut rx: mpsc::UnboundedReceiver<ControlMsg>,
    shared: Arc<Mutex<TunnelSnapshot>>,
    on_change: StateCallback,
) {
    let mut target: Option<(String, u16)> = None;
    // Where it was connected last, for connecting again after a disconnect.
    let mut last = None;
    let mut backoff_secs: u64 = 1;

    loop {
        let Some((host, remote_port)) = target.clone() else {
            // Disconnected while it waited to try again: nothing is tried any more, and it says so.
            let now = shared.lock().unwrap().clone();
            if now.status != TunnelStatus::Idle {
                update_snapshot(
                    &shared,
                    &on_change,
                    TunnelSnapshot {
                        host: now.host,
                        remote_port: now.remote_port,
                        message: Some("연결이 해제되었습니다.".into()),
                        ..TunnelSnapshot::default()
                    },
                );
            }
            match rx.recv().await {
                Some(ControlMsg::Connect { host, remote_port }) => {
                    target = Some((host, remote_port));
                    backoff_secs = 1;
                }
                Some(ControlMsg::Reconnect) => {
                    target = last.clone();
                    backoff_secs = 1;
                }
                Some(ControlMsg::Disconnect) => {}
                Some(ControlMsg::Shutdown) | None => break,
            }
            continue;
        };
        last = target.clone();

        // If preferred port (e.g. 8770) is already serving labdeck via an existing tunnel
        // for this host, share it directly so browser/terminal/app all use localhost:8770.
        // If that external tunnel later closes, we seamlessly take over port 8770 ourselves.
        if !is_port_free(remote_port)
            && probe_existing_labdeck(remote_port).await
            && !existing_tunnel_conflicts_with_host(remote_port, &host).await
        {
            backoff_secs = 1;
            let url = format!("http://localhost:{remote_port}/");
            update_snapshot(
                &shared,
                &on_change,
                TunnelSnapshot {
                    status: TunnelStatus::Connected,
                    host: Some(host.clone()),
                    remote_port,
                    local_port: Some(remote_port),
                    port_fallback: false,
                    shared_tunnel: true,
                    url: Some(url),
                    message: Some(format!("{host}의 기존 터널을 공유 중 (localhost:{remote_port})")),
                    last_error: None,
                },
            );

            let mut check_interval = tokio::time::interval(Duration::from_secs(5));
            check_interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            // Consume immediate first tick
            check_interval.tick().await;

            let mut should_shutdown = false;
            loop {
                tokio::select! {
                    _ = check_interval.tick() => {
                        if !probe_existing_labdeck(remote_port).await {
                            // External tunnel dropped — immediately take over ourselves.
                            update_snapshot(
                                &shared,
                                &on_change,
                                TunnelSnapshot {
                                    status: TunnelStatus::Reconnecting,
                                    host: Some(host.clone()),
                                    remote_port,
                                    local_port: Some(remote_port),
                                    port_fallback: false,
                                    shared_tunnel: false,
                                    url: None,
                                    message: Some(format!("기존 터널이 닫혀 {host}에 직접 터널을 엽니다…")),
                                    last_error: None,
                                },
                            );
                            break;
                        }
                    }
                    msg = rx.recv() => {
                        match msg {
                            Some(ControlMsg::Connect { host: new_host, remote_port: new_port }) => {
                                target = Some((new_host, new_port));
                                backoff_secs = 1;
                                break;
                            }
                            Some(ControlMsg::Reconnect) => {
                                backoff_secs = 1;
                                break;
                            }
                            Some(ControlMsg::Disconnect) => {
                                target = None;
                                backoff_secs = 1;
                                update_snapshot(
                                    &shared,
                                    &on_change,
                                    TunnelSnapshot {
                                        status: TunnelStatus::Idle,
                                        host: Some(host.clone()),
                                        remote_port,
                                        local_port: None,
                                        port_fallback: false,
                                        shared_tunnel: false,
                                        url: None,
                                        message: Some("연결이 해제되었습니다.".into()),
                                        last_error: None,
                                    },
                                );
                                break;
                            }
                            Some(ControlMsg::Shutdown) | None => {
                                should_shutdown = true;
                                break;
                            }
                        }
                    }
                }
            }
            if should_shutdown {
                break;
            }
            continue;
        }

        let (local_port, port_fallback) = match pick_local_port(remote_port) {
            Ok(pair) => pair,
            Err(err) => {
                update_snapshot(
                    &shared,
                    &on_change,
                    TunnelSnapshot {
                        status: TunnelStatus::Error,
                        host: Some(host.clone()),
                        remote_port,
                        local_port: None,
                        port_fallback: false,
                        shared_tunnel: false,
                        url: None,
                        message: Some("로컬 포트를 열지 못했습니다.".into()),
                        last_error: Some(err),
                    },
                );
                if !wait_or_control(&mut rx, Duration::from_secs(5), &mut target, &mut backoff_secs).await {
                    break;
                }
                continue;
            }
        };

        let (ssh_local_port, mut proxy) = if port_fallback {
            match pick_ephemeral_port() {
                Ok(ephemeral) => match PortProxy::start(local_port, ephemeral, remote_port).await {
                    Ok(p) => (ephemeral, Some(p)),
                    Err(err) => {
                        update_snapshot(
                            &shared,
                            &on_change,
                            TunnelSnapshot {
                                status: TunnelStatus::Error,
                                host: Some(host.clone()),
                                remote_port,
                                local_port: None,
                                port_fallback: true,
                                shared_tunnel: false,
                                url: None,
                                message: Some("로컬 프록시를 시작하지 못했습니다.".into()),
                                last_error: Some(err),
                            },
                        );
                        if !wait_or_control(&mut rx, Duration::from_secs(3), &mut target, &mut backoff_secs).await {
                            break;
                        }
                        continue;
                    }
                },
                Err(err) => {
                    update_snapshot(
                        &shared,
                        &on_change,
                        TunnelSnapshot {
                            status: TunnelStatus::Error,
                            host: Some(host.clone()),
                            remote_port,
                            local_port: None,
                            port_fallback: true,
                            shared_tunnel: false,
                            url: None,
                            message: Some("임시 포트를 열지 못했습니다.".into()),
                            last_error: Some(err),
                        },
                    );
                    if !wait_or_control(&mut rx, Duration::from_secs(3), &mut target, &mut backoff_secs).await {
                        break;
                    }
                    continue;
                }
            }
        } else {
            (local_port, None)
        };

        let is_retry = backoff_secs > 1;
        update_snapshot(
            &shared,
            &on_change,
            TunnelSnapshot {
                status: if is_retry {
                    TunnelStatus::Reconnecting
                } else {
                    TunnelStatus::Connecting
                },
                host: Some(host.clone()),
                remote_port,
                local_port: Some(local_port),
                port_fallback,
                shared_tunnel: false,
                url: None,
                message: Some(format!("{host}에 SSH 터널을 여는 중…")),
                last_error: None,
            },
        );

        let forward_spec = format!("{ssh_local_port}:127.0.0.1:{remote_port}");
        let mut cmd = Command::new("/usr/bin/ssh");
        cmd.arg("-N")
            .arg("-L")
            .arg(&forward_spec)
            .arg("-o")
            .arg("ExitOnForwardFailure=no")
            .arg("-o")
            .arg("ServerAliveInterval=10")
            .arg("-o")
            .arg("ServerAliveCountMax=3")
            .arg("-o")
            .arg("ConnectTimeout=10")
            .arg("-o")
            .arg("BatchMode=yes")
            .arg("--")
            .arg(&host)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .kill_on_drop(true);

        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(err) => {
                if let Some(p) = proxy.take() {
                    p.stop();
                }
                update_snapshot(
                    &shared,
                    &on_change,
                    TunnelSnapshot {
                        status: TunnelStatus::Error,
                        host: Some(host.clone()),
                        remote_port,
                        local_port: None,
                        port_fallback,
                        shared_tunnel: false,
                        url: None,
                        message: Some("ssh를 실행하지 못했습니다.".into()),
                        last_error: Some(err.to_string()),
                    },
                );
                if !wait_or_control(&mut rx, Duration::from_secs(backoff_secs), &mut target, &mut backoff_secs).await {
                    break;
                }
                backoff_secs = (backoff_secs * 2).min(15);
                continue;
            }
        };

        let stderr_lines = Arc::new(Mutex::new(VecDeque::<String>::with_capacity(12)));
        if let Some(stderr) = child.stderr.take() {
            let buf = Arc::clone(&stderr_lines);
            tokio::spawn(async move {
                let mut reader = BufReader::new(stderr).lines();
                while let Ok(Some(line)) = reader.next_line().await {
                    let trimmed = line.trim();
                    if !trimmed.is_empty() {
                        let mut guard = buf.lock().unwrap();
                        if guard.len() >= 12 {
                            guard.pop_front();
                        }
                        guard.push_back(trimmed.to_string());
                    }
                }
            });
        }

        let started_at = Instant::now();
        let mut connected = false;
        let mut remote_refused_count: u32 = 0;
        let mut probe_interval = tokio::time::interval(Duration::from_millis(300));
        probe_interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

        let mut should_shutdown = false;
        let mut manual_reset = false;

        loop {
            tokio::select! {
                status = child.wait() => {
                    let stderr_text = {
                        let lines = stderr_lines.lock().unwrap();
                        if lines.is_empty() {
                            None
                        } else {
                            Some(lines.iter().cloned().collect::<Vec<_>>().join("\n"))
                        }
                    };
                    let exit_desc = match status {
                        Ok(s) => format!("ssh 종료 ({s})"),
                        Err(e) => format!("ssh 오류: {e}"),
                    };
                    let detail = stderr_text.unwrap_or(exit_desc);
                    if started_at.elapsed() >= Duration::from_secs(15) {
                        backoff_secs = 1;
                    }
                    update_snapshot(
                        &shared,
                        &on_change,
                        TunnelSnapshot {
                            status: TunnelStatus::Reconnecting,
                            host: Some(host.clone()),
                            remote_port,
                            local_port: Some(local_port),
                            port_fallback,
                            shared_tunnel: false,
                            url: None,
                            message: Some(format!("연결이 끊어졌습니다. {backoff_secs}초 뒤 다시 연결합니다…")),
                            last_error: Some(detail),
                        },
                    );
                    break;
                }
                _ = probe_interval.tick(), if !connected => {
                    match probe_labdeck(ssh_local_port, local_port).await {
                        ProbeResult::Ready => {
                            connected = true;
                            backoff_secs = 1;
                            let url = format!("http://localhost:{local_port}/");
                            update_snapshot(
                                &shared,
                                &on_change,
                                TunnelSnapshot {
                                    status: TunnelStatus::Connected,
                                    host: Some(host.clone()),
                                    remote_port,
                                    local_port: Some(local_port),
                                    port_fallback,
                                    shared_tunnel: false,
                                    url: Some(url),
                                    message: Some(format!("{host}에 연결됨 (localhost:{local_port})")),
                                    last_error: None,
                                },
                            );
                        }
                        ProbeResult::RemoteRefused => {
                            remote_refused_count += 1;
                            if remote_refused_count == 3 {
                                update_snapshot(
                                    &shared,
                                    &on_change,
                                    TunnelSnapshot {
                                        status: TunnelStatus::Connecting,
                                        host: Some(host.clone()),
                                        remote_port,
                                        local_port: Some(local_port),
                                        port_fallback,
                                        shared_tunnel: false,
                                        url: None,
                                        message: Some(format!(
                                            "{host}에 SSH는 연결되었으나 원격 포트 {remote_port}에서 labdeck이 응답하지 않습니다. 대기 중…"
                                        )),
                                        last_error: None,
                                    },
                                );
                            }
                        }
                        ProbeResult::NotListeningYet => {
                            let own_bind_failed = {
                                let needle = format!("cannot listen to port: {ssh_local_port}");
                                stderr_lines
                                    .lock()
                                    .unwrap()
                                    .iter()
                                    .any(|l| l.contains(&needle))
                            };
                            if own_bind_failed {
                                update_snapshot(
                                    &shared,
                                    &on_change,
                                    TunnelSnapshot {
                                        status: TunnelStatus::Reconnecting,
                                        host: Some(host.clone()),
                                        remote_port,
                                        local_port: Some(local_port),
                                        port_fallback,
                                        shared_tunnel: false,
                                        url: None,
                                        message: Some("로컬 터널 포트를 열지 못해 다른 포트로 다시 시도합니다…".into()),
                                        last_error: None,
                                    },
                                );
                                break;
                            }
                        }
                    }
                }
                msg = rx.recv() => {
                    match msg {
                        Some(ControlMsg::Connect { host: new_host, remote_port: new_port }) => {
                            target = Some((new_host, new_port));
                            backoff_secs = 1;
                            manual_reset = true;
                            break;
                        }
                        Some(ControlMsg::Reconnect) => {
                            backoff_secs = 1;
                            manual_reset = true;
                            break;
                        }
                        Some(ControlMsg::Disconnect) => {
                            target = None;
                            backoff_secs = 1;
                            manual_reset = true;
                            update_snapshot(
                                &shared,
                                &on_change,
                                TunnelSnapshot {
                                    status: TunnelStatus::Idle,
                                    host: Some(host.clone()),
                                    remote_port,
                                    local_port: None,
                                    port_fallback: false,
                                    shared_tunnel: false,
                                    url: None,
                                    message: Some("연결이 해제되었습니다.".into()),
                                    last_error: None,
                                },
                            );
                            break;
                        }
                        Some(ControlMsg::Shutdown) | None => {
                            should_shutdown = true;
                            break;
                        }
                    }
                }
            }
        }

        // Always terminate ssh child and proxy cleanly before restarting or exiting.
        let _ = child.kill().await;
        let _ = child.wait().await;
        if let Some(p) = proxy.take() {
            p.stop();
        }

        if should_shutdown {
            break;
        }
        if manual_reset {
            continue;
        }

        // Wait backoff period before automatic reconnect (interruptible by control messages).
        let delay = Duration::from_secs(backoff_secs);
        backoff_secs = (backoff_secs * 2).min(15);
        if !wait_or_control(&mut rx, delay, &mut target, &mut backoff_secs).await {
            break;
        }
    }
}

async fn wait_or_control(
    rx: &mut mpsc::UnboundedReceiver<ControlMsg>,
    delay: Duration,
    target: &mut Option<(String, u16)>,
    backoff_secs: &mut u64,
) -> bool {
    tokio::select! {
        _ = tokio::time::sleep(delay) => true,
        msg = rx.recv() => match msg {
            Some(ControlMsg::Connect { host, remote_port }) => {
                *target = Some((host, remote_port));
                *backoff_secs = 1;
                true
            }
            Some(ControlMsg::Reconnect) => {
                *backoff_secs = 1;
                true
            }
            Some(ControlMsg::Disconnect) => {
                *target = None;
                *backoff_secs = 1;
                true
            }
            Some(ControlMsg::Shutdown) | None => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn probe_rejects_502_and_accepts_labdeck_responses() {
        assert!(!is_ready_http_response(b"HTTP/1.1 502 Bad Gateway\r\n"));
        assert!(!is_ready_http_response(b"HTTP/1.1 503 Service Unavailable\r\n"));
        assert!(is_ready_http_response(b"HTTP/1.1 200 OK\r\n"));
        assert!(is_ready_http_response(b"HTTP/1.1 302 Found\r\n"));
        assert!(is_ready_http_response(b"HTTP/1.1 401 Unauthorized\r\n"));
    }

    #[test]
    fn detects_labdeck_auth_state_fingerprint() {
        let valid = b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n\r\n{\"configured\":true,\"authed\":false}";
        assert!(is_labdeck_auth_state_response(valid));

        let other = b"HTTP/1.1 200 OK\r\n\r\n{\"hello\":\"world\"}";
        assert!(!is_labdeck_auth_state_response(other));

        let err = b"HTTP/1.1 404 Not Found\r\n\r\n{\"configured\":true,\"authed\":false}";
        assert!(!is_labdeck_auth_state_response(err));
    }

    #[test]
    fn detects_when_existing_ssh_belongs_to_different_host() {
        let hosts = vec![
            SshHost {
                alias: "Alpha".into(),
                hostname: Some("alpha.example.org".into()),
                user: Some("kim".into()),
                port: Some(2222),
                proxy_jump: None,
            },
            SshHost {
                alias: "Beta".into(),
                hostname: Some("beta.example.org".into()),
                user: Some("lee".into()),
                port: Some(2222),
                proxy_jump: None,
            },
        ];

        assert!(!cmdline_conflicts_with_target("ssh Alpha", "Alpha", &hosts));
        assert!(!cmdline_conflicts_with_target("ssh -N kim@alpha.example.org", "Alpha", &hosts));
        assert!(cmdline_conflicts_with_target("ssh Alpha", "Beta", &hosts));
        assert!(cmdline_conflicts_with_target("ssh kim@alpha.example.org", "Beta", &hosts));
        assert!(!cmdline_conflicts_with_target("ssh: /tmp/cm [mux]", "Alpha", &hosts));
    }

    fn free_port() -> u16 {
        pick_ephemeral_port().unwrap()
    }

    fn wait_for(tunnel: &TunnelManager, wanted: impl Fn(&TunnelSnapshot) -> bool) -> TunnelSnapshot {
        for _ in 0..200 {
            let now = tunnel.snapshot();
            if wanted(&now) {
                return now;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        panic!("still {:?}", tunnel.snapshot());
    }

    /// A tunnel to a host there is none of, whose ssh has ended: it waits to try again.
    fn failing() -> TunnelManager {
        let tunnel = TunnelManager::new(Arc::new(|_| {}));
        tunnel.connect("labdeck-test.invalid".into(), free_port());
        wait_for(&tunnel, |now| now.last_error.is_some());
        tunnel
    }

    #[test]
    fn disconnecting_while_it_waits_to_try_again_is_shown() {
        let tunnel = failing();
        let port = tunnel.snapshot().remote_port;
        tunnel.disconnect();
        let now = wait_for(&tunnel, |now| now.status == TunnelStatus::Idle);
        assert_eq!((now.host.as_deref(), now.last_error), (Some("labdeck-test.invalid"), None));
        assert_eq!((now.remote_port, now.local_port), (port, None));
        tunnel.shutdown();
    }

    #[test]
    fn reconnecting_after_disconnecting_connects_again() {
        let tunnel = failing();
        let port = tunnel.snapshot().remote_port;
        tunnel.disconnect();
        wait_for(&tunnel, |now| now.status == TunnelStatus::Idle);
        tunnel.reconnect();
        let now = wait_for(&tunnel, |now| now.status != TunnelStatus::Idle);
        assert_eq!(now.host.as_deref(), Some("labdeck-test.invalid"));
        assert_eq!(now.remote_port, port);
        tunnel.shutdown();
    }

    #[test]
    fn ssh_has_ended_when_the_app_is_told_it_may_quit() {
        use std::io::Read;
        // Takes ssh's connection and never answers, so ssh stays.
        let server = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let host = format!("ssh://nobody@{}", server.local_addr().unwrap());
        let tunnel = TunnelManager::new(Arc::new(|_| {}));
        tunnel.connect(host, free_port());
        let (mut ssh, _) = server.accept().unwrap();
        std::thread::sleep(Duration::from_millis(300));
        tunnel.shutdown();
        ssh.set_nonblocking(true).unwrap();
        // What ssh said first, then the end of the connection rather than a wait for more.
        let ended = ssh.read_to_end(&mut Vec::new());
        assert!(!ended.is_err_and(|e| e.kind() == std::io::ErrorKind::WouldBlock));
    }
}
