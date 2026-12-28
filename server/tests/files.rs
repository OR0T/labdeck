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
    let listing: Value = client
        .get(format!("{}&limit=5000", list_url(&app, dir.path())))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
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
async fn a_pdf_range_keeps_the_original_bytes_and_headers_without_text_detection() {
    use std::io::Write;
    let app = spawn_app().await;
    let client = app.login().await;
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("paper.PDF");
    let mut pdf = std::fs::File::create(&file).unwrap();
    pdf.set_len(2 * 1024 * 1024).unwrap();
    pdf.write_all(b"%PDF-1.7\r\n").unwrap();
    let url = format!("{}&decode=1", content_url(&app, &file));
    let head = client.head(&url).send().await.unwrap();
    assert_eq!(head.status(), 200);
    assert_eq!(head.headers()["content-length"], "2097152");
    assert!(!head.headers().contains_key("x-labdeck-encoding"));
    let part = client.get(&url).header("range", "bytes=5-9").send().await.unwrap();
    assert_eq!(part.status(), 206);
    assert_eq!(part.headers()["content-range"], "bytes 5-9/2097152");
    assert_eq!(part.headers()["content-type"], "application/pdf");
    assert_eq!(part.headers()["content-security-policy"], "frame-ancestors 'self'");
    assert_eq!(part.headers()["x-content-type-options"], "nosniff");
    assert_eq!(part.headers()["etag"], head.headers()["etag"]);
    assert_eq!(&part.bytes().await.unwrap()[..], b"1.7\r\n");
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
        assert!(policy.ends_with("frame-ancestors 'self'"), "{name}: {policy}");
        // A picture of markup opened as a page has the device key in its address: it loads
        // nothing from elsewhere, so no other port is sent that address.
        assert_eq!(policy.contains("default-src 'none'"), name == "fig.svg", "{name}: {policy}");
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

fn put_url(app: &TestApp, path: &Path) -> String {
    content_url(app, path)
}

fn leftovers(dir: &Path) -> Vec<String> {
    let mut found: Vec<String> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    found.sort();
    found
}

#[tokio::test]
async fn put_writes_a_new_file() {
    let app = spawn_app().await;
    let client = app.login().await;
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("그림 1.png");
    let data: Vec<u8> = (0..300_000u32).map(|n| (n % 253) as u8).collect();
    let response = client.put(put_url(&app, &file)).body(data.clone()).send().await.unwrap();
    assert_eq!(response.status(), 201);
    let saved: Value = response.json().await.unwrap();
    assert_eq!(saved["path"], std::fs::canonicalize(&file).unwrap().to_str().unwrap());
    assert_eq!(saved["size"], 300_000);
    assert!(std::fs::read(&file).unwrap() == data);
    assert_eq!(leftovers(dir.path()), ["그림 1.png"]);
}

#[tokio::test]
async fn put_refuses_to_overwrite_without_the_flag() {
    let app = spawn_app().await;
    let client = app.login().await;
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("notes.txt");
    std::fs::write(&file, "old").unwrap();
    let refused = client.put(put_url(&app, &file)).body("new").send().await.unwrap();
    assert_eq!(refused.status(), 409);
    assert_eq!(refused.json::<Value>().await.unwrap()["error"], "exists");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "old");
    let replaced = client.put(format!("{}&overwrite=1", put_url(&app, &file))).body("new").send().await.unwrap();
    assert_eq!(replaced.status(), 201);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "new");
    // A folder is never replaced by a file, flag or not.
    std::fs::create_dir(dir.path().join("sub")).unwrap();
    let onto_folder = client.put(format!("{}&overwrite=1", put_url(&app, &dir.path().join("sub")))).body("x").send().await.unwrap();
    assert_eq!(onto_folder.status(), 409);
    assert_eq!(leftovers(dir.path()), ["notes.txt", "sub"]);
}

#[tokio::test]
async fn put_needs_an_existing_folder_and_a_plain_name() {
    let app = spawn_app().await;
    let client = app.login().await;
    let dir = tempfile::tempdir().unwrap();
    let missing = client.put(put_url(&app, &dir.path().join("no/such/a.txt"))).body("x").send().await.unwrap();
    assert_eq!(missing.status(), 404);
    for bad in [dir.path().join(".."), dir.path().join("a").join(".."), std::path::PathBuf::from("/"), std::path::PathBuf::from("relative.txt")] {
        let response = client.put(put_url(&app, &bad)).body("x").send().await.unwrap();
        assert_eq!(response.status(), 400, "{bad:?}");
    }
    let long = dir.path().join("n".repeat(300));
    assert_eq!(client.put(put_url(&app, &long)).body("x").send().await.unwrap().status(), 400);
    assert!(leftovers(dir.path()).is_empty());
    assert_eq!(app.client.put(put_url(&app, &dir.path().join("a.txt"))).body("x").send().await.unwrap().status(), 401);
}

#[tokio::test]
async fn put_leaves_nothing_behind_when_the_upload_breaks() {
    let app = spawn_app().await;
    let client = app.login().await;
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("half.bin");
    let parts = futures_util::stream::iter(vec![
        Ok::<_, std::io::Error>(vec![1u8; 100_000]),
        Err(std::io::Error::other("the phone went into a tunnel")),
    ]);
    let result = client.put(put_url(&app, &file)).body(reqwest::Body::wrap_stream(parts)).send().await;
    assert!(result.is_err() || !result.unwrap().status().is_success());
    for _ in 0..50 {
        if leftovers(dir.path()).is_empty() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert!(leftovers(dir.path()).is_empty(), "{:?}", leftovers(dir.path()));
}

#[tokio::test]
async fn put_over_the_limit_is_413() {
    let app = spawn_app_with(|config| config.upload_limit = 1000).await;
    let client = app.login().await;
    let dir = tempfile::tempdir().unwrap();
    let fits = client.put(put_url(&app, &dir.path().join("fits"))).body(vec![0u8; 1000]).send().await.unwrap();
    assert_eq!(fits.status(), 201);
    let over = client.put(put_url(&app, &dir.path().join("over"))).body(vec![0u8; 1001]).send().await.unwrap();
    assert_eq!(over.status(), 413);
    assert_eq!(over.json::<Value>().await.unwrap()["error"], "too_large");
    // Also when the size is not announced up front.
    let parts = futures_util::stream::iter((0..3).map(|_| Ok::<_, std::io::Error>(vec![0u8; 600])));
    let streamed = client.put(put_url(&app, &dir.path().join("streamed"))).body(reqwest::Body::wrap_stream(parts)).send().await.unwrap();
    assert_eq!(streamed.status(), 413);
    assert_eq!(leftovers(dir.path()), ["fits"]);
}

#[tokio::test]
async fn attach_stores_under_the_state_folder_with_a_clean_name() {
    let app = spawn_app().await;
    let client = app.login().await;
    let name = "../../스크린샷 2026 (1).png";
    let encoded: String = name.bytes().map(|b| format!("%{b:02X}")).collect();
    let response = client.post(app.url(&format!("/api/files/attach?name={encoded}"))).body("PNG").send().await.unwrap();
    assert_eq!(response.status(), 201);
    let path = response.json::<Value>().await.unwrap()["path"].as_str().unwrap().to_string();
    let folder = app.state_dir.path().join("attachments");
    assert_eq!(Path::new(&path).parent().unwrap(), std::fs::canonicalize(&folder).unwrap());
    assert!(path.ends_with("-스크린샷_2026__1_.png"), "{path}");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "PNG");
    // The same name twice gives two files.
    let again = client.post(app.url(&format!("/api/files/attach?name={encoded}"))).body("2").send().await.unwrap();
    assert_ne!(again.json::<Value>().await.unwrap()["path"], path);
    let nameless = client.post(app.url("/api/files/attach?name=...")).body("x").send().await.unwrap();
    assert!(nameless.json::<Value>().await.unwrap()["path"].as_str().unwrap().ends_with("-file"));
    assert_eq!(app.client.post(app.url("/api/files/attach?name=a")).body("x").send().await.unwrap().status(), 401);
}

#[tokio::test]
async fn a_file_with_a_long_hangul_name_is_attached_and_keeps_its_extension() {
    let app = spawn_app().await;
    let client = app.login().await;
    // 84 syllables and the extension: 256 bytes, which a Mac or an iPhone allows, with the time before it too long here.
    let encoded = encode(Path::new(&format!("{}.png", "가".repeat(84))));
    let response = client.post(app.url(&format!("/api/files/attach?name={encoded}"))).body("PNG").send().await.unwrap();
    assert_eq!(response.status(), 201);
    let path = response.json::<Value>().await.unwrap()["path"].as_str().unwrap().to_string();
    assert!(path.contains("-가가가") && path.ends_with("가.png"), "{path}");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "PNG");
}

#[tokio::test]
async fn attachments_older_than_thirty_days_are_removed() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("attachments");
    std::fs::create_dir(&folder).unwrap();
    std::fs::write(folder.join("old.png"), "x").unwrap();
    std::fs::write(folder.join("new.png"), "x").unwrap();
    common::claude::age(&folder.join("old.png"), 31 * 24 * 3600);
    common::claude::age(&folder.join("new.png"), 29 * 24 * 3600);
    labdeck::api::files::remove_old_attachments(dir.path());
    assert_eq!(leftovers(&folder), ["new.png"]);
    // No folder yet is not an error.
    labdeck::api::files::remove_old_attachments(&dir.path().join("nowhere"));
}

#[tokio::test]
async fn put_over_a_script_keeps_it_runnable() {
    use std::os::unix::fs::PermissionsExt;
    let app = spawn_app().await;
    let client = app.login().await;
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("run.sh");
    std::fs::write(&file, "old").unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o750)).unwrap();
    let replaced = client.put(format!("{}&overwrite=1", put_url(&app, &file))).body("new").send().await.unwrap();
    assert_eq!(replaced.status(), 201);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "new");
    assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o750);
}

#[tokio::test]
async fn put_into_a_folder_that_cannot_be_written_says_so() {
    use std::os::unix::fs::PermissionsExt;
    let app = spawn_app().await;
    let client = app.login().await;
    let dir = tempfile::tempdir().unwrap();
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o555)).unwrap();
    let refused = client.put(put_url(&app, &dir.path().join("a.txt"))).body("x").send().await.unwrap();
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(refused.status(), 403);
    assert_eq!(refused.json::<Value>().await.unwrap()["message"], "이 폴더에 쓸 권한이 없습니다.");
}

#[tokio::test]
async fn an_edited_file_stays_in_its_group() {
    use std::os::unix::fs::{chown, MetadataExt, PermissionsExt};
    let app = spawn_app().await;
    let client = app.login().await;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("shared.txt");
    std::fs::write(&path, "one").unwrap();
    let own = std::fs::metadata(&path).unwrap().gid();
    // Needs an account that is in two groups.
    let mut groups = [0 as libc::gid_t; 256];
    let count = unsafe { libc::getgroups(256, groups.as_mut_ptr()) }.max(0) as usize;
    let Some(lab) = groups[..count].iter().copied().find(|g| *g != own) else { return };
    chown(&path, None, Some(lab)).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o660)).unwrap();
    let url = format!("{}&overwrite=1&edit=1", content_url(&app, &path));
    let saved = client.put(&url).body("two").send().await.unwrap();
    assert_eq!(saved.status(), 201);
    let meta = std::fs::metadata(&path).unwrap();
    assert_eq!((std::fs::read_to_string(&path).unwrap().as_str(), meta.gid(), meta.mode() & 0o7777), ("two", lab, 0o660));
}

#[tokio::test]
async fn an_edit_leaves_the_line_ends_of_a_mixed_file() {
    let app = spawn_app().await;
    let client = app.login().await;
    let dir = tempfile::tempdir().unwrap();
    for (name, was, sent, eol, now) in [
        ("mostly-lf", "a\nb\nc\r\nd\n", "a\nB\nc\nd\n", "", "a\nB\nc\r\nd\n"),
        ("mostly-crlf", "\u{feff}a\r\nb\r\nc\nd\r\n", "a\nx\nb\nc\nd\n", "&eol=crlf&bom=1", "\u{feff}a\r\nx\r\nb\r\nc\nd\r\n"),
        ("one-kind", "a\nb\n", "a\r\nb\n", "", "a\r\nb\n"),
    ] {
        let path = dir.path().join(name);
        std::fs::write(&path, was).unwrap();
        let url = format!("{}&overwrite=1&edit=1{eol}", content_url(&app, &path));
        assert_eq!(client.put(&url).body(sent).send().await.unwrap().status(), 201);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), now, "{name}");
    }
}
