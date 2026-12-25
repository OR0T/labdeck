//! Under a name of the owner's own (`public_host`) with ports set aside for tools (`tool_ports`),
//! a tool is opened at one of those ports of the same name, and no tunnel is started for it.

mod common;

use std::path::Path;

use axum::http::HeaderMap;
use axum::routing::any;
use axum::Router;
use common::{spawn_app_with, TestApp};
use reqwest::header::{COOKIE, HOST, ORIGIN, SET_COOKIE};
use serde_json::{json, Value};

const NAME: &str = "deck.example.com";

fn put(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// A tool of the user's that answers with the cookies it was sent, listed in the made-up /proc.
async fn tool(app: &TestApp) -> u16 {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen = |headers: HeaderMap| async move { format!("cookies: {}", headers.get(COOKIE).and_then(|v| v.to_str().ok()).unwrap_or("none")) };
    tokio::spawn(async move { axum::serve(listener, Router::new().route("/seen", any(seen))).await.unwrap() });
    let me = unsafe { libc::getuid() };
    let proc_dir = app.proc_dir.path();
    put(&proc_dir.join("100/stat"), "100 (sunlight) S 1 100 100 0 -1 0 0 0 0 0 0 0 0 0 20 0 1 0 100 1000000 10 0 0\n");
    put(&proc_dir.join("100/status"), &format!("Name:\tsunlight\nUid:\t{me}\t{me}\t{me}\t{me}\n"));
    std::fs::create_dir_all(proc_dir.join("100/fd")).unwrap();
    let _ = std::os::unix::fs::symlink("socket:[11]", proc_dir.join("100/fd/3"));
    let line = format!("   0: 0100007F:{port:04X} 00000000:0000 0A 00000000:00000000 00:00000000 00000000  {me}        0 11 1 0000000000000000 100 0 0 10 0\n");
    put(&proc_dir.join("net/tcp"), &format!("head\n{line}"));
    port
}

async fn app() -> TestApp {
    spawn_app_with(|config| {
        config.public_host = Some(NAME.into());
        config.tool_ports = vec![8443, 8444];
    })
    .await
}

/// Asks for the tool as labdeck's page under the public name does.
async fn ask(app: &TestApp, me: &reqwest::Client, body: Value) -> reqwest::Response {
    me.post(app.url("/api/relay/open")).header(HOST, NAME).header(ORIGIN, format!("https://{NAME}")).json(&body).send().await.unwrap()
}

/// The cookie of an answer, as the browser sends it back, and its attributes.
fn cookie(answer: &reqwest::Response) -> (String, String) {
    let (pair, rest) = answer.headers()[SET_COOKIE].to_str().unwrap().split_once("; ").unwrap();
    (pair.to_string(), rest.to_string())
}

fn at(app: &TestApp, method: reqwest::Method, port: u16, cookie: &str) -> reqwest::RequestBuilder {
    reqwest::Client::new().request(method, app.url("/seen")).header(HOST, format!("{NAME}:{port}")).header(COOKIE, cookie)
}

#[tokio::test]
async fn a_tool_is_opened_at_a_port_of_the_same_name() {
    let app = app().await;
    let me = app.login().await;
    let port = tool(&app).await;
    let answer = ask(&app, &me, json!({"port": port})).await;
    assert_eq!(answer.status(), 200);
    let (pass, rest) = cookie(&answer);
    assert!(pass.starts_with("labdeck_tool_8443=p"), "{pass}");
    assert_eq!(rest, "HttpOnly; Secure; SameSite=Strict; Path=/");
    assert_eq!(answer.json::<Value>().await.unwrap(), json!({"state": "on", "url": format!("https://{NAME}:8443")}));
    // Asked again, it stays where it is.
    assert_eq!(ask(&app, &me, json!({"port": port})).await.json::<Value>().await.unwrap()["url"], format!("https://{NAME}:8443"));

    // The tool answers there, and is sent none of labdeck's cookies.
    use reqwest::Method;
    let seen = at(&app, Method::GET, 8443, &format!("labdeck_session=x; {pass}; its_own=1")).send().await.unwrap();
    assert_eq!((seen.status().as_u16(), seen.text().await.unwrap()), (200, "cookies: its_own=1".to_string()));
    let status = |request: reqwest::RequestBuilder| async move { request.send().await.unwrap().status().as_u16() };
    // The address alone opens nothing, and a pass is good for its own port only.
    assert_eq!(status(at(&app, Method::GET, 8443, "other=1")).await, 401);
    assert_eq!(status(at(&app, Method::GET, 8443, &format!("labdeck_tool_8443=p{port}-{}", "0".repeat(32)))).await, 401);
    assert_eq!(status(at(&app, Method::GET, 8444, &pass)).await, 401);
    // A port that was not set aside is not answered at all.
    assert_eq!(status(at(&app, Method::GET, 8445, &pass)).await, 403);

    // Only the tool's own pages act there: not the app's, another tool's or another site's.
    let from = |origin: String| at(&app, Method::POST, 8443, &pass).header(ORIGIN, origin);
    assert_eq!(status(from(format!("https://{NAME}:8443"))).await, 200);
    for origin in [format!("https://{NAME}"), format!("https://{NAME}:8444"), format!("http://{NAME}:8443"), "https://evil.example".into()] {
        assert_eq!(status(from(origin)).await, 403);
    }
    let fetched = |mode: &'static str| at(&app, Method::GET, 8443, &pass).header("sec-fetch-site", "same-site").header("sec-fetch-mode", mode);
    assert_eq!(status(fetched("navigate")).await, 200);
    assert_eq!(status(fetched("no-cors")).await, 403);

    // Signed out, the pass is worth nothing.
    assert_eq!(me.post(app.url("/api/auth/logout")).send().await.unwrap().status(), 204);
    assert_eq!(status(at(&app, Method::GET, 8443, &pass)).await, 401);
}

#[tokio::test]
async fn a_listed_tool_takes_no_port_before_it_is_opened() {
    let app = app().await;
    let me = app.login().await;
    let port = tool(&app).await;
    let answer = ask(&app, &me, json!({"port": port, "ahead": true})).await;
    assert_eq!(answer.status(), 200);
    assert!(!answer.headers().contains_key(SET_COOKIE));
    assert_eq!(answer.json::<Value>().await.unwrap(), json!({"state": "starting"}));
}

#[tokio::test]
async fn on_the_machine_itself_the_relay_name_is_told_as_before() {
    let app = app().await;
    let me = app.login().await;
    let port = tool(&app).await;
    let answer: Value = me.post(app.url("/api/relay/open")).json(&json!({"port": port})).send().await.unwrap().json().await.unwrap();
    assert!(answer["name"].as_str().is_some_and(|name| name.starts_with(&format!("p{port}-"))), "{answer}");
}

#[tokio::test]
async fn the_app_may_hold_the_ports_in_a_frame() {
    let app = app().await;
    let answer = app.client.get(app.url("/")).header(HOST, NAME).send().await.unwrap();
    let policy = answer.headers()["content-security-policy"].to_str().unwrap().to_string();
    assert!(policy.contains(&format!("frame-src 'self' blob: https://{NAME}:8443 https://{NAME}:8444;")), "{policy}");
}

#[tokio::test]
async fn outside_a_tools_policy_is_not_widened() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let launch = move || async move { axum::Json(json!({"url": format!("http://localhost:{port}/"), "home": format!("http://localhost:{port}")})) };
    let page = |axum::extract::Query(asked): axum::extract::Query<std::collections::HashMap<String, String>>| async move { ([("content-security-policy", asked["csp"].clone())], "page") };
    let router = Router::new().route("/api/launch", axum::routing::post(launch)).route("/seen", any(page));
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let account = tempfile::tempdir().unwrap();
    put(&account.path().join(".local/share/datadeck/session.json"), &json!({"token": "secret", "port": port, "pid": 1}).to_string());
    let home = account.path().to_path_buf();
    let app = spawn_app_with(|config| {
        config.public_host = Some(NAME.into());
        config.tool_ports = vec![8443];
        config.account = home;
    })
    .await;
    let me = app.login().await;
    let unix = unsafe { libc::getuid() };
    let proc_dir = app.proc_dir.path();
    put(&proc_dir.join("100/stat"), "100 (datadeck) S 1 100 100 0 -1 0 0 0 0 0 0 0 0 0 20 0 1 0 100 1000000 10 0 0\n");
    put(&proc_dir.join("100/status"), &format!("Name:\tdatadeck\nUid:\t{unix}\t{unix}\t{unix}\t{unix}\n"));
    std::fs::create_dir_all(proc_dir.join("100/fd")).unwrap();
    std::os::unix::fs::symlink("socket:[11]", proc_dir.join("100/fd/3")).unwrap();
    put(&proc_dir.join("net/tcp"), &format!("head\n   0: 0100007F:{port:04X} 00000000:0000 0A 00000000:00000000 00:00000000 00000000  {unix}        0 11 1 0000000000000000 100 0 0 10 0\n"));
    let (pass, _) = cookie(&ask(&app, &me, json!({"port": port})).await);

    let csp = format!("frame-ancestors http://localhost:{}", app.port);
    let got = at(&app, reqwest::Method::GET, 8443, &pass).query(&[("csp", &csp)]).send().await.unwrap();
    assert_eq!(got.status(), 200);
    assert_eq!(got.headers()["content-security-policy"], csp.as_str());
}
