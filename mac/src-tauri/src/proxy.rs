//! Lightweight local HTTP/WebSocket port-rewriting proxy.
//!
//! Used ONLY when the Mac's port 8770 is already occupied and the app falls back to another
//! local port (e.g. 8771). Because labdeck's server (`guard.rs` and `relay.rs`) validates
//! `Host` and `Origin` against its own configured port (8770), this proxy rewrites
//! `:<local_port>` to `:<remote_port>` on request headers (`Host`, `Origin`, `Referer`) and
//! `:<remote_port>` back to `:<local_port>` on response `Location` headers, while streaming
//! HTTP bodies and upgraded WebSockets concurrently without buffering whole payloads.

use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{watch, Semaphore};
use tokio::task::JoinHandle;

const MAX_CONNS: usize = 256;
const HEAD_TIMEOUT: Duration = Duration::from_secs(30);

pub struct PortProxy {
    shutdown: watch::Sender<bool>,
    task: JoinHandle<()>,
}

impl PortProxy {
    pub async fn start(
        local_port: u16,
        upstream_port: u16,
        remote_port: u16,
    ) -> Result<Self, String> {
        let listener_v4 = TcpListener::bind(("127.0.0.1", local_port))
            .await
            .map_err(|e| format!("failed to bind 127.0.0.1:{local_port}: {e}"))?;
        let listener_v6 = TcpListener::bind(("::1", local_port)).await.ok();

        let (tx, mut rx) = watch::channel(false);
        let permits = Arc::new(Semaphore::new(MAX_CONNS));
        let task = tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = rx.changed() => break,
                    res = listener_v4.accept() => {
                        if let Ok((stream, _)) = res {
                            if let Ok(permit) = Arc::clone(&permits).try_acquire_owned() {
                                let conn_rx = rx.clone();
                                tokio::spawn(handle_conn(stream, local_port, upstream_port, remote_port, conn_rx, permit));
                            }
                        }
                    }
                    res = accept_optional(&listener_v6) => {
                        if let Some(Ok((stream, _))) = res {
                            if let Ok(permit) = Arc::clone(&permits).try_acquire_owned() {
                                let conn_rx = rx.clone();
                                tokio::spawn(handle_conn(stream, local_port, upstream_port, remote_port, conn_rx, permit));
                            }
                        }
                    }
                }
            }
        });

        Ok(Self { shutdown: tx, task })
    }

    pub fn stop(self) {
        let _ = self.shutdown.send(true);
        self.task.abort();
    }
}

async fn accept_optional(
    listener: &Option<TcpListener>,
) -> Option<std::io::Result<(TcpStream, std::net::SocketAddr)>> {
    match listener {
        Some(l) => Some(l.accept().await),
        None => std::future::pending().await,
    }
}

async fn handle_conn(
    mut client: TcpStream,
    local_port: u16,
    upstream_port: u16,
    remote_port: u16,
    mut shutdown: watch::Receiver<bool>,
    _permit: tokio::sync::OwnedSemaphorePermit,
) {
    let Ok(Ok(upstream)) = tokio::time::timeout(
        Duration::from_secs(5),
        TcpStream::connect(("127.0.0.1", upstream_port)),
    )
    .await
    else {
        let _ = client
            .write_all(b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
            .await;
        return;
    };

    let (mut client_read, mut client_write) = client.into_split();
    let (mut upstream_read, mut upstream_write) = upstream.into_split();

    let c2u = async {
        // Scope header buffers so they are freed before entering long-lived streaming/WebSocket copy.
        let ok = {
            let mut req_buf = Vec::with_capacity(4096);
            let mut chunk = [0u8; 4096];
            let head_read = tokio::time::timeout(HEAD_TIMEOUT, async {
                loop {
                    match client_read.read(&mut chunk).await {
                        Ok(0) => return None,
                        Ok(n) => {
                            req_buf.extend_from_slice(&chunk[..n]);
                            if let Some(pos) = find_header_end(&req_buf) {
                                return Some(pos);
                            }
                            if req_buf.len() > 64 * 1024 {
                                return Some(req_buf.len());
                            }
                        }
                        Err(_) => return None,
                    }
                }
            })
            .await;
            let Ok(Some(header_end)) = head_read else {
                // Nothing is asked any more, so no answer is waited for either.
                let _ = upstream_write.shutdown().await;
                return;
            };

            let (rewritten_req, _is_upgrade) =
                rewrite_request_head(&req_buf[..header_end], local_port, remote_port);
            if upstream_write.write_all(&rewritten_req).await.is_err() {
                false
            } else if header_end < req_buf.len()
                && upstream_write.write_all(&req_buf[header_end..]).await.is_err()
            {
                false
            } else {
                true
            }
        };
        if !ok {
            return;
        }

        let _ = tokio::io::copy(&mut client_read, &mut upstream_write).await;
        let _ = upstream_write.shutdown().await;
    };

    let u2c = async {
        let ok = {
            let mut resp_buf = Vec::with_capacity(4096);
            let mut chunk = [0u8; 4096];
            // No limit: an upload is read to its end before it is answered.
            let head_read = async {
                loop {
                    match upstream_read.read(&mut chunk).await {
                        Ok(0) => {
                            if !resp_buf.is_empty() {
                                let _ = client_write.write_all(&resp_buf).await;
                            }
                            let _ = client_write.shutdown().await;
                            return None;
                        }
                        Ok(n) => {
                            resp_buf.extend_from_slice(&chunk[..n]);
                            if let Some(pos) = find_header_end(&resp_buf) {
                                return Some(pos);
                            }
                            if resp_buf.len() > 64 * 1024 {
                                return Some(resp_buf.len());
                            }
                        }
                        Err(_) => return None,
                    }
                }
            }
            .await;
            let Some(resp_end) = head_read else {
                return;
            };

            let rewritten_resp =
                rewrite_response_head(&resp_buf[..resp_end], local_port, remote_port);
            if client_write.write_all(&rewritten_resp).await.is_err() {
                false
            } else if resp_end < resp_buf.len()
                && client_write.write_all(&resp_buf[resp_end..]).await.is_err()
            {
                false
            } else {
                true
            }
        };
        if !ok {
            return;
        }

        let _ = tokio::io::copy(&mut upstream_read, &mut client_write).await;
        let _ = client_write.shutdown().await;
    };

    tokio::select! {
        _ = async { tokio::join!(c2u, u2c) } => {}
        _ = shutdown.changed() => {}
    }
}

fn find_header_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4)
        .position(|w| w == b"\r\n\r\n")
        .map(|i| i + 4)
}

fn rewrite_request_head(head: &[u8], local_port: u16, remote_port: u16) -> (Vec<u8>, bool) {
    let Ok(text) = std::str::from_utf8(head) else {
        return (head.to_vec(), false);
    };
    let from = format!(":{local_port}");
    let to = format!(":{remote_port}");

    let mut lines = text.split("\r\n");
    let Some(first_line) = lines.next() else {
        return (head.to_vec(), false);
    };

    let mut is_upgrade = false;
    let mut raw_headers: Vec<&str> = Vec::new();
    for line in lines {
        if line.is_empty() {
            break;
        }
        if let Some((name, val)) = line.split_once(':') {
            if name.eq_ignore_ascii_case("upgrade") && !val.trim().is_empty() {
                is_upgrade = true;
            }
        }
        raw_headers.push(line);
    }

    let mut out = String::with_capacity(head.len() + 32);
    out.push_str(first_line);
    out.push_str("\r\n");

    let mut saw_connection = false;
    for line in raw_headers {
        if let Some((name, val)) = line.split_once(':') {
            if name.eq_ignore_ascii_case("host")
                || name.eq_ignore_ascii_case("origin")
                || name.eq_ignore_ascii_case("referer")
            {
                let replaced = val.replace(&from, &to);
                out.push_str(name);
                out.push(':');
                out.push_str(&replaced);
                out.push_str("\r\n");
                continue;
            }
            if !is_upgrade && name.eq_ignore_ascii_case("connection") {
                saw_connection = true;
                out.push_str("Connection: close\r\n");
                continue;
            }
        }
        out.push_str(line);
        out.push_str("\r\n");
    }

    if !is_upgrade && !saw_connection {
        out.push_str("Connection: close\r\n");
    }
    out.push_str("\r\n");

    (out.into_bytes(), is_upgrade)
}

fn rewrite_response_head(head: &[u8], local_port: u16, remote_port: u16) -> Vec<u8> {
    let Ok(text) = std::str::from_utf8(head) else {
        return head.to_vec();
    };
    let from = format!(":{remote_port}");
    let to = format!(":{local_port}");

    let mut lines = text.split("\r\n");
    let Some(first_line) = lines.next() else {
        return head.to_vec();
    };
    let is_switching = first_line.contains(" 101 ");

    let mut out = String::with_capacity(head.len() + 32);
    out.push_str(first_line);
    out.push_str("\r\n");

    let mut saw_connection = false;
    for line in lines {
        if line.is_empty() {
            break;
        }
        if let Some((name, val)) = line.split_once(':') {
            if name.eq_ignore_ascii_case("location") {
                out.push_str(name);
                out.push(':');
                out.push_str(&val.replace(&from, &to));
                out.push_str("\r\n");
                continue;
            }
            if !is_switching && name.eq_ignore_ascii_case("connection") {
                saw_connection = true;
                out.push_str("Connection: close\r\n");
                continue;
            }
        }
        out.push_str(line);
        out.push_str("\r\n");
    }
    if !is_switching && !saw_connection {
        out.push_str("Connection: close\r\n");
    }
    out.push_str("\r\n");
    out.into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rewrites_host_origin_and_connection_for_http() {
        let req = b"POST /api/auth HTTP/1.1\r\nHost: localhost:8771\r\nOrigin: http://localhost:8771\r\nConnection: keep-alive\r\n\r\n";
        let (out, upgrade) = rewrite_request_head(req, 8771, 8770);
        assert!(!upgrade);
        let s = String::from_utf8(out).unwrap();
        assert!(s.contains("Host: localhost:8770\r\n"));
        assert!(s.contains("Origin: http://localhost:8770\r\n"));
        assert!(s.contains("Connection: close\r\n"));
    }

    #[test]
    fn preserves_websocket_upgrade_and_rewrites_relay_host() {
        let req = b"GET /ws HTTP/1.1\r\nHost: p8785-abc.labdeck.localhost:8771\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\r\n";
        let (out, upgrade) = rewrite_request_head(req, 8771, 8770);
        assert!(upgrade);
        let s = String::from_utf8(out).unwrap();
        assert!(s.contains("Host: p8785-abc.labdeck.localhost:8770\r\n"));
        assert!(s.contains("Connection: Upgrade\r\n"));
    }

    #[test]
    fn rewrites_referer_and_preserves_sec_fetch_for_framed_relay() {
        let req = b"GET / HTTP/1.1\r\nHost: p8785-abc.labdeck.localhost:8771\r\nReferer: http://localhost:8771/\r\nSec-Fetch-Site: cross-site\r\nSec-Fetch-Mode: navigate\r\nSec-Fetch-Dest: iframe\r\n\r\n";
        let (out, upgrade) = rewrite_request_head(req, 8771, 8770);
        assert!(!upgrade);
        let s = String::from_utf8(out).unwrap();
        assert!(s.contains("Host: p8785-abc.labdeck.localhost:8770\r\n"));
        assert!(s.contains("Referer: http://localhost:8770/\r\n"));
        assert!(s.contains("Sec-Fetch-Site: cross-site\r\n"));
        assert!(s.contains("Sec-Fetch-Mode: navigate\r\n"));
        assert!(s.contains("Sec-Fetch-Dest: iframe\r\n"));
    }

    #[test]
    fn rewrites_location_back_to_local_port() {
        let resp = b"HTTP/1.1 302 Found\r\nLocation: http://localhost:8770/login\r\n\r\n";
        let out = rewrite_response_head(resp, 8771, 8770);
        let s = String::from_utf8(out).unwrap();
        assert!(s.contains("Location: http://localhost:8771/login\r\n"));
        assert!(s.contains("Connection: close\r\n"));
    }

    #[tokio::test]
    async fn streams_large_post_without_deadlock() {
        let upstream = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let upstream_port = upstream.local_addr().unwrap().port();

        let local_probe = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let local_port = local_probe.local_addr().unwrap().port();
        drop(local_probe);

        let proxy = PortProxy::start(local_port, upstream_port, 8770).await.unwrap();

        let server = tokio::spawn(async move {
            let (mut sock, _) = upstream.accept().await.unwrap();
            let mut received = Vec::new();
            let mut buf = [0u8; 4096];
            loop {
                let n = sock.read(&mut buf).await.unwrap();
                if n == 0 {
                    break;
                }
                received.extend_from_slice(&buf[..n]);
                if received.len() >= 100_000 {
                    break;
                }
            }
            let text = String::from_utf8_lossy(&received);
            assert!(text.contains("Host: localhost:8770\r\n"));
            let resp = b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok";
            sock.write_all(resp).await.unwrap();
        });

        let mut client = TcpStream::connect(("127.0.0.1", local_port)).await.unwrap();
        let body = vec![b'x'; 100_000];
        let head = format!(
            "POST /upload HTTP/1.1\r\nHost: localhost:{local_port}\r\nContent-Length: {}\r\n\r\n",
            body.len()
        );
        client.write_all(head.as_bytes()).await.unwrap();
        client.write_all(&body).await.unwrap();

        let mut resp = Vec::new();
        client.read_to_end(&mut resp).await.unwrap();
        let resp_str = String::from_utf8(resp).unwrap();
        assert!(resp_str.ends_with("\r\n\r\nok"));

        server.await.unwrap();
        proxy.stop();
    }

    #[tokio::test]
    async fn stop_cancels_inflight_connection() {
        let upstream = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let upstream_port = upstream.local_addr().unwrap().port();

        let local_probe = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let local_port = local_probe.local_addr().unwrap().port();
        drop(local_probe);

        let proxy = PortProxy::start(local_port, upstream_port, 8770).await.unwrap();

        let accept_task = tokio::spawn(async move {
            let (_sock, _) = upstream.accept().await.unwrap();
            // Hold upstream open indefinitely without responding.
            tokio::time::sleep(Duration::from_secs(30)).await;
        });

        let mut client = TcpStream::connect(("127.0.0.1", local_port)).await.unwrap();
        client
            .write_all(format!("GET / HTTP/1.1\r\nHost: localhost:{local_port}\r\n\r\n").as_bytes())
            .await
            .unwrap();

        proxy.stop();

        // Client read should see EOF promptly once proxy stops.
        let mut buf = [0u8; 64];
        let res = tokio::time::timeout(Duration::from_secs(2), client.read(&mut buf)).await;
        assert!(matches!(res, Ok(Ok(0)) | Ok(Err(_))));
        accept_task.abort();
    }

    #[tokio::test]
    async fn an_answer_that_takes_long_to_begin_arrives() {
        let upstream = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let upstream_port = upstream.local_addr().unwrap().port();
        let local_port = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap().local_addr().unwrap().port();
        let proxy = PortProxy::start(local_port, upstream_port, 8770).await.unwrap();

        let mut client = TcpStream::connect(("127.0.0.1", local_port)).await.unwrap();
        client.write_all(format!("POST /upload HTTP/1.1\r\nHost: localhost:{local_port}\r\n\r\n").as_bytes()).await.unwrap();
        let (mut server, _) = upstream.accept().await.unwrap();
        let mut asked = [0u8; 1024];
        assert!(server.read(&mut asked).await.unwrap() > 0);

        // A large upload, or a file that is converted first.
        tokio::time::pause();
        tokio::time::advance(HEAD_TIMEOUT + Duration::from_secs(1)).await;
        tokio::time::resume();
        tokio::time::sleep(Duration::from_millis(50)).await;
        server.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok").await.unwrap();
        drop(server);

        let mut answer = Vec::new();
        let read = tokio::time::timeout(Duration::from_secs(2), client.read_to_end(&mut answer)).await;
        assert!(read.is_ok() && answer.ends_with(b"\r\n\r\nok"), "{read:?} {:?}", String::from_utf8_lossy(&answer));
        proxy.stop();
    }

    #[tokio::test]
    async fn a_connection_that_asks_nothing_is_let_go() {
        let upstream = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let upstream_port = upstream.local_addr().unwrap().port();
        let local_port = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap().local_addr().unwrap().port();
        let proxy = PortProxy::start(local_port, upstream_port, 8770).await.unwrap();

        // Browsers open connections ahead.
        let _client = TcpStream::connect(("127.0.0.1", local_port)).await.unwrap();
        let (mut server, _) = upstream.accept().await.unwrap();
        tokio::time::sleep(Duration::from_millis(50)).await;
        tokio::time::pause();
        tokio::time::advance(HEAD_TIMEOUT + Duration::from_secs(1)).await;
        tokio::time::resume();
        let ended = tokio::time::timeout(Duration::from_secs(2), server.read(&mut [0u8; 16])).await;
        assert!(matches!(ended, Ok(Ok(0))), "{ended:?}");
        proxy.stop();
    }
}
