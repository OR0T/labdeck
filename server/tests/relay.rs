mod common;
use axum::extract::ws::{Message, WebSocketUpgrade};
use axum::http::HeaderMap;
use axum::routing::{any, get, post};
use axum::{Json, Router};
use common::{spawn_app, TestApp};
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};

fn put(path: &std::path::Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// A tool of the user's listening on `port`, in the made-up /proc.
fn running(app: &TestApp, comm: &str, port: u16) {
    let me = unsafe { libc::getuid() };
    let proc_dir = app.proc_dir.path();
    put(&proc_dir.join("100/stat"), &format!("100 ({comm}) S 1 100 100 0 -1 0 0 0 0 0 0 0 0 0 20 0 1 0 100 1000000 10 0 0\n"));
    put(&proc_dir.join("100/status"), &format!("Name:\t{comm}\nUid:\t{me}\t{me}\t{me}\t{me}\n"));
    std::fs::create_dir_all(proc_dir.join("100/fd")).unwrap();
    let _ = std::os::unix::fs::symlink("socket:[11]", proc_dir.join("100/fd/3"));
    let line = format!("   0: 0100007F:{port:04X} 00000000:0000 0A 00000000:00000000 00:00000000 00000000  {me}        0 11 1 0000000000000000 100 0 0 10 0\n");
    put(&proc_dir.join("net/tcp"), &format!("head\n{line}"));
}

/// A stand-in tool that tells what it was asked.
async fn tool() -> u16 {
    let seen = |headers: HeaderMap, body: String| async move {
        let text = |name: &str| headers.get(name).and_then(|v| v.to_str().ok()).map(str::to_string);
        (
            [("x-tool", "yes"), ("content-security-policy", "default-src 'unsafe-inline'")],
            Json(json!({"host": text("host"), "origin": text("origin"), "cookie": text("cookie"), "body": body})),
        )
    };
    let router = Router::new()
        .route("/seen", any(seen))
        .route("/teapot", post(|| async { (axum::http::StatusCode::IM_A_TEAPOT, "short and stout") }))
        .route(
            "/cookies",
            get(|| async {
                let mut headers = HeaderMap::new();
                for cookie in ["own=1; Path=/", "wide=1; Domain=labdeck.localhost; Path=/api", "labdeck_session=x; Path=/api", "LABDECK_RELAY=x", "sly=1; path=/; DOMAIN = labdeck.localhost"] {
                    headers.append("set-cookie", cookie.parse().unwrap());
                }
                headers
            }),
        )
        .route(
            "/ws",
            get(|upgrade: WebSocketUpgrade| async {
                upgrade.on_upgrade(|mut socket| async move {
                    while let Some(Ok(Message::Text(text))) = socket.recv().await {
                        let _ = socket.send(Message::Text(format!("echo {text}").into())).await;
                    }
                })
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    port
}

fn relay_host(app: &TestApp, tool: u16) -> String {
    format!("p{tool}.labdeck.localhost:{}", app.port)
}

/// A client that follows no redirects and keeps no cookies, so each header is the test's own.
fn bare() -> reqwest::Client {
    reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).build().unwrap()
}

/// Signs in, takes a ticket for the tool and trades it for the relay cookie.
async fn enter(app: &TestApp, signed: &reqwest::Client, tool: u16) -> String {
    let ticket: Value = signed.post(app.url("/api/relay/ticket")).json(&json!({"port": tool})).send().await.unwrap().json().await.unwrap();
    let ticket = ticket["ticket"].as_str().unwrap();
    let entered = bare().get(app.url(&format!("/__labdeck/enter?ticket={ticket}&to=%2Fseen%3Fa%3D1"))).header("host", relay_host(app, tool)).send().await.unwrap();
    assert_eq!(entered.status(), 303);
    assert_eq!(entered.headers()["location"], "/seen?a=1");
    let cookie = entered.headers()["set-cookie"].to_str().unwrap();
    assert!(cookie.contains("HttpOnly") && cookie.contains("SameSite=Lax") && cookie.contains("Path=/"), "{cookie}");
    cookie.split(';').next().unwrap().to_string()
}

#[tokio::test]
async fn a_tool_is_reached_through_labdecks_own_port_under_its_own_name() {
    let tool = tool().await;
    let app = spawn_app().await;
    let signed = app.login().await;
    running(&app, "sunlight", tool);
    let cookie = enter(&app, &signed, tool).await;
    let host = relay_host(&app, tool);

    let got = bare()
        .post(app.url("/seen"))
        .header("host", &host)
        .header("origin", format!("http://{host}"))
        .header("cookie", format!("{cookie}; theirs=1"))
        .body("hello tool")
        .send()
        .await
        .unwrap();
    assert_eq!(got.status(), 200);
    assert_eq!(got.headers()["x-tool"], "yes");
    // The tool's own policy is passed on; labdeck's is for labdeck's pages only.
    assert_eq!(got.headers()["content-security-policy"], "default-src 'unsafe-inline'");
    let seen: Value = got.json().await.unwrap();
    // The tool sees the request as if it had come to its own port from its own page.
    assert_eq!(seen, json!({"host": format!("localhost:{tool}"), "origin": format!("http://localhost:{tool}"), "cookie": "theirs=1", "body": "hello tool"}));

    let odd = bare().post(app.url("/teapot")).header("host", &host).header("cookie", &cookie).send().await.unwrap();
    assert_eq!((odd.status().as_u16(), odd.text().await.unwrap().as_str()), (418, "short and stout"));
}

#[tokio::test]
async fn the_relay_needs_a_ticket_from_a_signed_in_device() {
    let tool = tool().await;
    let app = spawn_app().await;
    let host = relay_host(&app, tool);
    assert_eq!(app.client.post(app.url("/api/relay/ticket")).json(&json!({"port": tool})).send().await.unwrap().status(), 401);
    let signed = app.login().await;
    running(&app, "sunlight", tool);

    // The ping tells a device that this name reaches labdeck; it tells nothing else.
    let ping = bare().get(app.url("/__labdeck/ping")).header("host", &host).send().await.unwrap();
    assert_eq!(ping.status(), 204);
    for cookie in ["", "labdeck_relay=made-up"] {
        let refused = bare().get(app.url("/seen")).header("host", &host).header("cookie", cookie).send().await.unwrap();
        assert_eq!(refused.status(), 401, "{cookie}");
        assert!(refused.headers().get("x-tool").is_none());
    }
    assert_eq!(bare().get(app.url("/__labdeck/enter?ticket=made-up&to=/")).header("host", &host).send().await.unwrap().status(), 401);

    // A ticket works once, and only for the port it was made for.
    let ticket: Value = signed.post(app.url("/api/relay/ticket")).json(&json!({"port": tool})).send().await.unwrap().json().await.unwrap();
    let enter_url = app.url(&format!("/__labdeck/enter?ticket={}&to=//evil.example/", ticket["ticket"].as_str().unwrap()));
    let other_host = relay_host(&app, tool.wrapping_add(1));
    assert_eq!(bare().get(&enter_url).header("host", &other_host).send().await.unwrap().status(), 401);
    let first = bare().get(&enter_url).header("host", &host).send().await.unwrap();
    assert_eq!(first.status(), 303);
    assert_eq!(first.headers()["location"], "/", "an address that leaves the tool is not followed");
    assert_eq!(bare().get(&enter_url).header("host", &host).send().await.unwrap().status(), 401);

    // The app's own session cookie is no pass for the relay, and the relay's is none for the app.
    let cookie = first.headers()["set-cookie"].to_str().unwrap().split(';').next().unwrap().to_string();
    assert_eq!(bare().get(app.url("/api/reviews")).header("cookie", &cookie).send().await.unwrap().status(), 401);
    assert_eq!(bare().get(app.url("/seen")).header("host", &host).header("cookie", app.cookie().await).send().await.unwrap().status(), 401);
}

#[tokio::test]
async fn only_running_tools_are_relayed_and_only_while_the_device_is_signed_in() {
    let tool = tool().await;
    let app = spawn_app().await;
    let signed = app.login().await;
    // Something of mine listens there, but it is not one of the tools.
    assert_eq!(signed.post(app.url("/api/relay/ticket")).json(&json!({"port": tool})).send().await.unwrap().status(), 404);

    running(&app, "sunlight", tool);
    let cookie = enter(&app, &signed, tool).await;
    let host = relay_host(&app, tool);
    let get = || bare().get(app.url("/seen")).header("host", &host).header("cookie", &cookie).send();
    assert_eq!(get().await.unwrap().status(), 200);

    // A request from another site's page is refused even with the cookie.
    let foreign = bare().post(app.url("/seen")).header("host", &host).header("cookie", &cookie).header("origin", "http://evil.example").send().await.unwrap();
    assert_eq!(foreign.status(), 403);

    // The tool stops: its port may be someone else's next.
    std::fs::remove_dir_all(app.proc_dir.path().join("100")).unwrap();
    app.clock.advance(10);
    assert_eq!(get().await.unwrap().status(), 404);
    running(&app, "sunlight", tool);
    app.clock.advance(10);
    assert_eq!(get().await.unwrap().status(), 200);

    assert_eq!(signed.post(app.url("/api/auth/logout")).send().await.unwrap().status(), 204);
    assert_eq!(get().await.unwrap().status(), 401);
}

#[tokio::test]
async fn a_websocket_goes_through_the_relay() {
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;
    let tool = tool().await;
    let app = spawn_app().await;
    let signed = app.login().await;
    running(&app, "sunlight", tool);
    let cookie = enter(&app, &signed, tool).await;

    let mut request = format!("ws://127.0.0.1:{}/ws", app.port).into_client_request().unwrap();
    request.headers_mut().insert("host", relay_host(&app, tool).parse().unwrap());
    request.headers_mut().insert("cookie", cookie.parse().unwrap());
    let (mut socket, _) = tokio_tungstenite::connect_async(request).await.unwrap();
    socket.send(tokio_tungstenite::tungstenite::Message::Text("하나".into())).await.unwrap();
    let answer = socket.next().await.unwrap().unwrap();
    assert_eq!(answer.into_text().unwrap().as_str(), "echo 하나");

    let mut unsigned = format!("ws://127.0.0.1:{}/ws", app.port).into_client_request().unwrap();
    unsigned.headers_mut().insert("host", relay_host(&app, tool).parse().unwrap());
    assert!(tokio_tungstenite::connect_async(unsigned).await.is_err());
}

#[tokio::test]
async fn other_names_are_still_refused() {
    let app = spawn_app().await;
    for host in [format!("p80.labdeck.localhost:{}", app.port + 1), format!("pabc.labdeck.localhost:{}", app.port), format!("p80.localhost:{}", app.port), format!("p80.labdeck.evil.example:{}", app.port), format!("x.p80.labdeck.localhost:{}", app.port), format!("evil.localhost:{}", app.port)] {
        let got = bare().get(app.url("/__labdeck/ping")).header("host", &host).send().await.unwrap();
        assert_eq!(got.status(), 403, "{host}");
    }
}

#[tokio::test]
async fn the_app_itself_answers_as_labdeck_localhost() {
    let app = spawn_app().await;
    let host = format!("labdeck.localhost:{}", app.port);
    assert_eq!(bare().get(app.url("/api/health")).header("host", &host).send().await.unwrap().status(), 200);
    // A change made from its own page is let through; from another page it is not.
    let own = bare().post(app.url("/api/auth/logout")).header("host", &host).header("origin", format!("http://{host}")).send().await.unwrap();
    assert_ne!(own.status(), 403);
    let other = bare().post(app.url("/api/auth/logout")).header("host", &host).header("origin", "http://localhost:1").send().await.unwrap();
    assert_eq!(other.status(), 403);
}

#[tokio::test]
async fn opening_a_tool_does_not_keep_other_devices_signed_in() {
    let tool = tool().await;
    let app = spawn_app().await;
    let remembered = app.login().await;
    running(&app, "sunlight", tool);
    // A device signed in without "remember" opens the tool once and is then left alone.
    let brief = app.login_again().await;
    let cookie = enter(&app, &brief, tool).await;
    let host = relay_host(&app, tool);
    let get = || bare().get(app.url("/seen")).header("host", &host).header("cookie", &cookie).send();
    assert_eq!(get().await.unwrap().status(), 200);

    // Another device opening tools must not count as use of the first one.
    app.clock.advance(11 * 3600);
    enter(&app, &remembered, tool).await;
    app.clock.advance(2 * 3600);
    assert_eq!(get().await.unwrap().status(), 401, "its twelve hours are over");
    assert_eq!(brief.get(app.url("/api/reviews")).send().await.unwrap().status(), 401);
}

#[tokio::test]
async fn a_joined_websocket_ends_when_the_device_is_signed_out() {
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;
    let tool = tool().await;
    let app = spawn_app().await;
    let signed = app.login().await;
    running(&app, "sunlight", tool);
    let cookie = enter(&app, &signed, tool).await;
    let mut request = format!("ws://127.0.0.1:{}/ws", app.port).into_client_request().unwrap();
    request.headers_mut().insert("host", relay_host(&app, tool).parse().unwrap());
    request.headers_mut().insert("cookie", cookie.parse().unwrap());
    let (mut socket, _) = tokio_tungstenite::connect_async(request).await.unwrap();
    socket.send(tokio_tungstenite::tungstenite::Message::Text("a".into())).await.unwrap();
    assert_eq!(socket.next().await.unwrap().unwrap().into_text().unwrap().as_str(), "echo a");

    assert_eq!(signed.post(app.url("/api/auth/logout")).send().await.unwrap().status(), 204);
    let ended = tokio::time::timeout(std::time::Duration::from_secs(3), socket.next()).await.expect("the socket is closed");
    assert!(!matches!(ended, Some(Ok(tokio_tungstenite::tungstenite::Message::Text(_)))));
}

#[tokio::test]
async fn a_cookie_planted_by_a_tool_page_neither_locks_the_user_out_nor_reaches_other_hosts() {
    let tool = tool().await;
    let app = spawn_app().await;
    let signed = app.login().await;
    running(&app, "sunlight", tool);
    let cookie = enter(&app, &signed, tool).await;
    let host = relay_host(&app, tool);

    // A planted cookie of the same name comes first in what the browser sends.
    let shadowed = bare().get(app.url("/seen")).header("host", &host).header("cookie", format!("labdeck_relay=planted; {cookie}")).send().await.unwrap();
    assert_eq!(shadowed.status(), 200);
    let session = app.cookie().await;
    let shadowed = bare().get(app.url("/api/reviews")).header("cookie", format!("labdeck_session=planted; {session}")).send().await.unwrap();
    assert_eq!(shadowed.status(), 200);

    // What a tool sets stays on its own host and cannot use labdeck's names.
    let set = bare().get(app.url("/cookies")).header("host", &host).header("cookie", &cookie).send().await.unwrap();
    let kept: Vec<_> = set.headers().get_all("set-cookie").iter().map(|v| v.to_str().unwrap().to_string()).collect();
    assert_eq!(kept, ["own=1; Path=/"]);
}

#[tokio::test]
async fn a_page_of_another_origin_cannot_make_requests_through_the_relay() {
    let tool = tool().await;
    let app = spawn_app().await;
    let signed = app.login().await;
    running(&app, "sunlight", tool);
    let cookie = enter(&app, &signed, tool).await;
    let host = relay_host(&app, tool);
    let get = |site: &'static str, mode: &'static str| bare().get(app.url("/seen")).header("host", &host).header("cookie", &cookie).header("sec-fetch-site", site).header("sec-fetch-mode", mode).send();
    // Another tool's page (the same site, so the cookie comes along) loading this one as an
    // image or script: browsers send no Origin on that.
    assert_eq!(get("same-site", "no-cors").await.unwrap().status(), 403);
    assert_eq!(get("cross-site", "no-cors").await.unwrap().status(), 403);
    assert_eq!(get("same-site", "cors").await.unwrap().status(), 403);
    // The tool's own page, the frame being opened by the app, and a typed address.
    assert_eq!(get("same-origin", "cors").await.unwrap().status(), 200);
    assert_eq!(get("same-site", "navigate").await.unwrap().status(), 200);
    assert_eq!(get("none", "navigate").await.unwrap().status(), 200);
    let posted = bare().post(app.url("/seen")).header("host", &host).header("cookie", &cookie).header("sec-fetch-site", "same-site").header("sec-fetch-mode", "navigate").send().await.unwrap();
    assert_eq!(posted.status(), 403, "a form posted from another page");
}

#[tokio::test]
async fn enter_leads_only_to_an_address_on_the_tool() {
    let tool = tool().await;
    let app = spawn_app().await;
    let signed = app.login().await;
    running(&app, "sunlight", tool);
    let host = relay_host(&app, tool);
    // A tab or a newline is dropped by browsers, which would turn "/<tab>/host" into "//host".
    for to in ["/%09/evil.example/", "/%0A/evil.example/", "/%5Cevil.example/", "https://evil.example/", "%2F%2Fevil.example", "/a%00b"] {
        let ticket: Value = signed.post(app.url("/api/relay/ticket")).json(&json!({"port": tool})).send().await.unwrap().json().await.unwrap();
        let url = app.url(&format!("/__labdeck/enter?ticket={}&to={to}", ticket["ticket"].as_str().unwrap()));
        let entered = bare().get(url).header("host", &host).send().await.unwrap();
        assert_eq!(entered.headers()["location"], "/", "{to}");
    }
    // One name per tool: the same port written another way is not a relay name.
    for odd in [format!("p0{tool}.labdeck.localhost:{}", app.port), format!("p0.labdeck.localhost:{}", app.port)] {
        assert_eq!(bare().get(app.url("/__labdeck/ping")).header("host", &odd).send().await.unwrap().status(), 403, "{odd}");
    }
}
