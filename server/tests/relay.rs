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
        let refused = bare().get(app.url("/seen")).header("host", format!("{name}.labdeck.localhost:{}", app.port)).header("cookie", app.cookie().await).send().await.unwrap();
        assert_eq!(refused.status(), 401, "{name}");
        assert!(refused.headers().get("x-tool").is_none());
    }
    // The name is no pass for the app itself.
    assert_eq!(bare().get(app.url("/api/reviews")).header("host", &host).send().await.unwrap().status(), 404);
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
    let session = app.cookie().await;
    let shadowed = bare().get(app.url("/api/reviews")).header("cookie", format!("labdeck_session=planted; {session}")).send().await.unwrap();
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

const INK: &str = r#"<script type="module" src="/__labdeck/ink.js"></script>"#;
const SCHEME: &str = r#"<script src="/__labdeck/scheme.js"></script>"#;

#[tokio::test]
async fn a_page_of_a_tool_that_takes_handwriting_gets_the_ink_script() {
    let tool = reader().await;
    let app = spawn_app().await;
    let signed = app.login().await;
    running(&app, "sunlight", tool);
    let host = open(&app, &signed, tool).await;
    let get = |path: &'static str| bare().get(app.url(path)).header("host", &host).header("accept", "text/html,*/*").send();

    let page = get("/").await.unwrap().text().await.unwrap();
    assert_eq!(page, format!("<!doctype html><html><head>{SCHEME}<title>reader</title>{INK}</head><body><div id=pages></div></body></html>"));
    assert_eq!(get("/bare").await.unwrap().text().await.unwrap(), format!("<p>no head here</p>{INK}"));
    // A page sent in pieces is put together first.
    assert_eq!(get("/streamed").await.unwrap().text().await.unwrap(), format!("<html><head>{SCHEME}{INK}</head><body>streamed</body></html>"));
    // What is not a page, or cannot be read, passes as it is.
    assert_eq!(get("/data").await.unwrap().json::<Value>().await.unwrap(), json!({"html": "</head>"}));
    assert_eq!(get("/packed").await.unwrap().bytes().await.unwrap().as_ref(), [0x1f, 0x8b, 0x08]);

    let settings: Value = get("/__labdeck/ink.json").await.unwrap().json().await.unwrap();
    assert_eq!(settings["pages"], "#pages .page");
    assert_eq!(settings["first"], 0);
}

#[tokio::test]
async fn a_tool_without_handwriting_gets_the_scheme_script_alone() {
    let tool = reader().await;
    let app = spawn_app().await;
    let signed = app.login().await;
    running(&app, "html-mcp", tool);
    let host = open(&app, &signed, tool).await;
    let page = bare().get(app.url("/")).header("host", &host).header("accept", "text/html,*/*").send().await.unwrap().text().await.unwrap();
    assert_eq!(page, format!("<!doctype html><html><head>{SCHEME}<title>reader</title></head><body><div id=pages></div></body></html>"));
    let script = bare().get(app.url("/__labdeck/scheme.js")).header("host", &host).send().await.unwrap();
    assert_eq!(script.status(), 200);
    assert!(script.headers()["content-type"].to_str().unwrap().contains("javascript"));
    assert!(script.text().await.unwrap().contains("prefers-color-scheme"));
    // Asked for as something other than a page, it passes as it is.
    let untouched = bare().get(app.url("/")).header("host", &host).send().await.unwrap().text().await.unwrap();
    assert!(!untouched.contains("__labdeck"), "{untouched}");
    assert_eq!(bare().get(app.url("/__labdeck/ink.json")).header("host", &host).send().await.unwrap().status(), 404);
    assert_eq!(bare().get(app.url("/__labdeck/notes?paper=abc")).header("host", &host).send().await.unwrap().status(), 404);
}

#[tokio::test]
async fn notes_written_in_the_tool_are_kept_beside_the_pdf_it_was_sent_from() {
    let tool = reader().await;
    let app = spawn_app().await;
    let signed = app.login().await;
    running(&app, "sunlight", tool);
    let host = open(&app, &signed, tool).await;
    let origin = format!("http://{host}");
    let shelf = app.state.config.papers_dir.clone();
    std::fs::create_dir_all(&shelf).unwrap();
    let pdf = shelf.canonicalize().unwrap().join("a.pdf");
    std::fs::write(&pdf, b"%PDF-1.4\n%%EOF\n").unwrap();
    app.state.store.link("sunlight", "abc123", pdf.to_str().unwrap()).unwrap();

    let notes = |paper: &str| app.url(&format!("/__labdeck/notes?paper={paper}"));
    let stroke = json!({"tool": "pen", "colour": "#111", "width": 0.002, "points": [0.1, 0.1, 0.2, 0.2]});
    let empty: Value = bare().get(notes("abc123")).header("host", &host).send().await.unwrap().json().await.unwrap();
    assert_eq!(empty, json!({"version": 1, "rev": 0, "pages": {}}));
    let saved = bare().put(notes("abc123")).header("host", &host).header("origin", &origin).json(&json!({"version": 1, "rev": 0, "pages": {"1": [stroke]}})).send().await.unwrap();
    assert_eq!(saved.json::<Value>().await.unwrap(), json!({"rev": 1}));
    let beside: Value = serde_json::from_slice(&std::fs::read(pdf.with_extension("notes.json")).unwrap()).unwrap();
    assert_eq!(beside["pages"]["1"][0]["tool"], "pen");
    // The same notes as the reader's: its address tells them too.
    let path: String = pdf.to_str().unwrap().bytes().map(|b| format!("%{b:02X}")).collect();
    let read: Value = signed.get(app.url(&format!("/api/papers/notes?path={path}"))).send().await.unwrap().json().await.unwrap();
    assert_eq!(read["rev"], 1);
    // An older revision does not write over a newer one.
    let stale = bare().put(notes("abc123")).header("host", &host).header("origin", &origin).json(&json!({"version": 1, "rev": 0, "pages": {}})).send().await.unwrap();
    assert_eq!(stale.status(), 409);
    assert_eq!(stale.json::<Value>().await.unwrap()["error"], "stale");

    // A paper put into the tool directly has its notes in labdeck's own folder.
    let own = bare().put(notes("xyz_9")).header("host", &host).header("origin", &origin).json(&json!({"version": 1, "rev": 0, "pages": {"t2": [stroke]}})).send().await.unwrap();
    assert_eq!(own.status(), 200);
    assert!(app.state_dir.path().join("notes/sunlight-xyz_9.notes.json").is_file());
    let read: Value = bare().get(notes("xyz_9")).header("host", &host).send().await.unwrap().json().await.unwrap();
    assert_eq!(read["pages"]["t2"][0]["points"][3], 0.2);

    // The PDF is moved away: its notes are not looked for somewhere else, where the ink
    // written so far would seem gone and new ink would be parted from it.
    let moved = pdf.with_file_name("b.pdf");
    std::fs::rename(&pdf, &moved).unwrap();
    assert_eq!(bare().get(notes("abc123")).header("host", &host).send().await.unwrap().status(), 410);
    assert_eq!(bare().put(notes("abc123")).header("host", &host).header("origin", &origin).json(&json!({"version": 1, "rev": 1, "pages": {}})).send().await.unwrap().status(), 410);
    assert!(!app.state_dir.path().join("notes/sunlight-abc123.notes.json").exists());
    // Sent again from where it is now, the item belongs to that file alone.
    app.state.store.link("sunlight", "abc123", moved.to_str().unwrap()).unwrap();
    assert_eq!(app.state.store.linked_path("sunlight", "abc123").unwrap().as_deref(), moved.to_str());
    assert_eq!(app.state.store.linked("sunlight", pdf.to_str().unwrap()).unwrap(), None);

    // An id is a plain word, and the pass is needed as for everything under the name.
    assert_eq!(bare().get(notes("..%2Fx")).header("host", &host).send().await.unwrap().status(), 400);
    assert_eq!(bare().get(app.url("/__labdeck/notes")).header("host", &host).send().await.unwrap().status(), 400);
    let other = host.replacen(&host[host.find('-').unwrap() + 1..host.find('.').unwrap()], &"0".repeat(32), 1);
    assert_eq!(bare().get(notes("abc123")).header("host", &other).send().await.unwrap().status(), 401);
}
