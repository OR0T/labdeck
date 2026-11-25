mod common;
use std::path::Path;

use common::{spawn_app, spawn_app_with, TestApp};
use serde_json::{json, Value};

fn encode(path: &Path) -> String {
    path.to_str().unwrap().bytes().map(|b| format!("%{b:02X}")).collect()
}

fn list_url(app: &TestApp, path: &Path) -> String {
    app.url(&format!("/api/files/list?path={}", encode(path)))
}

fn content_url(app: &TestApp, path: &Path) -> String {
    app.url(&format!("/api/files/content?path={}", encode(path)))
}

async fn list(app: &TestApp, client: &reqwest::Client, path: &Path) -> Value {
    let response = client.get(list_url(app, path)).send().await.unwrap();
    assert_eq!(response.status(), 200);
    response.json().await.unwrap()
}

fn names(listing: &Value) -> Vec<String> {
    listing["entries"].as_array().unwrap().iter().map(|e| e["name"].as_str().unwrap().to_string()).collect()
}

#[tokio::test]
async fn list_sorts_dirs_first_and_marks_hidden() {
    let app = spawn_app().await;
    let client = app.login().await;
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("b.log"), "12345").unwrap();
    std::fs::write(dir.path().join("A.txt"), "").unwrap();
    std::fs::write(dir.path().join(".env"), "x").unwrap();
    std::fs::create_dir(dir.path().join("runs")).unwrap();
    std::fs::create_dir(dir.path().join("한글 폴더")).unwrap();
    std::os::unix::fs::symlink(dir.path().join("runs"), dir.path().join("latest")).unwrap();
    let listing = list(&app, &client, dir.path()).await;
    assert_eq!(names(&listing), ["latest", "runs", "한글 폴더", ".env", "A.txt", "b.log"]);
    let entries = listing["entries"].as_array().unwrap();
    assert_eq!(entries[0]["kind"], "dir", "a link counts as what it points to");
    assert_eq!(entries[3]["hidden"], true);
    assert_eq!(entries[4]["hidden"], false);
    assert_eq!(entries[5]["kind"], "file");
    assert_eq!(entries[5]["size"], 5);
    assert!(entries[5]["modified"].as_i64().unwrap() > 1_600_000_000);
    assert_eq!(listing["truncated"], false);
    assert_eq!(listing["path"], dir.path().to_str().unwrap());
    assert_eq!(listing["parent"], dir.path().parent().unwrap().to_str().unwrap());
}

#[tokio::test]
async fn list_defaults_to_home_and_the_root_has_no_parent() {
    let home = tempfile::tempdir().unwrap();
    std::fs::write(home.path().join("notes.md"), "#").unwrap();
    let path = home.path().to_path_buf();
    let app = spawn_app_with(|config| config.home = path).await;
    let client = app.login().await;
    let listing: Value = client.get(app.url("/api/files/list")).send().await.unwrap().json().await.unwrap();
    assert_eq!(listing["path"], home.path().to_str().unwrap());
    assert_eq!(names(&listing), ["notes.md"]);
    assert_eq!(list(&app, &client, Path::new("/")).await["parent"], Value::Null);
    // Dots are resolved, so the app never shows a path with ".." in it.
    let dotted = home.path().join("x/../");
    std::fs::create_dir(home.path().join("x")).unwrap();
    assert_eq!(list(&app, &client, &dotted).await["path"], home.path().to_str().unwrap());
}

#[tokio::test]
async fn list_truncates_at_5000() {
    let app = spawn_app().await;
    let client = app.login().await;
    let dir = tempfile::tempdir().unwrap();
    for n in 0..5003 {
        std::fs::write(dir.path().join(format!("f{n:05}")), "").unwrap();
    }
    let listing = list(&app, &client, dir.path()).await;
    assert_eq!(listing["entries"].as_array().unwrap().len(), 5000);
    assert_eq!(listing["truncated"], true);
}

#[tokio::test]
async fn list_of_a_missing_or_unreadable_folder_says_which() {
    use std::os::unix::fs::PermissionsExt;
    let app = spawn_app().await;
    let client = app.login().await;
    let dir = tempfile::tempdir().unwrap();
    let missing = client.get(list_url(&app, &dir.path().join("nope"))).send().await.unwrap();
    assert_eq!(missing.status(), 404);
    let file = dir.path().join("a.txt");
    std::fs::write(&file, "x").unwrap();
    let not_dir = client.get(list_url(&app, &file)).send().await.unwrap();
    assert_eq!(not_dir.status(), 400);
    assert_eq!(not_dir.json::<Value>().await.unwrap()["error"], "not_a_folder");
    let locked = dir.path().join("locked");
    std::fs::create_dir(&locked).unwrap();
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
    let forbidden = client.get(list_url(&app, &locked)).send().await.unwrap();
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(forbidden.status(), 403);
    let relative = client.get(app.url("/api/files/list?path=relative/path")).send().await.unwrap();
    assert_eq!(relative.status(), 400);
}

#[tokio::test]
async fn content_serves_whole_files_and_ranges() {
    let app = spawn_app().await;
    let client = app.login().await;
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("train.log");
    std::fs::write(&file, "0123456789").unwrap();
    let whole = client.get(content_url(&app, &file)).send().await.unwrap();
    assert_eq!(whole.status(), 200);
    assert_eq!(whole.headers()["accept-ranges"], "bytes");
    assert_eq!(whole.headers()["content-length"], "10");
    assert_eq!(whole.text().await.unwrap(), "0123456789");
    for (range, status, content_range, body) in [
        ("bytes=2-5", 206, "bytes 2-5/10", "2345"),
        ("bytes=7-", 206, "bytes 7-9/10", "789"),
        ("bytes=-3", 206, "bytes 7-9/10", "789"),
        ("bytes=-300", 206, "bytes 0-9/10", "0123456789"),
        ("bytes=4-400", 206, "bytes 4-9/10", "456789"),
    ] {
        let part = client.get(content_url(&app, &file)).header("range", range).send().await.unwrap();
        assert_eq!(part.status(), status, "{range}");
        assert_eq!(part.headers()["content-range"], content_range, "{range}");
        assert_eq!(part.text().await.unwrap(), body, "{range}");
    }
    for range in ["bytes=10-", "bytes=5-2", "bytes=x-y", "lines=1-2"] {
        let bad = client.get(content_url(&app, &file)).header("range", range).send().await.unwrap();
        assert_eq!(bad.status(), 416, "{range}");
        assert_eq!(bad.headers()["content-range"], "bytes */10", "{range}");
    }
    let empty = dir.path().join("empty.log");
    std::fs::write(&empty, "").unwrap();
    let tail_of_nothing = client.get(content_url(&app, &empty)).header("range", "bytes=-100").send().await.unwrap();
    assert_eq!(tail_of_nothing.status(), 200, "an empty file has no range to give");
    assert_eq!(tail_of_nothing.text().await.unwrap(), "");
}

#[tokio::test]
async fn content_of_a_large_file_arrives_whole() {
    let app = spawn_app().await;
    let client = app.login().await;
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("big.bin");
    let data: Vec<u8> = (0..3_000_000u32).map(|n| (n % 251) as u8).collect();
    std::fs::write(&file, &data).unwrap();
    let got = client.get(content_url(&app, &file)).send().await.unwrap().bytes().await.unwrap();
    assert!(got[..] == data[..]);
    let part = client.get(content_url(&app, &file)).header("range", "bytes=1000000-2499999").send().await.unwrap();
    assert!(part.bytes().await.unwrap()[..] == data[1_000_000..2_500_000]);
}

#[tokio::test]
async fn content_types_cannot_run_in_the_app() {
    let app = spawn_app().await;
    let client = app.login().await;
    let dir = tempfile::tempdir().unwrap();
    for (name, kind, inline) in [
        ("page.html", "text/plain; charset=utf-8", true),
        ("app.js", "text/plain; charset=utf-8", true),
        ("run.py", "text/plain; charset=utf-8", true),
        ("out.log", "text/plain; charset=utf-8", true),
        ("Makefile", "text/plain; charset=utf-8", true),
        ("plot.PNG", "image/png", true),
        ("fig.svg", "image/svg+xml", true),
        ("paper.pdf", "application/pdf", true),
        ("weights.pt", "application/octet-stream", false),
        ("data.zip", "application/octet-stream", false),
    ] {
        let file = dir.path().join(name);
        std::fs::write(&file, "<script>alert(1)</script>").unwrap();
        let response = client.get(content_url(&app, &file)).send().await.unwrap();
        let headers = response.headers();
        assert_eq!(headers["content-type"], kind, "{name}");
        assert_eq!(headers["x-content-type-options"], "nosniff", "{name}");
        let disposition = headers["content-disposition"].to_str().unwrap();
        assert_eq!(disposition.starts_with("inline"), inline, "{name}: {disposition}");
        let policy = headers["content-security-policy"].to_str().unwrap();
        assert_eq!(policy.starts_with("sandbox;"), name != "paper.pdf", "{name}: {policy}");
        assert!(policy.ends_with("frame-ancestors 'self'") && !policy.contains("default-src"), "{name}: {policy}");
    }
    // A binary file without a known extension is not guessed to be text.
    let blob = dir.path().join("core");
    std::fs::write(&blob, [0u8, 159, 146, 150, 0, 1, 2]).unwrap();
    let response = client.get(content_url(&app, &blob)).send().await.unwrap();
    assert_eq!(response.headers()["content-type"], "application/octet-stream");
}

#[tokio::test]
async fn content_can_be_downloaded_under_an_awkward_name() {
    let app = spawn_app().await;
    let client = app.login().await;
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("결과 \"최종\"\n.txt");
    std::fs::write(&file, "ok").unwrap();
    let response = client.get(format!("{}&download=1", content_url(&app, &file))).send().await.unwrap();
    assert_eq!(response.status(), 200);
    let disposition = response.headers()["content-disposition"].to_str().unwrap().to_string();
    assert!(disposition.starts_with("attachment; filename*=UTF-8''"), "{disposition}");
    assert!(disposition.is_ascii() && !disposition.contains('"') && !disposition.contains('\n'), "{disposition}");
    assert!(disposition.contains("%EA%B2%B0%EA%B3%BC"), "{disposition}");
    assert_eq!(response.text().await.unwrap(), "ok");
}

#[tokio::test]
async fn content_of_a_folder_or_a_missing_file_is_an_error() {
    let app = spawn_app().await;
    let client = app.login().await;
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(client.get(content_url(&app, dir.path())).send().await.unwrap().status(), 400);
    assert_eq!(client.get(content_url(&app, &dir.path().join("nope"))).send().await.unwrap().status(), 404);
}

#[tokio::test]
async fn files_need_login() {
    let app = spawn_app().await;
    app.login().await;
    for path in ["/api/files/list?path=/", "/api/files/content?path=/etc/hostname"] {
        assert_eq!(app.client.get(app.url(path)).send().await.unwrap().status(), 401, "{path}");
    }
    let _ = json!({});
}
