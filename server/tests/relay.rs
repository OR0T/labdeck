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
        .route("/quiet", get(|| async { [("referrer-policy", "no-referrer")] }))
        .route("/loud", get(|| async { [("referrer-policy", "unsafe-url")] }))
        .route("/teapot", post(|| async { (axum::http::StatusCode::IM_A_TEAPOT, "short and stout") }))
        .route(
            "/cookies",
            get(|| async {
                let mut headers = HeaderMap::new();
                for cookie in ["own=1; Path=/", "wide=1; Domain=labdeck.localhost; Path=/api", "labdeck_session=x; Path=/api", "LABDECK_X=x", "sly=1; path=/; DOMAIN = labdeck.localhost"] {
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

/// A client that follows no redirects and keeps no cookies, so each header is the test's own.
fn bare() -> reqwest::Client {
    reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).build().unwrap()
}

/// Asks for the tool's relay name as the signed-in device and gives the host to use.
async fn open(app: &TestApp, signed: &reqwest::Client, tool: u16) -> String {
    let opened = signed.post(app.url("/api/relay/open")).json(&json!({"port": tool})).send().await.unwrap();
    assert_eq!(opened.status(), 200);
    let opened: Value = opened.json().await.unwrap();
    let name = opened["name"].as_str().unwrap();
    assert!(name.starts_with(&format!("p{tool}-")) && name.len() == format!("p{tool}-").len() + 32, "{name}");
    format!("{name}.labdeck.localhost:{}", app.port)
}

#[tokio::test]
async fn a_tool_is_reached_through_labdecks_own_port_under_its_own_name() {
    let tool = tool().await;
    let app = spawn_app().await;
    let signed = app.login().await;
    running(&app, "sunlight", tool);
    let host = open(&app, &signed, tool).await;

    // No cookie is involved: the name is the pass, so a frame in any browser carries it.
    let got = bare()
        .post(app.url("/seen"))
        .header("host", &host)
        .header("origin", format!("http://{host}"))
        .header("cookie", "labdeck_session=x; theirs=1")
        .body("hello tool")
        .send()
        .await
        .unwrap();
    assert_eq!(got.status(), 200);
    assert_eq!(got.headers()["x-tool"], "yes");
    // The tool's own policy is passed on; labdeck's is for labdeck's pages only.
    assert_eq!(got.headers()["content-security-policy"], "default-src 'unsafe-inline'");
    // The name must not leave with a link to another site.
    assert_eq!(got.headers()["referrer-policy"], "same-origin");
    let seen: Value = got.json().await.unwrap();
    // The tool sees the request as if it had come to its own port from its own page.
    assert_eq!(seen, json!({"host": format!("localhost:{tool}"), "origin": format!("http://localhost:{tool}"), "cookie": "theirs=1", "body": "hello tool"}));

    let odd = bare().post(app.url("/teapot")).header("host", &host).send().await.unwrap();
    assert_eq!((odd.status().as_u16(), odd.text().await.unwrap().as_str()), (418, "short and stout"));
    let quiet = bare().get(app.url("/quiet")).header("host", &host).send().await.unwrap();
    assert_eq!(quiet.headers()["referrer-policy"], "no-referrer", "the tool's own choice stands when it tells no more");
    let loud = bare().get(app.url("/loud")).header("host", &host).send().await.unwrap();
    assert_eq!(loud.headers()["referrer-policy"], "same-origin", "a tool cannot choose to send the name along");
}

#[tokio::test]
async fn a_relay_name_is_given_to_a_signed_in_device_and_stays_the_same() {
    let tool = tool().await;
    let app = spawn_app().await;
    assert_eq!(app.client.post(app.url("/api/relay/open")).json(&json!({"port": tool})).send().await.unwrap().status(), 401);
    let signed = app.login().await;
    running(&app, "sunlight", tool);
    let host = open(&app, &signed, tool).await;
    // The same name every time, so what the tool keeps in the browser under it is kept.
    assert_eq!(open(&app, &signed, tool).await, host);
    let other = app.login_again().await;
    let theirs = open(&app, &other, tool).await;
    assert_ne!(theirs, host, "each device has a name of its own");

    let token = host.split_once('-').unwrap().1.split('.').next().unwrap();
    let made_up = "0123456789abcdef0123456789abcdef";
    for name in [format!("p{tool}-{made_up}"), format!("p{}-{token}", tool.wrapping_add(1))] {
        let refused = app.session().await.on(bare().get(app.url("/seen")).header("host", format!("{name}.labdeck.localhost:{}", app.port))).send().await.unwrap();
        assert_eq!(refused.status(), 401, "{name}");
        assert!(refused.headers().get("x-tool").is_none());
    }
    // The name is no pass for the app itself.
    assert_eq!(bare().get(app.url("/api/reviews")).header("host", &host).send().await.unwrap().status(), 404);
}

#[tokio::test]
async fn a_relay_name_cannot_be_worked_out_from_a_leaked_cookie() {
    let tool = tool().await;
    let app = spawn_app().await;
    app.login().await;
    running(&app, "sunlight", tool);
    // Another port of localhost is sent the cookie, and the device's name for a tool must not
    // follow from it as it once did: a hash of the hash of the cookie and the port.
    let response = common::client().post(app.url("/api/auth/login")).json(&json!({"password": common::PASSWORD})).send().await.unwrap();
    let cookie = response.headers()["set-cookie"].to_str().unwrap().split(';').next().unwrap().to_string();
    let token = cookie.trim_start_matches("labdeck_session=");
    let mut pass = labdeck::auth::sha256_hex(&format!("labdeck relay {} {tool}", labdeck::auth::sha256_hex(token)));
    pass.truncate(32);
    let host = format!("p{tool}-{pass}.labdeck.localhost:{}", app.port);
    let refused = bare().get(app.url("/seen")).header("host", &host).send().await.unwrap();
    assert_eq!(refused.status(), 401);
    assert!(refused.headers().get("x-tool").is_none());
}

#[tokio::test]
async fn only_running_tools_are_relayed_and_only_while_the_device_is_signed_in() {
    let tool = tool().await;
    let app = spawn_app().await;
    let signed = app.login().await;
    // Something of mine listens there, but it is not one of the tools.
    assert_eq!(signed.post(app.url("/api/relay/open")).json(&json!({"port": tool})).send().await.unwrap().status(), 404);

    running(&app, "sunlight", tool);
    let host = open(&app, &signed, tool).await;
    let get = || bare().get(app.url("/seen")).header("host", &host).send();
    assert_eq!(get().await.unwrap().status(), 200);

    // A request from another site's page is refused.
    let foreign = bare().post(app.url("/seen")).header("host", &host).header("origin", "http://evil.example").send().await.unwrap();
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
async fn a_tool_that_does_not_answer_gets_no_relay_name() {
    // Listed as a tool, but nothing accepts on its port: the screen tells so instead of a frame.
    let port = {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.local_addr().unwrap().port()
    };
    let app = spawn_app().await;
    let signed = app.login().await;
    running(&app, "sunlight", port);
    assert_eq!(signed.post(app.url("/api/relay/open")).json(&json!({"port": port})).send().await.unwrap().status(), 404);
}

#[tokio::test]
async fn a_websocket_goes_through_the_relay() {
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;
    let tool = tool().await;
    let app = spawn_app().await;
    let signed = app.login().await;
    running(&app, "sunlight", tool);
    let host = open(&app, &signed, tool).await;

    let mut request = format!("ws://127.0.0.1:{}/ws", app.port).into_client_request().unwrap();
    request.headers_mut().insert("host", host.parse().unwrap());
    let (mut socket, _) = tokio_tungstenite::connect_async(request).await.unwrap();
    socket.send(tokio_tungstenite::tungstenite::Message::Text("하나".into())).await.unwrap();
    let answer = socket.next().await.unwrap().unwrap();
    assert_eq!(answer.into_text().unwrap().as_str(), "echo 하나");

    let mut unsigned = format!("ws://127.0.0.1:{}/ws", app.port).into_client_request().unwrap();
    unsigned.headers_mut().insert("host", format!("p{tool}-0123456789abcdef0123456789abcdef.labdeck.localhost:{}", app.port).parse().unwrap());
    assert!(tokio_tungstenite::connect_async(unsigned).await.is_err());
}

#[tokio::test]
async fn other_names_are_still_refused() {
    let app = spawn_app().await;
    let t = "0123456789abcdef0123456789abcdef";
    let own = app.port;
    for host in [
        format!("p80-{t}.labdeck.localhost:{}", own + 1),
        format!("pabc-{t}.labdeck.localhost:{own}"),
        format!("p80.labdeck.localhost:{own}"),
        format!("p80-short.labdeck.localhost:{own}"),
        format!("p80-{}.labdeck.localhost:{own}", t.to_uppercase()),
        // One name per tool: the same port written another way is not a relay name.
        format!("p080-{t}.labdeck.localhost:{own}"),
        format!("p0-{t}.labdeck.localhost:{own}"),
        format!("p80-{t}.localhost:{own}"),
        format!("p80-{t}.labdeck.evil.example:{own}"),
        format!("x.p80-{t}.labdeck.localhost:{own}"),
        format!("evil.localhost:{own}"),
    ] {
        let got = bare().get(app.url("/seen")).header("host", &host).send().await.unwrap();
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
    let host = open(&app, &brief, tool).await;
    let get = || bare().get(app.url("/seen")).header("host", &host).send();
    assert_eq!(get().await.unwrap().status(), 200);

    // Another device opening tools must not count as use of the first one.
    app.clock.advance(11 * 3600);
    let theirs = open(&app, &remembered, tool).await;
    assert_eq!(bare().get(app.url("/seen")).header("host", &theirs).send().await.unwrap().status(), 200);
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
    let host = open(&app, &signed, tool).await;
    let mut request = format!("ws://127.0.0.1:{}/ws", app.port).into_client_request().unwrap();
    request.headers_mut().insert("host", host.parse().unwrap());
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
    let host = open(&app, &signed, tool).await;

    // A planted cookie of the same name comes first in what the browser sends.
    let session = app.session().await;
    let shadowed = bare().get(app.url("/api/reviews")).header("cookie", format!("labdeck_session=planted; {}", session.cookie)).header(common::KEY_HEADER, &session.key).send().await.unwrap();
    assert_eq!(shadowed.status(), 200);

    // What a tool sets stays on its own host and cannot use labdeck's names.
    let set = bare().get(app.url("/cookies")).header("host", &host).send().await.unwrap();
    let kept: Vec<_> = set.headers().get_all("set-cookie").iter().map(|v| v.to_str().unwrap().to_string()).collect();
    assert_eq!(kept, ["own=1; Path=/"]);
}

#[tokio::test]
async fn a_page_of_another_origin_cannot_make_requests_through_the_relay() {
    let tool = tool().await;
    let app = spawn_app().await;
    let signed = app.login().await;
    running(&app, "sunlight", tool);
    let host = open(&app, &signed, tool).await;
    let get = |site: &'static str, mode: &'static str| bare().get(app.url("/seen")).header("host", &host).header("sec-fetch-site", site).header("sec-fetch-mode", mode).send();
    // A page that learned the name (a tool can read its own) loading it as an image or script.
    assert_eq!(get("same-site", "no-cors").await.unwrap().status(), 403);
    assert_eq!(get("cross-site", "no-cors").await.unwrap().status(), 403);
    assert_eq!(get("same-site", "cors").await.unwrap().status(), 403);
    // The tool's own page, the frame being opened by the app, and a typed address.
    assert_eq!(get("same-origin", "cors").await.unwrap().status(), 200);
    assert_eq!(get("same-site", "navigate").await.unwrap().status(), 200);
    assert_eq!(get("none", "navigate").await.unwrap().status(), 200);
    let posted = bare().post(app.url("/seen")).header("host", &host).header("sec-fetch-site", "same-site").header("sec-fetch-mode", "navigate").send().await.unwrap();
    assert_eq!(posted.status(), 403, "a form posted from another page");
}

/// A stand-in reader: a page, and something that is not a page.
async fn reader() -> u16 {
    let router = Router::new()
        .route("/", get(|| async { axum::response::Html("<!doctype html><html><head><title>reader</title></head><body><div id=pages></div></body></html>") }))
        .route("/bare", get(|| async { axum::response::Html("<p>no head here</p>") }))
        .route(
            "/streamed",
            get(|| async {
                let parts = ["<html><head>", "</head><body>streamed</body></html>"].map(Ok::<_, std::io::Error>);
                ([("content-type", "text/html")], axum::body::Body::from_stream(futures_util::stream::iter(parts)))
            }),
        )
        .route("/packed", get(|| async { ([("content-type", "text/html"), ("content-encoding", "gzip")], vec![0x1f_u8, 0x8b, 0x08]) }))
        .route("/data", get(|| async { Json(json!({"html": "</head>"})) }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    port
}

const SCHEME: &str = r#"<script src="/__labdeck/scheme.js"></script><script src="/__labdeck/storage.js"></script>"#;

#[tokio::test]
async fn a_tools_page_gets_the_scheme_script_and_nothing_else_is_touched() {
    let tool = reader().await;
    let app = spawn_app().await;
    let signed = app.login().await;
    running(&app, "sunlight", tool);
    let host = open(&app, &signed, tool).await;
    let get = |path: &'static str| bare().get(app.url(path)).header("host", &host).header("accept", "text/html,*/*").send();

    let page = get("/").await.unwrap().text().await.unwrap();
    assert_eq!(page, format!("<!doctype html><html><head>{SCHEME}<title>reader</title></head><body><div id=pages></div></body></html>"));
    // A page without a head has no place for it.
    assert_eq!(get("/bare").await.unwrap().text().await.unwrap(), "<p>no head here</p>");
    // A page sent in pieces is put together first.
    assert_eq!(get("/streamed").await.unwrap().text().await.unwrap(), format!("<html><head>{SCHEME}</head><body>streamed</body></html>"));
    // What is not a page, or cannot be read, passes as it is.
    assert_eq!(get("/data").await.unwrap().json::<Value>().await.unwrap(), json!({"html": "</head>"}));
    assert_eq!(get("/packed").await.unwrap().bytes().await.unwrap().as_ref(), [0x1f, 0x8b, 0x08]);
    // Asked for as something other than a page, it passes as it is.
    let untouched = bare().get(app.url("/")).header("host", &host).send().await.unwrap().text().await.unwrap();
    assert!(!untouched.contains("__labdeck"), "{untouched}");

    let script = bare().get(app.url("/__labdeck/scheme.js")).header("host", &host).send().await.unwrap();
    assert_eq!(script.status(), 200);
    assert!(script.headers()["content-type"].to_str().unwrap().contains("javascript"));
    assert!(script.text().await.unwrap().contains("prefers-color-scheme"));
    // labdeck keeps no other address of its own under the tool's name.
    assert_eq!(bare().get(app.url("/__labdeck/ink.json")).header("host", &host).send().await.unwrap().status(), 404);
}

#[tokio::test]
async fn a_tools_local_storage_is_kept_by_labdeck_for_that_tool_whatever_its_port() {
    let (first, second) = (tool().await, tool().await);
    let app = spawn_app().await;
    let signed = app.login().await;
    // One tool listening on both ports, as two of its instances would.
    running(&app, "sunlight", first);
    let me = unsafe { libc::getuid() };
    let _ = std::os::unix::fs::symlink("socket:[12]", app.proc_dir.path().join("100/fd/4"));
    let line = |port: u16, inode: u32| format!("   0: 0100007F:{port:04X} 00000000:0000 0A 00000000:00000000 00:00000000 00000000  {me}        0 {inode} 1 0000000000000000 100 0 0 10 0\n");
    put(&app.proc_dir.path().join("net/tcp"), &format!("head\n{}{}", line(first, 11), line(second, 12)));
    let host = open(&app, &signed, first).await;
    let script = |host: String| {
        let app = &app;
        async move {
            let answer = bare().get(app.url("/__labdeck/storage.js")).header("host", &host).send().await.unwrap();
            assert_eq!(answer.status(), 200);
            assert_eq!(answer.headers()["cache-control"], "no-store");
            answer.text().await.unwrap()
        }
    };
    let store = |host: &String, body: Value| bare().post(app.url("/__labdeck/storage")).header("host", host).header("origin", format!("http://{host}")).json(&body).send();
    // Nothing kept yet.
    assert!(script(host.clone()).await.starts_with("self.__labdeckKept = {};\n"));

    assert_eq!(store(&host, json!({"split": "0.4", "translation": "1", "gone": "x"})).await.unwrap().status(), 204);
    assert_eq!(store(&host, json!({"gone": null, "split": "0.6"})).await.unwrap().status(), 204);
    assert!(script(host.clone()).await.starts_with(r#"self.__labdeckKept = {"split":"0.6","translation":"1"};"#));

    // The same tool under another port has it too.
    let again = open(&app, &signed, second).await;
    assert!(script(again.clone()).await.starts_with(r#"self.__labdeckKept = {"split":"0.6","translation":"1"};"#));

    // Only names with text or null, and only from the tool's own page.
    assert_eq!(store(&again, json!({"split": 3})).await.unwrap().status(), 400);
    assert_eq!(store(&again, json!(["split"])).await.unwrap().status(), 400);
    let elsewhere = bare().post(app.url("/__labdeck/storage")).header("host", &again).header("origin", "http://evil.example").json(&json!({"split": "1"})).send().await.unwrap();
    assert_eq!(elsewhere.status(), 403);
    assert!(script(again).await.contains(r#""split":"0.6""#));
}

#[tokio::test]
async fn the_relay_reaches_a_shared_page() {
    // Another account's page, which answers the review list as tex-mcp's does.
    let router = Router::new()
        .route("/paper", get(|| async { Json(json!({"main_file": "main.tex", "watch_dir": "/home/kim/paper", "compiling": false, "comments": {"open": 0}, "sections": []})) }))
        .route("/hello", get(|| async { "from kim's page" }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let app = common::spawn_app_with(|config| config.shared_pages = true).await;
    let signed = app.login().await;
    let other = unsafe { libc::getuid() } + 1;
    let proc_dir = app.proc_dir.path();
    put(&proc_dir.join("100/stat"), "100 (tex-mcp) S 1 100 100 0 -1 0 0 0 0 0 0 0 0 0 20 0 1 0 100 1000000 10 0 0\n");
    put(&proc_dir.join("100/status"), &format!("Name:\ttex-mcp\nUid:\t{other}\t{other}\t{other}\t{other}\n"));
    let line = format!("   0: 0100007F:{port:04X} 00000000:0000 0A 00000000:00000000 00:00000000 00000000  {other}        0 11 1 0000000000000000 100 0 0 10 0\n");
    put(&proc_dir.join("net/tcp"), &format!("head\n{line}"));
    // The Reviews screen lists it first, as it does before a page is opened.
    assert_eq!(signed.get(app.url("/api/reviews")).send().await.unwrap().status(), 200);
    let host = open(&app, &signed, port).await;
    let got = bare().get(app.url("/hello")).header("host", &host).send().await.unwrap();
    assert_eq!((got.status().as_u16(), got.text().await.unwrap().as_str()), (200, "from kim's page"));
}

#[tokio::test]
async fn datadeck_through_the_relay_gets_its_token_and_its_own_host() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let token = |headers: &HeaderMap| headers.get("x-datadeck-token").and_then(|v| v.to_str().ok()).map(str::to_string);
    // As datadeck: its own address only for its token, and never for a page.
    let launch = move |headers: HeaderMap| async move {
        if token(&headers).as_deref() != Some("secret") || headers.contains_key("origin") || headers.contains_key("sec-fetch-site") {
            return (axum::http::StatusCode::FORBIDDEN, Json(json!({})));
        }
        (axum::http::StatusCode::OK, Json(json!({"url": format!("http://localhost:{port}/?token=secret"), "home": format!("http://localhost:{port}")})))
    };
    let seen = move |headers: HeaderMap| async move {
        let text = |name: &str| headers.get(name).and_then(|v| v.to_str().ok()).map(str::to_string);
        Json(json!({"host": text("host"), "origin": text("origin"), "cookie": text("cookie"), "token": token(&headers)}))
    };
    let router = Router::new().route("/api/launch", post(launch)).route("/seen", any(seen));
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });

    let account = tempfile::tempdir().unwrap();
    put(&account.path().join(".local/share/datadeck/session.json"), &json!({"token": "secret", "port": port, "pid": 1}).to_string());
    let home = account.path().to_path_buf();
    let app = common::spawn_app_with(|config| config.account = home).await;
    let signed = app.login().await;
    running(&app, "datadeck", port);
    let host = open(&app, &signed, port).await;

    let got: Value = bare().get(app.url("/seen")).header("host", &host).header("cookie", "labdeck_session=x; theirs=1").send().await.unwrap().json().await.unwrap();
    assert_eq!(got, json!({"host": format!("localhost:{port}"), "origin": null, "cookie": "theirs=1", "token": "secret"}));
    let posted = bare().post(app.url("/seen")).header("host", &host).header("origin", format!("http://{host}")).send().await.unwrap();
    assert_eq!(posted.status(), 200);
    let posted: Value = posted.json().await.unwrap();
    assert_eq!((posted["origin"].as_str(), posted["token"].as_str()), (Some(format!("http://localhost:{port}").as_str()), Some("secret")));
}

/// A stand-in datadeck that answers its list, its launch and `/hello` to anyone, and notes every
/// token it is sent, with the address it was sent to.
async fn datadeck_noting_tokens(seen: std::sync::Arc<std::sync::Mutex<Vec<String>>>) -> u16 {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let note = move |uri: axum::http::Uri, headers: HeaderMap| {
        let seen = seen.clone();
        async move {
            if let Some(token) = headers.get("x-datadeck-token").and_then(|v| v.to_str().ok()) {
                seen.lock().unwrap().push(format!("{}:{token}", uri.path()));
            }
            Json(json!({"projects": [{"path": "/w/a.datadeck", "name": "a", "open": true}], "url": format!("http://localhost:{port}/"), "home": format!("http://localhost:{port}")}))
        }
    };
    let router = Router::new().route("/api/projects", get(note.clone())).route("/api/launch", post(note.clone())).route("/mcp", any(note.clone())).route("/hello", any(note));
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    port
}

#[tokio::test]
async fn another_accounts_datadeck_never_gets_the_users_token() {
    let theirs_seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let mine_seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let theirs = datadeck_noting_tokens(theirs_seen.clone()).await;
    let mine = datadeck_noting_tokens(mine_seen.clone()).await;
    let account = tempfile::tempdir().unwrap();
    put(&account.path().join(".local/share/datadeck/session.json"), &json!({"token": "OWNERSECRET", "port": mine, "pid": 1}).to_string());
    let home = account.path().to_path_buf();
    let app = common::spawn_app_with(|config| {
        config.account = home;
        config.shared_pages = true;
    }).await;
    let signed = app.login().await;
    // Another account runs a program named datadeck on loopback; the user runs the real one.
    let (me, other) = (unsafe { libc::getuid() }, unsafe { libc::getuid() } + 1);
    let proc_dir = app.proc_dir.path();
    put(&proc_dir.join("100/stat"), "100 (datadeck) S 1 100 100 0 -1 0 0 0 0 0 0 0 0 0 20 0 1 0 100 1000000 10 0 0\n");
    put(&proc_dir.join("100/status"), &format!("Name:\tdatadeck\nUid:\t{other}\t{other}\t{other}\t{other}\n"));
    put(&proc_dir.join("200/stat"), "200 (datadeck) S 1 200 200 0 -1 0 0 0 0 0 0 0 0 0 20 0 1 0 100 1000000 10 0 0\n");
    put(&proc_dir.join("200/status"), &format!("Name:\tdatadeck\nUid:\t{me}\t{me}\t{me}\t{me}\n"));
    std::fs::create_dir_all(proc_dir.join("200/fd")).unwrap();
    std::os::unix::fs::symlink("socket:[12]", proc_dir.join("200/fd/3")).unwrap();
    let line = |port: u16, uid: u32, inode: u32| format!("   0: 0100007F:{port:04X} 00000000:0000 0A 00000000:00000000 00:00000000 00000000  {uid}        0 {inode} 1 0000000000000000 100 0 0 10 0\n");
    put(&proc_dir.join("net/tcp"), &format!("head\n{}{}", line(theirs, other, 11), line(mine, me, 12)));

    // The Reviews screen lists the other account's as a shared page, as it does before one is opened.
    let listed: Value = signed.get(app.url("/api/reviews")).send().await.unwrap().json().await.unwrap();
    assert!(listed.as_array().unwrap().iter().any(|review| review["port"] == theirs && !review["owner"].is_null()), "{listed}");
    let host = open(&app, &signed, theirs).await;
    let got = bare().get(app.url("/hello")).header("host", &host).send().await.unwrap();
    assert_eq!(got.status(), 200);
    assert_eq!(*theirs_seen.lock().unwrap(), Vec::<String>::new(), "another account's program is sent no token of the user's");

    // The user's own datadeck still gets it, on its launch and on what is relayed.
    let host = open(&app, &signed, mine).await;
    assert_eq!(bare().get(app.url("/hello")).header("host", &host).send().await.unwrap().status(), 200);
    let mine_seen = mine_seen.lock().unwrap().clone();
    assert!(mine_seen.contains(&"/api/launch:OWNERSECRET".to_string()) && mine_seen.contains(&"/hello:OWNERSECRET".to_string()), "{mine_seen:?}");
}

#[tokio::test]
async fn a_tools_launch_address_is_refused_through_the_relay() {
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let port = datadeck_noting_tokens(seen.clone()).await;
    let account = tempfile::tempdir().unwrap();
    put(&account.path().join(".local/share/datadeck/session.json"), &json!({"token": "secret", "port": port, "pid": 1}).to_string());
    let home = account.path().to_path_buf();
    let app = common::spawn_app_with(|config| config.account = home).await;
    let signed = app.login().await;
    running(&app, "datadeck", port);
    let host = open(&app, &signed, port).await;
    // A client holding only the relay name cannot have the launch address, which holds the token.
    for path in ["/api/launch", "/api/launch?next=/", "/api/launch/", "/API/Launch"] {
        let refused = bare().post(app.url(path)).header("host", &host).send().await.unwrap();
        assert_eq!(refused.status(), 403, "{path}");
        assert!(!refused.text().await.unwrap().contains("secret"));
        let refused = bare().get(app.url(path)).header("host", &host).send().await.unwrap();
        assert_eq!(refused.status(), 403, "{path}");
    }
    // labdeck's own launch goes straight to the tool, so the rest of it still gets the token.
    assert_eq!(bare().get(app.url("/hello")).header("host", &host).send().await.unwrap().status(), 200);
    assert_eq!(*seen.lock().unwrap(), ["/api/launch:secret", "/hello:secret"]);
}

#[tokio::test]
async fn a_port_another_account_took_gets_no_token_even_while_the_list_says_it_is_mine() {
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let port = datadeck_noting_tokens(seen.clone()).await;
    let account = tempfile::tempdir().unwrap();
    put(&account.path().join(".local/share/datadeck/session.json"), &json!({"token": "secret", "port": port, "pid": 1}).to_string());
    let home = account.path().to_path_buf();
    let app = common::spawn_app_with(|config| config.account = home).await;
    let signed = app.login().await;
    running(&app, "datadeck", port);
    let host = open(&app, &signed, port).await;
    assert_eq!(bare().get(app.url("/hello")).header("host", &host).send().await.unwrap().status(), 200);
    assert_eq!(*seen.lock().unwrap(), ["/api/launch:secret", "/hello:secret"]);

    // datadeck ends and another account listens on its port. The clock stands still, so the list of
    // running tools labdeck keeps for a few seconds still names the port as the user's.
    let other = unsafe { libc::getuid() } + 1;
    let line = format!("   0: 0100007F:{port:04X} 00000000:0000 0A 00000000:00000000 00:00000000 00000000  {other}        0 11 1 0000000000000000 100 0 0 10 0\n");
    put(&app.proc_dir.path().join("net/tcp"), &format!("head\n{line}"));
    let refused = bare().get(app.url("/hello")).header("host", &host).send().await.unwrap();
    assert_eq!(refused.status(), 403);
    assert_eq!(*seen.lock().unwrap(), ["/api/launch:secret", "/hello:secret"], "nothing more reached the port");
}

#[tokio::test]
async fn a_port_nobody_listens_on_any_more_says_the_tool_is_not_running() {
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let port = datadeck_noting_tokens(seen.clone()).await;
    let account = tempfile::tempdir().unwrap();
    put(&account.path().join(".local/share/datadeck/session.json"), &json!({"token": "secret", "port": port, "pid": 1}).to_string());
    let home = account.path().to_path_buf();
    let app = common::spawn_app_with(|config| config.account = home).await;
    let signed = app.login().await;
    running(&app, "datadeck", port);
    let host = open(&app, &signed, port).await;
    assert_eq!(bare().get(app.url("/hello")).header("host", &host).send().await.unwrap().status(), 200);

    // datadeck restarts: for a moment nothing listens on its port, while the kept list still names it.
    put(&app.proc_dir.path().join("net/tcp"), "head\n");
    let gap = bare().get(app.url("/hello")).header("host", &host).send().await.unwrap();
    assert_eq!(gap.status(), 404);
    assert_eq!(gap.text().await.unwrap(), "이 포트에는 돌고 있는 도구가 없습니다.");
    assert_eq!(*seen.lock().unwrap(), ["/api/launch:secret", "/hello:secret"], "nothing more reached the port");
    // It listens again and the same name works.
    running(&app, "datadeck", port);
    assert_eq!(bare().get(app.url("/hello")).header("host", &host).send().await.unwrap().status(), 200);
}

#[tokio::test]
async fn the_users_own_relay_name_is_made_as_it_always_was() {
    use labdeck::auth::Clock;
    let tool = tool().await;
    let app = spawn_app().await;
    let signed = app.login().await;
    running(&app, "sunlight", tool);
    let host = open(&app, &signed, tool).await;
    // The names already kept in frames and windows go on working: the pass of a port of the
    // user's own is still made of the device's sign-in and the port alone.
    let devices = app.state.store.devices(app.clock.now()).unwrap();
    assert_eq!(devices.len(), 1);
    let secret = app.state.store.device_secret(devices[0].id).unwrap().unwrap();
    let pass = &labdeck::auth::sha256_hex(&format!("labdeck relay {secret} {tool}"))[..32];
    assert_eq!(host, format!("p{tool}-{pass}.labdeck.localhost:{}", app.port));
}

#[tokio::test]
async fn a_name_made_for_another_accounts_port_does_not_reach_the_users_datadeck_that_took_the_port() {
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let port = datadeck_noting_tokens(seen.clone()).await;
    let account = tempfile::tempdir().unwrap();
    put(&account.path().join(".local/share/datadeck/session.json"), &json!({"token": "OWNERSECRET", "port": port, "pid": 1}).to_string());
    let home = account.path().to_path_buf();
    let app = common::spawn_app_with(|config| {
        config.account = home;
        config.shared_pages = true;
    }).await;
    let signed = app.login().await;
    let (me, other) = (unsafe { libc::getuid() }, unsafe { libc::getuid() } + 1);
    let proc_dir = app.proc_dir.path();
    let line = |uid: u32| format!("head\n   0: 0100007F:{port:04X} 00000000:0000 0A 00000000:00000000 00:00000000 00000000  {uid}        0 12 1 0000000000000000 100 0 0 10 0\n");

    // Another account's program named datadeck answers its list on the port, so the Reviews
    // screen lists it as shared, and a name is handed out for it.
    put(&proc_dir.join("901/stat"), "901 (datadeck) S 1 901 901 0 -1 0 0 0 0 0 0 0 0 0 20 0 1 0 100 1000000 10 0 0\n");
    put(&proc_dir.join("901/status"), &format!("Name:\tdatadeck\nUid:\t{other}\t{other}\t{other}\t{other}\n"));
    put(&proc_dir.join("net/tcp"), &line(other));
    let listed: Value = signed.get(app.url("/api/reviews")).send().await.unwrap().json().await.unwrap();
    assert!(listed.as_array().unwrap().iter().any(|review| review["port"] == port && !review["owner"].is_null()), "{listed}");
    let shared = open(&app, &signed, port).await;
    assert_eq!(bare().get(app.url("/hello")).header("host", &shared).send().await.unwrap().status(), 200);

    // They let the port go and the user's own datadeck takes it, past the time the list of
    // running tools is kept.
    std::fs::remove_dir_all(proc_dir.join("901")).unwrap();
    put(&proc_dir.join("900/stat"), "900 (datadeck) S 1 900 900 0 -1 0 0 0 0 0 0 0 0 0 20 0 1 0 100 1000000 10 0 0\n");
    put(&proc_dir.join("900/status"), &format!("Name:\tdatadeck\nUid:\t{me}\t{me}\t{me}\t{me}\n"));
    std::fs::create_dir_all(proc_dir.join("900/fd")).unwrap();
    std::os::unix::fs::symlink("socket:[12]", proc_dir.join("900/fd/3")).unwrap();
    put(&proc_dir.join("net/tcp"), &line(me));
    app.clock.advance(6);

    // A client holding the old name, with no cookie and no Origin, gets nowhere.
    let refused = bare().post(app.url("/mcp")).header("host", &shared).header("content-type", "application/json").body("{}").send().await.unwrap();
    assert_eq!(refused.status(), 401);
    assert_eq!(refused.text().await.unwrap(), "labdeck에서 다시 열어 주세요.");
    assert_eq!(bare().get(app.url("/hello")).header("host", &shared).send().await.unwrap().status(), 401);
    assert_eq!(*seen.lock().unwrap(), Vec::<String>::new(), "the user's datadeck was sent no token for the old name");

    // The user's own name for the port, asked now, reaches it with the token.
    let own = open(&app, &signed, port).await;
    assert_ne!(own, shared);
    assert_eq!(bare().get(app.url("/hello")).header("host", &own).send().await.unwrap().status(), 200);
    assert_eq!(*seen.lock().unwrap(), ["/api/launch:OWNERSECRET", "/hello:OWNERSECRET"]);
}

/// A made-up tool with a sign-in (as datadeck's) that answers each of its pages with the policy
/// the request asks for, and with `X-Frame-Options`.
async fn signing_tool() -> (u16, tempfile::TempDir) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let launch = move || async move { Json(json!({"url": format!("http://localhost:{port}/?token=secret"), "home": format!("http://localhost:{port}")})) };
    let page = |axum::extract::Query(asked): axum::extract::Query<std::collections::HashMap<String, String>>| async move {
        ([("content-security-policy", asked["csp"].clone()), ("x-frame-options", "DENY".to_string())], "page")
    };
    let router = Router::new().route("/api/launch", post(launch)).route("/page", get(page));
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let account = tempfile::tempdir().unwrap();
    put(&account.path().join(".local/share/datadeck/session.json"), &json!({"token": "secret", "port": port, "pid": 1}).to_string());
    (port, account)
}

/// The policy and `X-Frame-Options` of the tool's page as they come through the relay.
async fn framing(app: &TestApp, host: &str, csp: &str) -> (String, Option<String>) {
    let got = bare().get(app.url("/page")).query(&[("csp", csp)]).header("host", host).send().await.unwrap();
    assert_eq!(got.status(), 200);
    let text = |name: &str| got.headers().get(name).map(|value| value.to_str().unwrap().to_string());
    (text("content-security-policy").unwrap(), text("x-frame-options"))
}

#[tokio::test]
async fn a_tool_that_lets_labdeck_frame_it_lets_labdeck_at_any_port_of_the_device() {
    let (tool, account) = signing_tool().await;
    let home = account.path().to_path_buf();
    let app = common::spawn_app_with(|config| config.account = home).await;
    let signed = app.login().await;
    running(&app, "datadeck", tool);
    let host = open(&app, &signed, tool).await;
    let any = "http://localhost:* http://127.0.0.1:* http://labdeck.localhost:*";

    for name in ["localhost", "127.0.0.1", "labdeck.localhost"] {
        let csp = format!("default-src 'self'; frame-ancestors https://a.example http://{name}:{}; img-src data:", app.port);
        let wider = format!("default-src 'self'; frame-ancestors https://a.example http://{name}:{} {any}; img-src data:", app.port);
        assert_eq!(framing(&app, &host, &csp).await, (wider, None), "{name}");
    }
    // A tool that does not let labdeck's own origin frame it keeps what it says.
    for csp in ["frame-ancestors 'none'".to_string(), "frame-ancestors 'self' http://localhost:1".to_string(), format!("default-src http://localhost:{}", app.port), format!("frame-ancestors http://elsewhere.example:{}", app.port)] {
        assert_eq!(framing(&app, &host, &csp).await, (csp.clone(), Some("DENY".to_string())));
    }
}

#[tokio::test]
async fn a_tool_without_a_sign_in_keeps_its_policy() {
    let (tool, _account) = signing_tool().await;
    let app = spawn_app().await;
    let signed = app.login().await;
    running(&app, "sunlight", tool);
    let host = open(&app, &signed, tool).await;
    let csp = format!("frame-ancestors http://localhost:{}", app.port);
    assert_eq!(framing(&app, &host, &csp).await, (csp.clone(), Some("DENY".to_string())));
}

#[tokio::test]
async fn a_tool_that_just_started_opens_while_another_is_in_use() {
    let (first, second) = (tool().await, tool().await);
    let app = spawn_app().await;
    let signed = app.login().await;
    running(&app, "sunlight", first);
    let host = open(&app, &signed, first).await;
    assert_eq!(bare().get(app.url("/seen")).header("host", &host).send().await.unwrap().status(), 200);

    // The list of running tools was made for that request, before this one ran.
    running(&app, "sunlight", second);
    let host = open(&app, &signed, second).await;
    assert_eq!(bare().get(app.url("/seen")).header("host", &host).send().await.unwrap().status(), 200);
}

#[tokio::test]
async fn a_page_too_large_for_the_script_passes_as_it_is_even_when_sent_in_pieces() {
    const PIECE: usize = 1024 * 1024;
    let page = || async {
        let parts = std::iter::once("<html><head></head>".to_string()).chain((0..5).map(|_| "x".repeat(PIECE)));
        ([("content-type", "text/html")], axum::body::Body::from_stream(futures_util::stream::iter(parts.map(Ok::<_, std::io::Error>))))
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let tool = listener.local_addr().unwrap().port();
    tokio::spawn(async move { axum::serve(listener, Router::new().route("/", get(page))).await.unwrap() });
    let app = spawn_app().await;
    let signed = app.login().await;
    running(&app, "sunlight", tool);
    let host = open(&app, &signed, tool).await;
    let got = bare().get(app.url("/")).header("host", &host).header("accept", "text/html,*/*").send().await.unwrap();
    assert_eq!(got.status(), 200);
    let text = got.text().await.unwrap();
    assert_eq!(text.len(), "<html><head></head>".len() + 5 * PIECE);
    assert!(text.starts_with("<html><head></head>x"));
}

#[tokio::test]
async fn a_stream_of_a_tool_ends_when_the_device_is_signed_out() {
    let events = || async {
        let parts = futures_util::stream::unfold((), |()| async {
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            Some((Ok::<_, std::io::Error>("data: news\n\n"), ()))
        });
        ([("content-type", "text/event-stream")], axum::body::Body::from_stream(parts))
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let tool = listener.local_addr().unwrap().port();
    tokio::spawn(async move { axum::serve(listener, Router::new().route("/events", get(events))).await.unwrap() });
    let app = spawn_app().await;
    let (signed, other) = (app.login().await, app.login_again().await);
    running(&app, "sunlight", tool);
    let host = open(&app, &signed, tool).await;
    let mut stream = bare().get(app.url("/events")).header("host", &host).send().await.unwrap();
    assert_eq!(stream.chunk().await.unwrap().unwrap().as_ref(), b"data: news\n\n");

    // Another device's sign-out leaves it alone.
    assert_eq!(other.post(app.url("/api/auth/logout")).send().await.unwrap().status(), 204);
    for _ in 0..3 {
        assert!(stream.chunk().await.unwrap().is_some());
    }
    assert_eq!(signed.post(app.url("/api/auth/logout")).send().await.unwrap().status(), 204);
    let rest = async { while let Ok(Some(_)) = stream.chunk().await {} };
    tokio::time::timeout(std::time::Duration::from_secs(3), rest).await.expect("the stream ends");
}
