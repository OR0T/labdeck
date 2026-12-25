mod common;
use std::io::Write;
use std::path::Path;

use common::{spawn_app, TestApp};
use serde_json::Value;

fn encode(text: &str) -> String {
    text.bytes().map(|b| format!("%{b:02X}")).collect()
}

fn url(app: &TestApp, what: &str, path: &Path, more: &str) -> String {
    app.url(&format!("/api/files/text/{what}?path={}{more}", encode(path.to_str().unwrap())))
}

async fn get(app: &TestApp, client: &reqwest::Client, what: &str, path: &Path, more: &str) -> Value {
    let response = client.get(url(app, what, path, more)).send().await.unwrap();
    assert_eq!(response.status(), 200, "{what} {more}");
    response.json().await.unwrap()
}

#[tokio::test]
async fn every_route_needs_a_sign_in() {
    let app = spawn_app().await;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.log");
    std::fs::write(&path, "x\n").unwrap();
    for (what, more) in [
        ("open", ""),
        ("lines", ""),
        ("index", ""),
        ("count", "&match=issue"),
        ("outline", "&dialect=spice"),
        ("series", "&delim=%20&y=0"),
        ("raw", ""),
    ] {
        let status = reqwest::Client::new().get(url(&app, what, &path, more)).send().await.unwrap().status();
        assert_eq!(status, 401, "{what}");
    }
}

#[tokio::test]
async fn a_log_is_opened_at_its_end_followed_and_searched() {
    let app = spawn_app().await;
    let client = app.login().await;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("run.out");
    let mut text = String::new();
    for n in 0..5000 {
        text.push_str(&format!("**WARN: (X-{n}): something\n"));
    }
    text.push_str("Error: 0\nlast line\n");
    std::fs::write(&path, &text).unwrap();

    let opened = get(&app, &client, "open", &path, "").await;
    assert_eq!((&opened["kind"], &opened["size"]), (&Value::from("log"), &Value::from(text.len())));
    let tail = get(&app, &client, "lines", &path, "&at=end&back=1&max=2").await;
    assert_eq!(tail["lines"][1]["t"], "last line");
    assert_eq!(tail["lines"][0]["n"], 5001);
    let snapped = get(&app, &client, "lines", &path, "&at=3&snap=1&max=1").await;
    assert_eq!(snapped["lines"][0]["o"], 0);

    let counts = get(&app, &client, "count", &path, "&match=issue").await;
    assert_eq!((&counts["errors"], &counts["warnings"]), (&Value::from(0), &Value::from(5000)));

    let found = get(&app, &client, "lines", &path, "&match=text&q=(x-42)&max=1").await;
    assert_eq!(found["lines"][0]["t"], "**WARN: (X-42): something");

    let line = get(&app, &client, "index", &path, "&line=43").await;
    assert_eq!(line["total"], 5002);
    assert_eq!(line["offset"], found["lines"][0]["o"]);

    // The file grows: the next step starts where the last line did.
    let last = tail["lines"][1]["o"].as_u64().unwrap();
    std::fs::OpenOptions::new().append(true).open(&path).unwrap().write_all(b"appended\n").unwrap();
    let more = get(&app, &client, "lines", &path, &format!("&at={last}")).await;
    assert_eq!(more["lines"].as_array().unwrap().len(), 2);
    assert_eq!(more["id"], opened["id"]);

    // It is written anew: the index starts over.
    std::fs::write(&path, "new\n").unwrap();
    let anew = get(&app, &client, "index", &path, "&line=1").await;
    assert_eq!((&anew["total"], &anew["offset"]), (&Value::from(1), &Value::from(0)));

    // Another file takes its name.
    std::fs::rename(&path, dir.path().join("run.out.1")).unwrap();
    std::fs::write(&path, "rotated\n").unwrap();
    assert_ne!(get(&app, &client, "open", &path, "").await["id"], opened["id"]);
}

#[tokio::test]
async fn gzip_binary_and_hostile_requests() {
    let app = spawn_app().await;
    let client = app.login().await;
    let dir = tempfile::tempdir().unwrap();

    let packed = dir.path().join("net.sp.gz");
    let mut enc = flate2::write::GzEncoder::new(std::fs::File::create(&packed).unwrap(), flate2::Compression::fast());
    enc.write_all(b".subckt inv a y\n+ w=1\n.ends\n").unwrap();
    enc.finish().unwrap();
    let opened = get(&app, &client, "open", &packed, "").await;
    assert_eq!((&opened["kind"], &opened["gz"], &opened["size"]), (&Value::from("netlist"), &Value::from(true), &Value::from(28)));
    let outline = get(&app, &client, "outline", &packed, "&dialect=spice").await;
    assert_eq!(outline["items"][0]["name"], "inv");
    let raw = client.get(url(&app, "raw", &packed, "")).send().await.unwrap();
    assert!(raw.headers()["content-type"].to_str().unwrap().starts_with("text/plain"));
    assert!(raw.text().await.unwrap().starts_with(".subckt"));

    let binary = dir.path().join("a.log");
    std::fs::write(&binary, [0u8; 64]).unwrap();
    assert_eq!(get(&app, &client, "open", &binary, "").await["kind"], "binary");

    let bad = |more: &'static str| client.get(url(&app, "lines", &binary, more)).send();
    assert_eq!(bad("&at=x").await.unwrap().status(), 400);
    assert_eq!(bad("&match=text&q=").await.unwrap().status(), 400);
    assert_eq!(bad("&match=regex&q=a").await.unwrap().status(), 400);
    assert_eq!(client.get(url(&app, "open", dir.path(), "")).send().await.unwrap().status(), 400);
    assert_eq!(client.get(url(&app, "open", Path::new("/dev/zero"), "")).send().await.unwrap().status(), 400);
    // Past the end is the end.
    assert_eq!(get(&app, &client, "lines", &binary, "&at=999999999999&back=1&max=1").await["lines"][0]["o"], 0);
}
