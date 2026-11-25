//! Times one keystroke: a byte sent over the terminal WebSocket until its echo comes back.
//! That covers the server, tmux and the shell's echo, so it is an upper bound on the server's share.
//!
//! usage: cargo run --release --example latency_bench -- PORT COOKIE PANE [COUNT]

use std::time::{Duration, Instant};

use futures_util::{SinkExt, StreamExt};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::Message;

#[tokio::main]
async fn main() {
    let mut args = std::env::args().skip(1);
    let port = args.next().expect("PORT");
    let cookie = args.next().expect("COOKIE");
    let pane = args.next().expect("PANE");
    let count: usize = args.next().and_then(|n| n.parse().ok()).unwrap_or(200);

    let url = format!("ws://localhost:{port}/ws/term?pane={}&mode=native", pane.replace('%', "%25"));
    let mut request = url.into_client_request().unwrap();
    request.headers_mut().insert("cookie", cookie.parse().unwrap());
    request.headers_mut().insert("origin", format!("http://localhost:{port}").parse().unwrap());
    let (mut ws, _) = tokio_tungstenite::connect_async(request).await.expect("connect");

    // Let the first screen arrive before timing anything.
    while let Ok(Some(_)) = tokio::time::timeout(Duration::from_millis(500), ws.next()).await {}

    let mut times = Vec::with_capacity(count);
    for n in 0..count {
        let key = b'a' + (n % 26) as u8;
        let started = Instant::now();
        ws.send(Message::Binary(vec![key].into())).await.unwrap();
        loop {
            match tokio::time::timeout(Duration::from_secs(5), ws.next()).await {
                Ok(Some(Ok(Message::Binary(data)))) if data.contains(&key) => break,
                Ok(Some(Ok(_))) => continue,
                other => panic!("no echo for key {n}: {other:?}"),
            }
        }
        times.push(started.elapsed());
        if n % 40 == 39 {
            // Clear the line before it wraps.
            ws.send(Message::Binary(vec![0x15].into())).await.unwrap();
            while let Ok(Some(_)) = tokio::time::timeout(Duration::from_millis(50), ws.next()).await {}
        }
    }
    ws.send(Message::Binary(vec![0x15].into())).await.unwrap();
    times.sort();
    let ms = |d: Duration| d.as_secs_f64() * 1000.0;
    println!(
        "keys: {count}, median {:.2} ms, p95 {:.2} ms, max {:.2} ms",
        ms(times[count / 2]),
        ms(times[count * 95 / 100]),
        ms(times[count - 1])
    );
}
