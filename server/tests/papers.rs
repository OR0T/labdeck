mod common;
use std::path::Path;

use axum::routing::post;
use axum::{Json, Router};
use common::{spawn_app, TestApp};
use serde_json::{json, Value};

const PDF: &[u8] = b"%PDF-1.4\n% made-up paper\n%%EOF\n";

fn encode(path: &Path) -> String {
    path.to_str().unwrap().bytes().map(|b| format!("%{b:02X}")).collect()
}

fn put(path: &Path, bytes: &[u8]) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bytes).unwrap();
}

/// The papers folder of this app, with dots and links resolved the way the server names it.
fn shelf(app: &TestApp) -> std::path::PathBuf {
    let dir = app.state.config.papers_dir.clone();
    std::fs::create_dir_all(&dir).unwrap();
    dir.canonicalize().unwrap()
}

fn notes_url(app: &TestApp, path: &Path) -> String {
    app.url(&format!("/api/papers/notes?path={}", encode(path)))
}

/// A tool of the user's listening on `port`, in the made-up /proc.
fn running(app: &TestApp, comm: &str, port: u16) {
    let me = unsafe { libc::getuid() };
    let proc_dir = app.proc_dir.path();
    put(&proc_dir.join("100/stat"), format!("100 ({comm}) S 1 100 100 0 -1 0 0 0 0 0 0 0 0 0 20 0 1 0 100 1000000 10 0 0\n").as_bytes());
    put(&proc_dir.join("100/status"), format!("Name:\t{comm}\nUid:\t{me}\t{me}\t{me}\t{me}\n").as_bytes());
    std::fs::create_dir_all(proc_dir.join("100/fd")).unwrap();
    std::os::unix::fs::symlink("socket:[11]", proc_dir.join("100/fd/3")).unwrap();
    let line = format!("   0: 0100007F:{port:04X} 00000000:0000 0A 00000000:00000000 00:00000000 00000000  {me}        0 11 1 0000000000000000 100 0 0 10 0\n");
    put(&proc_dir.join("net/tcp"), format!("head\n{line}").as_bytes());
}

async fn serve(router: Router) -> u16 {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    port
}

#[tokio::test]
async fn papers_need_sign_in() {
    let app = spawn_app().await;
    let paper = shelf(&app).join("a.pdf");
    put(&paper, PDF);
    assert_eq!(app.client.get(app.url("/api/papers")).send().await.unwrap().status(), 401);
    assert_eq!(app.client.get(notes_url(&app, &paper)).send().await.unwrap().status(), 401);
    assert_eq!(app.client.put(notes_url(&app, &paper)).json(&json!({"version": 1, "rev": 0, "pages": {}})).send().await.unwrap().status(), 401);
    let send = app.url(&format!("/api/papers/send?path={}", encode(&paper)));
    assert_eq!(app.client.post(send).send().await.unwrap().status(), 401);
}

#[tokio::test]
async fn lists_the_pdfs_of_the_folder_newest_first() {
    let app = spawn_app().await;
    let client = app.login().await;
    // No folder yet: an empty library, not an error.
    let empty: Value = client.get(app.url("/api/papers")).send().await.unwrap().json().await.unwrap();
    assert_eq!(empty["papers"], json!([]));

    let dir = shelf(&app);
    put(&dir.join("old.pdf"), PDF);
    put(&dir.join("2026/dac/새 논문.PDF"), b"%PDF-1.7 longer");
    put(&dir.join("2026/dac/새 논문.notes.json"), b"{}");
    put(&dir.join("notes.txt"), b"x");
    put(&dir.join(".hidden/secret.pdf"), PDF);
    put(&dir.join(".draft.pdf"), PDF);
    put(&dir.join("a/b/c/d/e/too deep.pdf"), PDF);
    std::os::unix::fs::symlink(dir.join("old.pdf"), dir.join("link.pdf")).unwrap();
    let past = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
    std::fs::File::options().write(true).open(dir.join("old.pdf")).unwrap().set_modified(past).unwrap();

    let found: Value = client.get(app.url("/api/papers")).send().await.unwrap().json().await.unwrap();
    assert_eq!(found["folder"], dir.to_str().unwrap());
    assert_eq!(found["reader"], Value::Null);
    let papers = found["papers"].as_array().unwrap();
    assert_eq!(papers.len(), 2, "{found}");
    assert_eq!(papers[0]["name"], "새 논문.PDF");
    assert_eq!(papers[0]["folder"], "2026/dac");
    assert_eq!(papers[0]["path"], dir.join("2026/dac/새 논문.PDF").to_str().unwrap());
    assert_eq!(papers[0]["size"], 15);
    assert_eq!(papers[0]["notes"], true);
    assert!(papers[0]["modified"].as_i64().unwrap() > papers[1]["modified"].as_i64().unwrap());
    assert_eq!((&papers[1]["name"], &papers[1]["folder"], &papers[1]["notes"]), (&json!("old.pdf"), &json!(""), &json!(false)));
}

#[tokio::test]
async fn notes_are_kept_beside_the_pdf_and_the_pdf_is_not_touched() {
    let app = spawn_app().await;
    let client = app.login().await;
    let paper = shelf(&app).join("sub/paper.pdf");
    put(&paper, PDF);

    let none: Value = client.get(notes_url(&app, &paper)).send().await.unwrap().json().await.unwrap();
    assert_eq!(none, json!({"version": 1, "rev": 0, "pages": {}}));

    let pages = json!({"2": [{"tool": "pen", "colour": "#1a1a1a", "width": 0.003, "points": [0.1, 0.2, 0.3, 0.4]}]});
    let saved = client.put(notes_url(&app, &paper)).json(&json!({"version": 1, "rev": 0, "pages": pages})).send().await.unwrap();
    assert_eq!(saved.status(), 200);
    assert_eq!(saved.json::<Value>().await.unwrap(), json!({"rev": 1}));

    let file = paper.with_file_name("paper.notes.json");
    let stored: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    assert_eq!(stored, json!({"version": 1, "rev": 1, "pages": pages, "saves": []}));
    assert_eq!(std::fs::read(&paper).unwrap(), PDF);
    let names: Vec<_> = std::fs::read_dir(paper.parent().unwrap()).unwrap().map(|e| e.unwrap().file_name()).collect();
    assert_eq!(names.len(), 2, "no temporary file is left: {names:?}");

    assert_eq!(client.get(notes_url(&app, &paper)).send().await.unwrap().json::<Value>().await.unwrap(), stored);
}

#[tokio::test]
async fn a_save_from_stale_notes_is_refused() {
    let app = spawn_app().await;
    let client = app.login().await;
    let paper = shelf(&app).join("paper.pdf");
    put(&paper, PDF);
    let save = |rev: u64, mark: &str| client.put(notes_url(&app, &paper)).json(&json!({"version": 1, "rev": rev, "pages": {"1": [{"mark": mark}]}})).send();
    assert_eq!(save(0, "ipad").await.unwrap().status(), 200);
    let late = save(0, "phone").await.unwrap();
    assert_eq!(late.status(), 409);
    assert_eq!(late.json::<Value>().await.unwrap()["error"], "stale");
    let kept: Value = client.get(notes_url(&app, &paper)).send().await.unwrap().json().await.unwrap();
    assert_eq!(kept["pages"]["1"][0]["mark"], "ipad");
    assert_eq!(save(1, "phone").await.unwrap().json::<Value>().await.unwrap(), json!({"rev": 2}));
}

#[tokio::test]
async fn notes_that_are_not_notes_are_refused() {
    let app = spawn_app().await;
    let client = app.login().await;
    let paper = shelf(&app).join("paper.pdf");
    put(&paper, PDF);
    for body in [json!({"version": 2, "rev": 0, "pages": {}}), json!({"version": 1, "rev": 0, "pages": []}), json!({"version": 1, "pages": {}}), json!([1])] {
        assert_eq!(client.put(notes_url(&app, &paper)).json(&body).send().await.unwrap().status(), 400, "{body}");
    }
}

#[tokio::test]
async fn the_notes_tell_the_names_of_the_last_saves() {
    let app = spawn_app().await;
    let client = app.login().await;
    let paper = shelf(&app).join("paper.pdf");
    put(&paper, PDF);
    for rev in 0..52 {
        let saved = client.put(notes_url(&app, &paper)).json(&json!({"version": 1, "rev": rev, "pages": {}, "save": format!("s{rev}")})).send().await.unwrap();
        assert_eq!(saved.status(), 200);
    }
    let notes: Value = client.get(notes_url(&app, &paper)).send().await.unwrap().json().await.unwrap();
    let saves = notes["saves"].as_array().unwrap();
    assert_eq!((saves.len(), &saves[0], &saves[49]), (50, &json!("s2"), &json!("s51")));
    let long = client.put(notes_url(&app, &paper)).json(&json!({"version": 1, "rev": 52, "pages": {}, "save": "x".repeat(65)})).send().await.unwrap();
    assert_eq!(long.status(), 400);
}

#[tokio::test]
async fn a_notes_file_that_cannot_be_read_is_set_aside_not_written_over() {
    let app = spawn_app().await;
    let client = app.login().await;
    let paper = shelf(&app).join("paper.pdf");
    put(&paper, PDF);
    let file = paper.with_file_name("paper.notes.json");
    // Half-synced, hand-edited, or written by a newer version: it may still hold notes.
    for (damaged, aside) in [("{\"version\": 1, \"rev\": 7, \"pages\": {\"1\": [", "paper.notes.json.bad"), ("{\"version\": 2, \"rev\": 3, \"pages\": {}, \"layers\": []}", "paper.notes.json.bad2")] {
        std::fs::write(&file, damaged).unwrap();
        // The paper still opens, with no notes shown.
        assert_eq!(client.get(notes_url(&app, &paper)).send().await.unwrap().json::<Value>().await.unwrap(), json!({"version": 1, "rev": 0, "pages": {}}));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), damaged, "reading changes nothing");
        let saved = client.put(notes_url(&app, &paper)).json(&json!({"version": 1, "rev": 0, "pages": {"1": []}})).send().await.unwrap();
        assert_eq!(saved.status(), 200);
        assert_eq!(std::fs::read_to_string(paper.with_file_name(aside)).unwrap(), damaged);
        assert_eq!(serde_json::from_slice::<Value>(&std::fs::read(&file).unwrap()).unwrap()["rev"], 1);
    }
}

#[tokio::test]
async fn only_pdfs_inside_the_folder_are_reached() {
    let app = spawn_app().await;
    let client = app.login().await;
    let dir = shelf(&app);
    let outside = tempfile::tempdir().unwrap();
    put(&outside.path().join("out.pdf"), PDF);
    put(&dir.join("text.txt"), b"x");
    put(&dir.join("real.pdf"), PDF);
    std::os::unix::fs::symlink(outside.path().join("out.pdf"), dir.join("link.pdf")).unwrap();
    std::fs::create_dir(dir.join("folder.pdf")).unwrap();
    let body = json!({"version": 1, "rev": 0, "pages": {}});
    for path in [outside.path().join("out.pdf"), dir.join("../papers/../out.pdf"), dir.join("link.pdf"), dir.join("text.txt"), dir.join("missing.pdf"), dir.join("folder.pdf")] {
        assert_eq!(client.get(notes_url(&app, &path)).send().await.unwrap().status(), 404, "{path:?}");
        assert_eq!(client.put(notes_url(&app, &path)).json(&body).send().await.unwrap().status(), 404, "{path:?}");
        let send = app.url(&format!("/api/papers/send?path={}", encode(&path)));
        assert_eq!(client.post(send).send().await.unwrap().status(), 404, "{path:?}");
    }
    assert!(!outside.path().join("out.notes.json").exists());
    assert_eq!(client.get(app.url("/api/papers/notes?path=relative.pdf")).send().await.unwrap().status(), 404);
    assert_eq!(client.get(app.url("/api/papers/notes")).send().await.unwrap().status(), 400);
}

#[tokio::test]
async fn a_paper_is_sent_to_the_running_reader() {
    static GOT: std::sync::Mutex<Vec<u8>> = std::sync::Mutex::new(Vec::new());
    let reader = serve(Router::new().route(
        "/api/papers",
        post(|headers: axum::http::HeaderMap, body: axum::body::Bytes| async move {
            assert!(headers["content-type"].to_str().unwrap().starts_with("multipart/form-data; boundary="));
            *GOT.lock().unwrap() = body.to_vec();
            Json(json!({"id": "ab12/cd", "status": "analyzing"}))
        }),
    ))
    .await;
    let app = spawn_app().await;
    let client = app.login().await;
    let paper = shelf(&app).join("내 \"논문\".pdf");
    put(&paper, PDF);
    let send = app.url(&format!("/api/papers/send?path={}", encode(&paper)));

    let none = client.post(&send).send().await.unwrap();
    assert_eq!(none.status(), 503);
    assert_eq!(none.json::<Value>().await.unwrap()["error"], "no_reader");

    running(&app, "sunlight", reader);
    let listed: Value = client.get(app.url("/api/papers")).send().await.unwrap().json().await.unwrap();
    assert_eq!(listed["reader"], reader);
    let sent = client.post(&send).send().await.unwrap();
    assert_eq!(sent.status(), 200);
    assert_eq!(sent.json::<Value>().await.unwrap(), json!({"port": reader, "path": "/#/paper/ab12%2Fcd", "sent": true}));
    let got = GOT.lock().unwrap().clone();
    let text = String::from_utf8_lossy(&got);
    assert!(text.contains("Content-Disposition: form-data; name=\"file\"; filename=\"내 '논문'.pdf\""), "{text}");
    assert!(got.windows(PDF.len()).any(|window| window == PDF));
}

#[tokio::test]
async fn a_reader_that_refuses_the_paper_is_reported() {
    let refusing = serve(Router::new().route("/api/papers", post(|| async { (axum::http::StatusCode::BAD_REQUEST, Json(json!({"error": "no"}))) }))).await;
    let app = spawn_app().await;
    let client = app.login().await;
    let paper = shelf(&app).join("paper.pdf");
    put(&paper, PDF);
    running(&app, "sunlight", refusing);
    let sent = client.post(app.url(&format!("/api/papers/send?path={}", encode(&paper)))).send().await.unwrap();
    assert_eq!(sent.status(), 502);
    assert_eq!(sent.json::<Value>().await.unwrap()["error"], "reader_failed");
}

/// A stand-in reader that knows the papers it was sent, and how many uploads it took.
async fn knowing_reader() -> (u16, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let uploads = std::sync::Arc::new(AtomicUsize::new(0));
    let counted = uploads.clone();
    let router = Router::new()
        .route(
            "/api/papers",
            post(move |_body: axum::body::Bytes| {
                let counted = counted.clone();
                async move {
                    counted.fetch_add(1, Ordering::SeqCst);
                    Json(json!({"id": "abc123"}))
                }
            }),
        )
        .route("/api/papers/{id}", axum::routing::get(|axum::extract::Path(id): axum::extract::Path<String>| async move {
            if id == "abc123" { Ok(Json(json!({"id": id}))) } else { Err(axum::http::StatusCode::NOT_FOUND) }
        }));
    (serve(router).await, uploads)
}

#[tokio::test]
async fn a_paper_the_reader_already_has_is_not_sent_again() {
    let app = spawn_app().await;
    let client = app.login().await;
    let paper = shelf(&app).join("a.pdf");
    put(&paper, PDF);
    let (port, uploads) = knowing_reader().await;
    running(&app, "sunlight", port);
    let send = app.url(&format!("/api/papers/send?path={}", encode(&paper)));

    let listed: Value = client.get(app.url("/api/papers")).send().await.unwrap().json().await.unwrap();
    assert!(listed["papers"][0].get("reader_id").is_none());
    let first: Value = client.post(&send).send().await.unwrap().json().await.unwrap();
    assert_eq!(first["path"], "/#/paper/abc123");
    let listed: Value = client.get(app.url("/api/papers")).send().await.unwrap().json().await.unwrap();
    assert_eq!(listed["papers"][0]["reader_id"], "abc123");

    let second: Value = client.post(&send).send().await.unwrap().json().await.unwrap();
    assert_eq!(second["path"], "/#/paper/abc123");
    assert_eq!(uploads.load(std::sync::atomic::Ordering::SeqCst), 1);
}

#[tokio::test]
async fn a_paper_the_reader_has_lost_is_sent_again() {
    let app = spawn_app().await;
    let client = app.login().await;
    let paper = shelf(&app).join("a.pdf");
    put(&paper, PDF);
    let (port, uploads) = knowing_reader().await;
    running(&app, "sunlight", port);
    // Remembered under an id the reader does not know any more.
    app.state.store.link("sunlight", "gone999", paper.to_str().unwrap()).unwrap();
    let send = app.url(&format!("/api/papers/send?path={}", encode(&paper)));
    let sent: Value = client.post(&send).send().await.unwrap().json().await.unwrap();
    assert_eq!(sent["path"], "/#/paper/abc123");
    assert_eq!(uploads.load(std::sync::atomic::Ordering::SeqCst), 1);
    assert_eq!(app.state.store.linked("sunlight", paper.to_str().unwrap()).unwrap().as_deref(), Some("abc123"));
}

/// A tools folder whose `sunlight` is started by a script that leaves a mark.
fn startable(dir: &Path, mark: &Path) -> std::path::PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let tools = dir.join("tools");
    let script = dir.join("fake-sunlight");
    put(&script, format!("#!/bin/sh\necho \"$SUNLIGHT_NO_BROWSER\" > '{}'\n", mark.display()).as_bytes());
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    put(
        &tools.join("sunlight.toml"),
        format!(
            "name = \"sunlight\"\ntitle = \"Sunlight\"\nkind = \"reader\"\ncommands = [\"sunlight\"]\n[send]\npath = \"/api/papers\"\nfield = \"file\"\nid = \"id\"\nopen = \"/#/paper/{{id}}\"\n[start]\ncommand = \"{}\"\nenv = {{ SUNLIGHT_NO_BROWSER = \"1\" }}\n",
            script.display()
        )
        .as_bytes(),
    );
    tools
}

#[tokio::test]
async fn the_reader_is_started_when_asked_and_none_runs() {
    let scratch = tempfile::tempdir().unwrap();
    let mark = scratch.path().join("started");
    let tools = startable(scratch.path(), &mark);
    let app = common::spawn_app_with(|config| config.tools_dir = tools).await;
    let client = app.login().await;
    assert_eq!(app.client.post(app.url("/api/papers/reader/start")).send().await.unwrap().status(), 401);

    let listed: Value = client.get(app.url("/api/papers")).send().await.unwrap().json().await.unwrap();
    assert_eq!(listed["can_start"], true);
    assert_eq!(client.post(app.url("/api/papers/reader/start")).send().await.unwrap().status(), 200);
    // The shell makes the file before it writes into it, so the file being there is not enough.
    for _ in 0..50 {
        if std::fs::read_to_string(&mark).is_ok_and(|written| !written.trim().is_empty()) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert_eq!(std::fs::read_to_string(&mark).unwrap().trim(), "1");

    // A running reader is left alone and is not offered again.
    std::fs::remove_file(&mark).unwrap();
    running(&app, "sunlight", 1);
    let listed: Value = client.get(app.url("/api/papers")).send().await.unwrap().json().await.unwrap();
    assert_eq!(listed["can_start"], false);
    assert_eq!(client.post(app.url("/api/papers/reader/start")).send().await.unwrap().status(), 200);
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert!(!mark.exists());
}

#[tokio::test]
async fn nothing_is_started_when_the_command_is_not_there() {
    let scratch = tempfile::tempdir().unwrap();
    let tools = startable(scratch.path(), &scratch.path().join("started"));
    std::fs::remove_file(scratch.path().join("fake-sunlight")).unwrap();
    let app = common::spawn_app_with(|config| config.tools_dir = tools).await;
    let client = app.login().await;
    let listed: Value = client.get(app.url("/api/papers")).send().await.unwrap().json().await.unwrap();
    assert_eq!(listed["can_start"], false);
    assert_eq!(client.post(app.url("/api/papers/reader/start")).send().await.unwrap().status(), 404);
}

/// A site laid out as Sunlight's, whose package puts in a `sunlight` that writes what it was asked
/// into `mark`. `listed` is the SHA-256 the list gives, None for the package's own.
fn sunlight_site(dir: &Path, mark: &Path, listed: Option<&str>) -> String {
    use std::os::unix::fs::PermissionsExt;
    use std::process::Command;
    let package = dir.join("sunlight-9.9.9-linux-x64");
    put(&package.join("VERSION"), b"9.9.9");
    let install = format!(
        "#!/bin/sh\nmkdir -p \"$HOME/.local/bin\"\nprintf '#!/bin/sh\\necho \"$1\" > {}\\n' > \"$HOME/.local/bin/sunlight\"\nchmod 755 \"$HOME/.local/bin/sunlight\"\n",
        mark.display()
    );
    put(&package.join("install.sh"), install.as_bytes());
    std::fs::set_permissions(package.join("install.sh"), std::fs::Permissions::from_mode(0o755)).unwrap();
    let file = "sunlight-9.9.9-linux-x64.tar.gz";
    assert!(Command::new("tar").current_dir(dir).args(["-czf", file, "sunlight-9.9.9-linux-x64"]).status().unwrap().success());
    let summed = Command::new("sha256sum").arg(dir.join(file)).output().unwrap();
    let own = String::from_utf8_lossy(&summed.stdout).split_whitespace().next().unwrap().to_string();
    put(&dir.join("linux.json"), format!("{{\"version\": \"9.9.9\", \"file\": \"{file}\", \"sha256\": \"{}\"}}\n", listed.unwrap_or(&own)).as_bytes());
    format!("file://{}", dir.display())
}

async fn listed(client: &reqwest::Client, app: &TestApp) -> Value {
    client.get(app.url("/api/papers")).send().await.unwrap().json().await.unwrap()
}

#[tokio::test]
async fn a_missing_sunlight_is_installed_set_up_for_frames_and_started() {
    let (home, place) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mark = home.path().join("asked");
    let site = sunlight_site(place.path(), &mark, None);
    let account = home.path().to_path_buf();
    let app = common::spawn_app_with(|config| {
        config.account = account;
        config.sunlight_site = Some(site);
    })
    .await;
    let client = app.login().await;
    assert_eq!(listed(&client, &app).await["can_start"], true);
    assert_eq!(client.post(app.url("/api/papers/reader/start")).send().await.unwrap().status(), 200);
    for _ in 0..200 {
        if std::fs::read_to_string(&mark).is_ok_and(|written| !written.trim().is_empty()) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert_eq!(std::fs::read_to_string(&mark).unwrap().trim(), "start");
    let config = std::fs::read_to_string(home.path().join(".local/share/sunlight/config.ini")).unwrap();
    assert_eq!(config, format!("frame_ancestors=http://localhost:{0} http://labdeck.localhost:{0} http://127.0.0.1:{0}\n", app.port));
    let after = listed(&client, &app).await;
    assert_eq!(after["preparing"], Value::Null);
    assert_eq!(after["setup_error"], Value::Null);
}

#[tokio::test]
async fn a_sunlight_that_cannot_be_installed_says_why() {
    let (home, place) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mark = home.path().join("asked");
    let site = sunlight_site(place.path(), &mark, Some(&"0".repeat(64)));
    let account = home.path().to_path_buf();
    let app = common::spawn_app_with(|config| {
        config.account = account;
        config.sunlight_site = Some(site);
    })
    .await;
    let client = app.login().await;
    assert_eq!(client.post(app.url("/api/papers/reader/start")).send().await.unwrap().status(), 200);
    let mut after = listed(&client, &app).await;
    for _ in 0..200 {
        if !after["setup_error"].is_null() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        after = listed(&client, &app).await;
    }
    assert!(after["setup_error"].as_str().unwrap().contains("SHA-256"), "{after}");
    assert_eq!(after["can_start"], true);
    assert!(!mark.exists());
}

/// A running Sunlight that signs a browser in and lets only another page frame it.
async fn framing_reader(home: &Path) -> u16 {
    put(&home.join(".local/share/sunlight/data/session.json"), br#"{"token": "secret"}"#);
    serve(
        Router::new()
            .route("/api/launch-code", post(|| async { Json(json!({"url": "http://s1.localhost:9/?code=x", "home": "http://s1.localhost:9/"})) }))
            .route("/", axum::routing::get(|| async { ([("content-security-policy", "frame-ancestors http://elsewhere.example")], "page") })),
    )
    .await
}

#[tokio::test]
async fn a_running_sunlight_that_does_not_let_labdeck_frame_it_gets_the_line_for_its_next_start() {
    let home = tempfile::tempdir().unwrap();
    let reader = framing_reader(home.path()).await;
    let account = home.path().to_path_buf();
    let app = common::spawn_app_with(|config| {
        config.account = account;
        config.sunlight_site = Some("file:///nowhere".into());
    })
    .await;
    let client = app.login().await;
    running(&app, "sunlight-server", reader);
    let opened: Value = client.post(app.url("/api/papers/reader/launch")).json(&json!({"port": reader, "path": "/"})).send().await.unwrap().json().await.unwrap();
    let ours = [format!("http://localhost:{}", app.port), format!("http://labdeck.localhost:{}", app.port), format!("http://127.0.0.1:{}", app.port)];
    assert_eq!(opened["frames"], json!(["http://elsewhere.example"]));
    assert_eq!(opened["after_restart"], json!(ours));
    let config = std::fs::read_to_string(home.path().join(".local/share/sunlight/config.ini")).unwrap();
    assert_eq!(config, format!("frame_ancestors={}\n", ours.join(" ")));
}

#[tokio::test]
async fn sunlight_left_to_the_user_is_not_set_up_for_frames() {
    let home = tempfile::tempdir().unwrap();
    let reader = framing_reader(home.path()).await;
    let account = home.path().to_path_buf();
    let app = common::spawn_app_with(|config| config.account = account).await;
    let client = app.login().await;
    running(&app, "sunlight-server", reader);
    let opened: Value = client.post(app.url("/api/papers/reader/launch")).json(&json!({"port": reader, "path": "/"})).send().await.unwrap().json().await.unwrap();
    assert_eq!(opened["after_restart"], json!([]));
    assert!(!home.path().join(".local/share/sunlight/config.ini").exists());
}

#[tokio::test]
async fn a_reader_whose_port_another_account_also_listens_on_is_sent_no_secret() {
    let home = tempfile::tempdir().unwrap();
    put(&home.path().join(".local/share/sunlight/data/session.json"), br#"{"token": "secret"}"#);
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let noted = seen.clone();
    let reader = serve(Router::new().route(
        "/api/launch-code",
        post(move |headers: axum::http::HeaderMap| {
            let noted = noted.clone();
            async move {
                noted.lock().unwrap().extend(headers.iter().filter(|(_, value)| value.as_bytes() == b"secret").map(|(name, _)| name.to_string()));
                Json(json!({"url": "http://s1.localhost:9/?code=x", "home": "http://s1.localhost:9/"}))
            }
        }),
    ))
    .await;
    let account = home.path().to_path_buf();
    let app = common::spawn_app_with(|config| config.account = account).await;
    let client = app.login().await;
    running(&app, "sunlight-server", reader);
    let any6 = "00000000000000000000000000000000";
    let other = unsafe { libc::getuid() } + 1;
    put(&app.proc_dir.path().join("net/tcp6"), format!("head\n   0: {any6}:{reader:04X} {any6}:0000 0A 00000000:00000000 00:00000000 00000000  {other}        0 12 1 0000000000000000 100 0 0 10 0\n").as_bytes());
    let refused = client.post(app.url("/api/papers/reader/launch")).json(&json!({"port": reader, "path": "/"})).send().await.unwrap();
    assert_eq!(refused.status(), 502);
    assert_eq!(*seen.lock().unwrap(), Vec::<String>::new());

    put(&app.proc_dir.path().join("net/tcp6"), b"head\n");
    let opened = client.post(app.url("/api/papers/reader/launch")).json(&json!({"port": reader, "path": "/"})).send().await.unwrap();
    assert_eq!(opened.status(), 200);
    assert_eq!(seen.lock().unwrap().len(), 1);
}
