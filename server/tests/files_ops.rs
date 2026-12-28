mod common;

use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use common::{spawn_app, spawn_app_with, TestApp};
use serde_json::{json, Value};

fn encode(s: &str) -> String {
    s.bytes().map(|b| format!("%{b:02X}")).collect()
}

fn encode_path(path: &Path) -> String {
    encode(path.to_str().unwrap())
}

fn list_url(app: &TestApp, path: &Path) -> String {
    app.url(&format!("/api/files/list?path={}", encode_path(path)))
}

async fn app_with_home() -> (TestApp, tempfile::TempDir, reqwest::Client) {
    let home = tempfile::tempdir().unwrap();
    let home_path = std::fs::canonicalize(home.path()).unwrap();
    let app = spawn_app_with(|c| (c.home, c.account) = (home_path.clone(), home_path)).await;
    let client = app.login().await;
    (app, home, client)
}

#[tokio::test]
async fn every_write_route_requires_auth_and_same_origin() {
    let (app, home, client) = app_with_home().await;
    let dir = home.path().join("work");
    std::fs::create_dir(&dir).unwrap();
    let file = dir.join("a.txt");
    std::fs::write(&file, "hi").unwrap();
    let p = file.to_str().unwrap();
    let d = dir.to_str().unwrap();

    let post_routes: Vec<(&str, Value)> = vec![
        ("/api/files/mkdir", json!({"path": format!("{d}/sub")})),
        ("/api/files/touch", json!({"path": format!("{d}/new.txt")})),
        ("/api/files/rename", json!({"path": p, "new_name": "b.txt"})),
        ("/api/files/move", json!({"items": [p], "dest": d})),
        ("/api/files/copy", json!({"items": [p], "dest": d})),
        ("/api/files/duplicate", json!({"items": [p]})),
        ("/api/files/chmod", json!({"path": p, "mode": 0o644})),
        ("/api/files/trash", json!({"items": [p]})),
        ("/api/files/trash/restore", json!({"items": [{"id": "none"}]})),
        ("/api/files/trash/empty", json!({})),
        ("/api/files/delete_permanent", json!({"items": [p], "confirm": true})),
        ("/api/files/zip-ticket", json!({"paths": [p]})),
    ];

    for (route, body) in &post_routes {
        let unauth = app.client.post(app.url(route)).json(body).send().await.unwrap();
        assert_eq!(unauth.status(), 401, "unauth POST {route}");

        let cross = client
            .post(app.url(route))
            .header("origin", "http://evil.example")
            .json(body)
            .send()
            .await
            .unwrap();
        assert_eq!(cross.status(), 403, "cross-origin POST {route}");
    }

    // PUT /api/files/content cross-origin check as well.
    let put_url = app.url(&format!("/api/files/content?path={}", encode(&format!("{d}/up.txt"))));
    assert_eq!(app.client.put(&put_url).body("x").send().await.unwrap().status(), 401);
    assert_eq!(
        client
            .put(&put_url)
            .header("origin", "http://evil.example")
            .body("x")
            .send()
            .await
            .unwrap()
            .status(),
        403
    );

    // GET routes also require auth.
    for route in [
        format!("/api/files/info?path={}", encode(p)),
        "/api/files/trash".to_string(),
        format!("/api/files/search?path={}&q=a", encode(d)),
        format!("/api/files/watch?path={}", encode(d)),
        "/api/files/zip?ticket=bogus".to_string(),
    ] {
        assert_eq!(app.client.get(app.url(&route)).send().await.unwrap().status(), 401, "unauth GET {route}");
    }
}

#[tokio::test]
async fn state_dir_cannot_be_written_or_deleted() {
    let (app, home, client) = app_with_home().await;
    let state_dir = std::fs::canonicalize(app.state_dir.path()).unwrap();
    let inside = state_dir.join("secret.txt");
    std::fs::write(&inside, "keep").unwrap();
    let outside = home.path().join("out.txt");
    std::fs::write(&outside, "ok").unwrap();

    let s_dir = state_dir.to_str().unwrap();
    let s_in = inside.to_str().unwrap();
    let s_out = outside.to_str().unwrap();
    let s_home = home.path().to_str().unwrap();

    for (route, body) in [
        ("/api/files/mkdir", json!({"path": format!("{s_dir}/evil")})),
        ("/api/files/touch", json!({"path": format!("{s_dir}/evil.txt")})),
        ("/api/files/rename", json!({"path": s_in, "new_name": "renamed.txt"})),
        ("/api/files/rename", json!({"path": s_dir, "new_name": "moved_state"})),
        ("/api/files/move", json!({"items": [s_in], "dest": s_home})),
        ("/api/files/move", json!({"items": [s_out], "dest": s_dir})),
        ("/api/files/copy", json!({"items": [s_out], "dest": s_dir})),
        ("/api/files/duplicate", json!({"items": [s_in]})),
        ("/api/files/chmod", json!({"path": s_in, "mode": 0o777})),
        ("/api/files/trash", json!({"items": [s_in]})),
        ("/api/files/trash", json!({"items": [s_dir]})),
        ("/api/files/delete_permanent", json!({"items": [s_in], "confirm": true})),
        ("/api/files/delete_permanent", json!({"items": [s_dir], "confirm": true})),
    ] {
        let resp = client.post(app.url(route)).json(&body).send().await.unwrap();
        assert_eq!(resp.status(), 403, "{route} with {body}");
        assert_eq!(resp.json::<Value>().await.unwrap()["error"], "protected", "{route}");
    }

    let put_state = app.url(&format!("/api/files/content?path={}", encode(&format!("{s_dir}/pwn.txt"))));
    let resp = client.put(&put_state).body("x").send().await.unwrap();
    assert_eq!(resp.status(), 403);
    assert_eq!(std::fs::read_to_string(&inside).unwrap(), "keep");
}

#[tokio::test]
async fn root_and_home_cannot_be_deleted_moved_or_renamed() {
    let (app, home, client) = app_with_home().await;
    let h = std::fs::canonicalize(home.path()).unwrap();
    let h_str = h.to_str().unwrap();
    let dest = h.join("dest");
    std::fs::create_dir(&dest).unwrap();
    let dest_str = dest.to_str().unwrap();

    for target in ["/", h_str] {
        for (route, body) in [
            ("/api/files/trash", json!({"items": [target]})),
            ("/api/files/delete_permanent", json!({"items": [target], "confirm": true})),
            ("/api/files/rename", json!({"path": target, "new_name": "other"})),
            ("/api/files/move", json!({"items": [target], "dest": dest_str})),
        ] {
            let resp = client.post(app.url(route)).json(&body).send().await.unwrap();
            assert!(
                resp.status() == 403 || resp.status() == 400,
                "{route} on {target} gave {}",
                resp.status()
            );
        }
    }
    assert!(h.exists());
}

#[tokio::test]
async fn symlinks_are_acted_on_themselves_never_followed() {
    let (app, home, client) = app_with_home().await;
    let work = home.path().join("sym");
    std::fs::create_dir(&work).unwrap();
    let target_dir = work.join("real_dir");
    std::fs::create_dir(&target_dir).unwrap();
    let target_file = target_dir.join("keep.txt");
    std::fs::write(&target_file, "precious").unwrap();
    std::fs::set_permissions(&target_file, std::fs::Permissions::from_mode(0o640)).unwrap();

    let link_file = work.join("link_to_file");
    let link_dir = work.join("link_to_dir");
    std::os::unix::fs::symlink(&target_file, &link_file).unwrap();
    std::os::unix::fs::symlink(&target_dir, &link_dir).unwrap();

    // chmod on symlink is refused and does not modify target
    let resp = client
        .post(app.url("/api/files/chmod"))
        .json(&json!({"path": link_file, "mode": 0o777}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 400);
    assert_eq!(std::fs::metadata(&target_file).unwrap().permissions().mode() & 0o777, 0o640);

    // moving a symlink moves the symlink, leaving target untouched
    let moved_dir = work.join("dest");
    std::fs::create_dir(&moved_dir).unwrap();
    let resp = client
        .post(app.url("/api/files/move"))
        .json(&json!({"items": [link_file], "dest": moved_dir}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    let moved_link = moved_dir.join("link_to_file");
    assert!(std::fs::symlink_metadata(&moved_link).unwrap().file_type().is_symlink());
    assert!(target_file.exists());

    // trashing a directory symlink trashes ONLY the symlink, target dir and its contents remain
    let resp = client
        .post(app.url("/api/files/trash"))
        .json(&json!({"items": [link_dir]}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    assert!(std::fs::symlink_metadata(&link_dir).is_err());
    assert_eq!(std::fs::read_to_string(&target_file).unwrap(), "precious");

    // uploading with overwrite=1 onto a symlink replaces the symlink, not the target file
    let resp = client
        .put(app.url(&format!("/api/files/content?path={}&overwrite=1", encode_path(&moved_link))))
        .body("new content")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 201);
    assert!(!std::fs::symlink_metadata(&moved_link).unwrap().file_type().is_symlink());
    assert_eq!(std::fs::read_to_string(&moved_link).unwrap(), "new content");
    assert_eq!(std::fs::read_to_string(&target_file).unwrap(), "precious");
}

#[tokio::test]
async fn mkdir_touch_rename_duplicate_copy_move_and_no_silent_overwrite() {
    let (app, home, client) = app_with_home().await;
    let work = std::fs::canonicalize(home.path()).unwrap().join("ops");

    // mkdir
    let r = client.post(app.url("/api/files/mkdir")).json(&json!({"path": work})).send().await.unwrap();
    assert_eq!(r.status(), 201);
    assert!(work.is_dir());
    // duplicate mkdir -> 409
    let r = client.post(app.url("/api/files/mkdir")).json(&json!({"path": work})).send().await.unwrap();
    assert_eq!(r.status(), 409);

    // touch
    let f1 = work.join("hello.txt");
    let r = client.post(app.url("/api/files/touch")).json(&json!({"path": f1})).send().await.unwrap();
    assert_eq!(r.status(), 201);
    assert_eq!(std::fs::read_to_string(&f1).unwrap(), "");
    let r = client.post(app.url("/api/files/touch")).json(&json!({"path": f1})).send().await.unwrap();
    assert_eq!(r.status(), 409);

    std::fs::write(&f1, "v1").unwrap();
    let f2 = work.join("other.txt");
    std::fs::write(&f2, "v2").unwrap();

    // rename conflict -> 409
    let r = client
        .post(app.url("/api/files/rename"))
        .json(&json!({"path": f1, "new_name": "other.txt"}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 409);
    assert_eq!(std::fs::read_to_string(&f2).unwrap(), "v2");

    // rename ok
    let r = client
        .post(app.url("/api/files/rename"))
        .json(&json!({"path": f1, "new_name": "renamed.txt"}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    let renamed = work.join("renamed.txt");
    assert_eq!(std::fs::read_to_string(&renamed).unwrap(), "v1");

    // duplicate creates unique copies
    let r = client
        .post(app.url("/api/files/duplicate"))
        .json(&json!({"items": [renamed]}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    let v: Value = r.json().await.unwrap();
    let dup1 = PathBuf::from(v["copied"][0]["to"].as_str().unwrap());
    assert_eq!(dup1.file_name().unwrap(), "renamed copy.txt");
    assert_eq!(std::fs::read_to_string(&dup1).unwrap(), "v1");

    let r = client
        .post(app.url("/api/files/duplicate"))
        .json(&json!({"items": [renamed]}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    let v: Value = r.json().await.unwrap();
    assert_eq!(Path::new(v["copied"][0]["to"].as_str().unwrap()).file_name().unwrap(), "renamed copy 2.txt");

    // copy folder recursively, and refuse copy/move into itself
    let folder = work.join("tree");
    let nested = folder.join("inner");
    std::fs::create_dir_all(&nested).unwrap();
    std::fs::write(nested.join("leaf.txt"), "leaf").unwrap();

    let into_self = client
        .post(app.url("/api/files/move"))
        .json(&json!({"items": [folder], "dest": nested}))
        .send()
        .await
        .unwrap();
    assert_eq!(into_self.status(), 400);
    assert_eq!(into_self.json::<Value>().await.unwrap()["error"], "into_self");

    let copy_into_self = client
        .post(app.url("/api/files/copy"))
        .json(&json!({"items": [folder], "dest": nested}))
        .send()
        .await
        .unwrap();
    assert_eq!(copy_into_self.status(), 400);

    let dest = work.join("dest");
    std::fs::create_dir(&dest).unwrap();
    let r = client
        .post(app.url("/api/files/copy"))
        .json(&json!({"items": [folder], "dest": dest}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    assert_eq!(std::fs::read_to_string(dest.join("tree/inner/leaf.txt")).unwrap(), "leaf");

    // copy again without overwrite -> 409
    let r = client
        .post(app.url("/api/files/copy"))
        .json(&json!({"items": [folder], "dest": dest}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 409);

    // move into dest without overwrite -> 409
    let r = client
        .post(app.url("/api/files/move"))
        .json(&json!({"items": [folder], "dest": dest}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 409);
}

#[tokio::test]
async fn trash_follows_freedesktop_spec_restore_and_empty() {
    let (app, home, client) = app_with_home().await;
    let h = std::fs::canonicalize(home.path()).unwrap();
    let file = h.join("report 최종.txt");
    std::fs::write(&file, "important").unwrap();

    let r = client.post(app.url("/api/files/trash")).json(&json!({"items": [file]})).send().await.unwrap();
    assert_eq!(r.status(), 200);
    let trashed: Value = r.json().await.unwrap();
    let id = trashed["trashed"][0]["trash_id"].as_str().unwrap().to_string();
    assert!(!file.exists());

    // Check FreeDesktop .trashinfo and files layout
    let info_file = h.join(".local/share/Trash/info").join(format!("{id}.trashinfo"));
    let data_file = h.join(".local/share/Trash/files").join(&id);
    assert!(info_file.is_file());
    assert_eq!(std::fs::read_to_string(&data_file).unwrap(), "important");
    let info_text = std::fs::read_to_string(&info_file).unwrap();
    assert!(info_text.starts_with("[Trash Info]\nPath="), "{info_text}");
    assert!(info_text.contains("DeletionDate="), "{info_text}");

    // List trash
    let list: Value = client.get(app.url("/api/files/trash")).send().await.unwrap().json().await.unwrap();
    assert_eq!(list["items"].as_array().unwrap().len(), 1);
    assert_eq!(list["items"][0]["id"], id);
    assert_eq!(list["items"][0]["original_path"], file.to_str().unwrap());

    // Conflict on restore if file recreated
    std::fs::write(&file, "blocker").unwrap();
    let conflict = client
        .post(app.url("/api/files/trash/restore"))
        .json(&json!({"items": [{"id": id}]}))
        .send()
        .await
        .unwrap();
    assert_eq!(conflict.status(), 409);
    std::fs::remove_file(&file).unwrap();

    // Restore works
    let restored = client
        .post(app.url("/api/files/trash/restore"))
        .json(&json!({"items": [{"id": id}]}))
        .send()
        .await
        .unwrap();
    assert_eq!(restored.status(), 200);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "important");
    assert!(!info_file.exists());

    // Trash again and empty trash
    let r = client.post(app.url("/api/files/trash")).json(&json!({"items": [file]})).send().await.unwrap();
    assert_eq!(r.status(), 200);
    let r = client.post(app.url("/api/files/trash/empty")).json(&json!({})).send().await.unwrap();
    assert_eq!(r.status(), 200);
    let list: Value = client.get(app.url("/api/files/trash")).send().await.unwrap().json().await.unwrap();
    assert!(list["items"].as_array().unwrap().is_empty());
}

#[tokio::test]
async fn info_and_chmod_and_if_match_edit_protection() {
    let (app, home, client) = app_with_home().await;
    let file = std::fs::canonicalize(home.path()).unwrap().join("edit.txt");
    std::fs::write(&file, "hello").unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();

    // info
    let info: Value = client
        .get(app.url(&format!("/api/files/info?path={}", encode_path(&file))))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(info["size"], 5);
    assert_eq!(info["mode"], 0o644);
    assert!(!info["owner"].as_str().unwrap().is_empty());
    assert!(!info["group"].as_str().unwrap().is_empty());

    // chmod
    let r = client
        .post(app.url("/api/files/chmod"))
        .json(&json!({"path": file, "mode": 0o750}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o750);

    // ETag + If-Match save conflict check
    let get = client.get(app.url(&format!("/api/files/content?path={}", encode_path(&file)))).send().await.unwrap();
    let etag = get.headers()["etag"].to_str().unwrap().to_string();

    // Save with matching ETag succeeds
    let save1 = client
        .put(app.url(&format!("/api/files/content?path={}&overwrite=1&if_match={}", encode_path(&file), encode(&etag))))
        .body("hello world")
        .send()
        .await
        .unwrap();
    assert_eq!(save1.status(), 201);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "hello world");

    // Save again with stale ETag -> 409 changed
    let save2 = client
        .put(app.url(&format!("/api/files/content?path={}&overwrite=1&if_match={}", encode_path(&file), encode(&etag))))
        .body("clobber")
        .send()
        .await
        .unwrap();
    assert_eq!(save2.status(), 409);
    assert_eq!(save2.json::<Value>().await.unwrap()["error"], "changed");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "hello world");
}

#[tokio::test]
async fn streamed_zip_downloads_multiple_files_and_folders() {
    let (app, home, client) = app_with_home().await;
    let work = std::fs::canonicalize(home.path()).unwrap().join("pack");
    std::fs::create_dir_all(work.join("sub")).unwrap();
    std::fs::write(work.join("a.txt"), "alpha").unwrap();
    std::fs::write(work.join("sub/한글.txt"), "안녕하세요").unwrap();

    let ticket_resp = client
        .post(app.url("/api/files/zip-ticket"))
        .json(&json!({"paths": [work.join("a.txt"), work.join("sub")], "name": "bundle.zip"}))
        .send()
        .await
        .unwrap();
    assert_eq!(ticket_resp.status(), 200);
    let ticket = ticket_resp.json::<Value>().await.unwrap()["ticket"].as_str().unwrap().to_string();

    let zip_url = app.url(&format!("/api/files/zip?ticket={ticket}"));
    let resp = client.get(&zip_url).send().await.unwrap();
    assert_eq!(resp.status(), 200);
    assert_eq!(resp.headers()["content-type"], "application/zip");
    let bytes = resp.bytes().await.unwrap();

    // Ticket is single-use
    assert_eq!(client.get(&zip_url).send().await.unwrap().status(), 401);

    // Validate the streamed zip with Python's stdlib zipfile (CRC + exact contents + UTF-8 names)
    let tmp_zip = home.path().join("verify.zip");
    std::fs::write(&tmp_zip, &bytes).unwrap();
    let out = std::process::Command::new("python3")
        .args([
            "-c",
            "import sys, zipfile, json; z=zipfile.ZipFile(sys.argv[1]); assert z.testzip() is None; print(json.dumps({n: z.read(n).decode() for n in z.namelist() if not n.endswith('/')}))",
            tmp_zip.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    let contents: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(contents["a.txt"], "alpha");
    assert_eq!(contents["sub/한글.txt"], "안녕하세요");
}

#[tokio::test]
async fn a_zip_tells_what_could_not_go_into_it() {
    use std::os::unix::fs::PermissionsExt;
    let (app, home, client) = app_with_home().await;
    let work = std::fs::canonicalize(home.path()).unwrap().join("pack");
    std::fs::create_dir_all(work.join("shut")).unwrap();
    for name in ["a.txt", "secret.txt", "shut/in.txt"] {
        std::fs::write(work.join(name), "x").unwrap();
    }
    std::os::unix::fs::symlink("/made/up", work.join("data")).unwrap();
    let mode = |name: &str, bits| std::fs::set_permissions(work.join(name), std::fs::Permissions::from_mode(bits)).unwrap();
    mode("secret.txt", 0o000);
    mode("shut", 0o000);
    let ticket: Value = client.post(app.url("/api/files/zip-ticket")).json(&json!({"paths": [work]})).send().await.unwrap().json().await.unwrap();
    let bytes = client.get(app.url(&format!("/api/files/zip?ticket={}", ticket["ticket"].as_str().unwrap()))).send().await.unwrap().bytes().await.unwrap();
    mode("shut", 0o700);
    let packed = home.path().join("left.zip");
    std::fs::write(&packed, &bytes).unwrap();
    let script = "import sys, zipfile, json; z=zipfile.ZipFile(sys.argv[1]); assert z.testzip() is None; print(json.dumps({n: z.read(n).decode() for n in z.namelist() if not n.endswith('/')}))";
    let out = std::process::Command::new("python3").args(["-c", script, packed.to_str().unwrap()]).output().unwrap();
    let contents: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(contents["pack/a.txt"], "x");
    assert_eq!(contents.as_object().unwrap().len(), 2);
    let told = contents["빠진 파일.txt"].as_str().unwrap();
    for line in ["pack/secret.txt (읽을 수 없음)", "pack/shut/ (읽을 수 없음)", "pack/data (다른 곳을 가리키는 링크)"] {
        assert!(told.lines().any(|one| one == line), "{line} in {told}");
    }
}

#[tokio::test]
async fn files_whose_names_read_the_same_are_each_in_the_zip() {
    let (app, home, client) = app_with_home().await;
    let work = std::fs::canonicalize(home.path()).unwrap().join("old");
    std::fs::create_dir(&work).unwrap();
    // Two names in CP949, which are both four unreadable letters in UTF-8.
    for (name, text) in [(&b"\xba\xb8\xb0\xed.txt"[..], "report"), (&b"\xbb\xe7\xc1\xf8.txt"[..], "data")] {
        std::fs::write(work.join(OsString::from_vec(name.to_vec())), text).unwrap();
    }
    let ticket: Value = client.post(app.url("/api/files/zip-ticket")).json(&json!({"paths": [work]})).send().await.unwrap().json().await.unwrap();
    let zip_url = app.url(&format!("/api/files/zip?ticket={}", ticket["ticket"].as_str().unwrap()));
    let bytes = client.get(&zip_url).send().await.unwrap().bytes().await.unwrap();
    let packed = home.path().join("old.zip");
    std::fs::write(&packed, &bytes).unwrap();
    let out = home.path().join("out");
    let script = "import sys, zipfile; zipfile.ZipFile(sys.argv[1]).extractall(sys.argv[2])";
    assert!(std::process::Command::new("python3").args(["-c", script]).args([&packed, &out]).status().unwrap().success());
    let mut texts: Vec<String> = std::fs::read_dir(out.join("old")).unwrap().map(|e| std::fs::read_to_string(e.unwrap().path()).unwrap()).collect();
    texts.sort();
    assert_eq!(texts, ["data", "report"]);
}

#[tokio::test]
async fn a_file_with_the_longest_name_is_duplicated() {
    let (app, home, client) = app_with_home().await;
    let work = std::fs::canonicalize(home.path()).unwrap();
    let file = work.join(format!("{}.txt", "가".repeat(83)));
    std::fs::write(&file, "text").unwrap();
    let resp = client.post(app.url("/api/files/duplicate")).json(&json!({"items": [file]})).send().await.unwrap();
    assert_eq!(resp.status(), 200);
    let to = resp.json::<Value>().await.unwrap()["copied"][0]["to"].as_str().unwrap().to_string();
    assert!(to.ends_with("가 copy.txt"), "{to}");
    assert_eq!(std::fs::read_to_string(to).unwrap(), "text");
    // Nearly all of it after its only dot.
    let file = work.join(format!("a.{}", "b".repeat(253)));
    std::fs::write(&file, "text").unwrap();
    let resp = client.post(app.url("/api/files/duplicate")).json(&json!({"items": [file]})).send().await.unwrap();
    assert_eq!(resp.status(), 200);
}

#[tokio::test]
async fn search_streams_hits_and_matches_nfd_korean() {
    let (app, home, client) = app_with_home().await;
    let work = std::fs::canonicalize(home.path()).unwrap().join("find");
    std::fs::create_dir_all(work.join("deep")).unwrap();
    std::fs::write(work.join("Report.md"), "1").unwrap();
    // NFD decomposed "가나다.txt"
    let nfd_name = "\u{1100}\u{1161}\u{1102}\u{1161}\u{1103}\u{1161}.txt";
    std::fs::write(work.join("deep").join(nfd_name), "2").unwrap();
    std::fs::write(work.join(".hidden_report"), "3").unwrap();

    // Search NFC "가나다" finds NFD file
    let resp = client
        .get(app.url(&format!("/api/files/search?path={}&q={}", encode_path(&work), encode("가나다"))))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    let body = resp.text().await.unwrap();
    assert!(body.contains("event: hit"), "{body}");
    assert!(body.contains("event: done"), "{body}");
    assert!(body.contains(nfd_name), "{body}");

    // Hidden excluded by default, included when hidden=1
    let resp = client
        .get(app.url(&format!("/api/files/search?path={}&q=report", encode_path(&work))))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(resp.contains("Report.md"));
    assert!(!resp.contains(".hidden_report"));

    let resp2 = client
        .get(app.url(&format!("/api/files/search?path={}&q=report&hidden=1", encode_path(&work))))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(resp2.contains(".hidden_report"));
}

#[tokio::test]
async fn awkward_names_including_invalid_utf8_and_nfd_work() {
    let (app, home, client) = app_with_home().await;
    let work = std::fs::canonicalize(home.path()).unwrap().join("weird");
    std::fs::create_dir(&work).unwrap();

    // Newlines and quotes
    let quoted = work.join("line1\n\"quoted\" 'file'.txt");
    std::fs::write(&quoted, "qdata").unwrap();

    // NFD Korean
    let nfd = work.join("\u{1100}\u{1161}NFD.txt");
    std::fs::write(&nfd, "nfddata").unwrap();

    // Invalid UTF-8 raw bytes
    let raw_name = OsString::from_vec(b"bad\xff\xfe.txt".to_vec());
    let raw_path = work.join(&raw_name);
    std::fs::write(&raw_path, "rawdata").unwrap();

    let listing: Value = client.get(list_url(&app, &work)).send().await.unwrap().json().await.unwrap();
    let entries = listing["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 3);

    // Find the invalid-utf8 entry and read + trash + restore it via its `raw` handle
    let bad_entry = entries.iter().find(|e| e.get("raw").and_then(Value::as_str).is_some()).expect("raw handle");
    let raw_handle = bad_entry["raw"].as_str().unwrap().to_string();

    let got = client
        .get(app.url(&format!("/api/files/content?path={}", encode(&raw_handle))))
        .send()
        .await
        .unwrap();
    assert_eq!(got.status(), 200);
    assert_eq!(got.text().await.unwrap(), "rawdata");

    let trashed = client
        .post(app.url("/api/files/trash"))
        .json(&json!({"items": [raw_handle]}))
        .send()
        .await
        .unwrap();
    assert_eq!(trashed.status(), 200);
    assert!(!raw_path.exists());

    // Quoted & NFD files are readable
    assert_eq!(
        client
            .get(app.url(&format!("/api/files/content?path={}", encode_path(&quoted))))
            .send()
            .await
            .unwrap()
            .text()
            .await
            .unwrap(),
        "qdata"
    );
    assert_eq!(
        client
            .get(app.url(&format!("/api/files/content?path={}", encode_path(&nfd))))
            .send()
            .await
            .unwrap()
            .text()
            .await
            .unwrap(),
        "nfddata"
    );
}

#[tokio::test]
async fn list_returns_metadata_free_space_and_handles_10000_entries() {
    let app = spawn_app().await;
    let client = app.login().await;
    let dir = tempfile::tempdir().unwrap();
    for n in 0..10_000 {
        std::fs::write(dir.path().join(format!("e{n:05}.txt")), "").unwrap();
    }
    let listing: Value = client.get(list_url(&app, dir.path())).send().await.unwrap().json().await.unwrap();
    assert_eq!(listing["entries"].as_array().unwrap().len(), 10_000);
    assert_eq!(listing["truncated"], false);
    assert!(listing["free_bytes"].as_u64().unwrap() > 0);
    assert!(listing["entries"][0]["mode"].as_u64().is_some());
}

#[tokio::test]
async fn folder_upload_mkdirs_creates_subdirectories() {
    let (app, home, client) = app_with_home().await;
    let dest = std::fs::canonicalize(home.path()).unwrap().join("up/a/b/c.txt");
    let resp = client
        .put(app.url(&format!("/api/files/content?path={}&mkdirs=1", encode_path(&dest))))
        .body("nested")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 201);
    assert_eq!(std::fs::read_to_string(&dest).unwrap(), "nested");
}

#[tokio::test]
async fn watch_emits_changed_event_when_folder_updates() {
    use futures_util::StreamExt;
    let (app, home, client) = app_with_home().await;
    let dir = std::fs::canonicalize(home.path()).unwrap().join("watched");
    std::fs::create_dir(&dir).unwrap();

    let resp = client
        .get(app.url(&format!("/api/files/watch?path={}", encode_path(&dir))))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);

    let touch_dir = dir.clone();
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        std::fs::write(touch_dir.join("added.txt"), "hi").unwrap();
    });

    let mut stream = resp.bytes_stream();
    let chunk = tokio::time::timeout(std::time::Duration::from_secs(4), stream.next())
        .await
        .expect("timed out waiting for watch event")
        .expect("stream ended")
        .expect("read error");
    let text = String::from_utf8_lossy(&chunk);
    assert!(text.contains("event: changed"), "{text}");
}


/// labdeck as it is installed: its own folder is inside the home folder.
async fn app_in_its_home() -> (TestApp, tempfile::TempDir, PathBuf, reqwest::Client) {
    let home = tempfile::tempdir().unwrap();
    let h = std::fs::canonicalize(home.path()).unwrap();
    let state = h.join(".local/share/labdeck");
    std::fs::create_dir_all(&state).unwrap();
    std::fs::write(state.join("keep.db"), "keep").unwrap();
    let (at, state_at) = (h.clone(), state.clone());
    let app = spawn_app_with(|c| {
        c.home = at.clone();
        c.account = at;
        c.state_dir = state_at;
    })
    .await;
    let client = app.login().await;
    (app, home, h, client)
}

#[tokio::test]
async fn the_folders_above_labdecks_own_take_files_as_any_other() {
    let (app, _home, h, client) = app_in_its_home().await;
    let at = |rest: &str| h.join(rest).to_str().unwrap().to_string();
    std::fs::create_dir(h.join("work")).unwrap();
    for name in ["moved", "copied", "twin", "gone"] {
        std::fs::write(h.join("work").join(name), name).unwrap();
    }
    std::fs::rename(h.join("work/gone"), h.join("gone")).unwrap();
    std::fs::rename(h.join("work/twin"), h.join("twin")).unwrap();

    let post = |route: &'static str, body: Value| client.post(app.url(route)).json(&body).send();
    let home = h.to_str().unwrap();
    for (route, body) in [
        ("/api/files/move", json!({"items": [at("work/moved")], "dest": home})),
        ("/api/files/copy", json!({"items": [at("work/copied")], "dest": home})),
        ("/api/files/copy", json!({"items": [at("work/copied")], "dest": at(".local/share")})),
        ("/api/files/duplicate", json!({"items": [at("twin")]})),
        ("/api/files/mkdir", json!({"path": at("new/deep"), "recursive": true})),
        ("/api/files/mkdir", json!({"path": at(".local/share"), "recursive": true})),
    ] {
        let answer = post(route, body.clone()).await.unwrap();
        assert!(answer.status().is_success(), "{route} {body}: {}", answer.text().await.unwrap());
    }
    for made in ["moved", "copied", ".local/share/copied", "twin copy", "new/deep"] {
        assert!(h.join(made).exists(), "{made}");
    }

    let trashed: Value = post("/api/files/trash", json!({"items": [at("gone")]})).await.unwrap().json().await.unwrap();
    assert!(!h.join("gone").exists());
    let id = trashed["trashed"][0]["trash_id"].as_str().unwrap();
    let back = post("/api/files/trash/restore", json!({"items": [{"id": id}]})).await.unwrap();
    assert!(back.status().is_success(), "{}", back.text().await.unwrap());
    assert_eq!(std::fs::read_to_string(h.join("gone")).unwrap(), "gone");
}

#[tokio::test]
async fn nothing_replaces_or_enters_labdecks_own_folder_inside_the_home() {
    let (app, _home, h, client) = app_in_its_home().await;
    let at = |rest: &str| h.join(rest).to_str().unwrap().to_string();
    std::fs::create_dir_all(h.join("work/.local/share/labdeck")).unwrap();
    std::fs::write(h.join("work/evil"), "evil").unwrap();
    for (route, body) in [
        // Put in place of a folder that holds it.
        ("/api/files/move", json!({"items": [at("work/.local")], "dest": h, "overwrite": true})),
        ("/api/files/copy", json!({"items": [at("work/.local")], "dest": h, "overwrite": true})),
        ("/api/files/copy", json!({"items": [at("work/.local/share")], "dest": at(".local"), "overwrite": true})),
        // Put into it.
        ("/api/files/move", json!({"items": [at("work/evil")], "dest": at(".local/share/labdeck")})),
        ("/api/files/copy", json!({"items": [at("work/evil")], "dest": at(".local/share/labdeck")})),
        ("/api/files/mkdir", json!({"path": at(".local/share/labdeck/a/b"), "recursive": true})),
        // Taken away with a folder that holds it.
        ("/api/files/trash", json!({"items": [at(".local")]})),
        ("/api/files/delete_permanent", json!({"items": [at(".local/share")], "confirm": true})),
        ("/api/files/rename", json!({"path": at(".local"), "new_name": "local"})),
        ("/api/files/duplicate", json!({"items": [at(".local")]})),
        ("/api/files/chmod", json!({"path": at(".local"), "mode": 0})),
    ] {
        let answer = client.post(app.url(route)).json(&body).send().await.unwrap();
        assert_eq!(answer.status(), 403, "{route} {body}");
    }
    assert_eq!(std::fs::read_to_string(h.join(".local/share/labdeck/keep.db")).unwrap(), "keep");
    assert!(!h.join(".local/share/labdeck/evil").exists());
}

#[tokio::test]
async fn two_items_of_one_name_are_not_put_on_top_of_each_other() {
    let (app, home, client) = app_with_home().await;
    let h = std::fs::canonicalize(home.path()).unwrap();
    for folder in ["a", "b", "to"] {
        std::fs::create_dir(h.join(folder)).unwrap();
    }
    std::fs::write(h.join("a/result.txt"), "from a").unwrap();
    std::fs::write(h.join("b/result.txt"), "from b").unwrap();
    for route in ["/api/files/copy", "/api/files/move"] {
        for overwrite in [false, true] {
            let body = json!({"items": [h.join("a/result.txt"), h.join("b/result.txt")], "dest": h.join("to"), "overwrite": overwrite});
            let answer = client.post(app.url(route)).json(&body).send().await.unwrap();
            assert_eq!(answer.status(), 409, "{route} overwrite={overwrite}");
            assert_eq!(answer.json::<Value>().await.unwrap()["error"], "same_name");
            assert_eq!(std::fs::read_dir(h.join("to")).unwrap().count(), 0, "nothing was begun");
        }
    }
    assert_eq!(std::fs::read_to_string(h.join("a/result.txt")).unwrap(), "from a");
    assert_eq!(std::fs::read_to_string(h.join("b/result.txt")).unwrap(), "from b");
}

#[tokio::test]
async fn a_file_with_the_longest_name_goes_to_the_trash_and_comes_back() {
    let (app, home, client) = app_with_home().await;
    let h = std::fs::canonicalize(home.path()).unwrap();
    // 255 bytes each: the most a name may have.
    for name in ["가".repeat(85), "x".repeat(255)] {
        let file = h.join(&name);
        std::fs::write(&file, "text").unwrap();
        let answer = client.post(app.url("/api/files/trash")).json(&json!({"items": [file]})).send().await.unwrap();
        assert_eq!(answer.status(), 200, "{}", answer.text().await.unwrap());
        let trashed: Value = answer.json().await.unwrap();
        assert!(!file.exists());
        let body = json!({"items": [{"id": trashed["trashed"][0]["trash_id"]}]});
        assert_eq!(client.post(app.url("/api/files/trash/restore")).json(&body).send().await.unwrap().status(), 200);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "text");
    }
}

#[tokio::test]
async fn the_trash_is_the_accounts_wherever_the_files_screen_starts() {
    let (starts, account) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (s, a) = (std::fs::canonicalize(starts.path()).unwrap(), std::fs::canonicalize(account.path()).unwrap());
    let (home, own) = (s.clone(), a.clone());
    let app = spawn_app_with(|c| {
        c.home = home;
        c.account = own;
    })
    .await;
    let client = app.login().await;
    let file = a.join("note.txt");
    std::fs::write(&file, "text").unwrap();
    // The first folder of the files screen may be one the account cannot write in, such as /.
    std::fs::set_permissions(&s, std::fs::Permissions::from_mode(0o555)).unwrap();
    let answer = client.post(app.url("/api/files/trash")).json(&json!({"items": [file]})).send().await.unwrap();
    std::fs::set_permissions(&s, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(answer.status(), 200, "{}", answer.text().await.unwrap());
    let id = answer.json::<Value>().await.unwrap()["trashed"][0]["trash_id"].as_str().unwrap().to_string();
    assert!(a.join(".local/share/Trash/files").join(&id).exists());
    let listed: Value = client.get(app.url("/api/files/trash")).send().await.unwrap().json().await.unwrap();
    assert_eq!(listed["items"][0]["id"], id.as_str());
    // The account's home is as safe as the folder the screen starts in.
    for route in ["/api/files/trash", "/api/files/delete_permanent"] {
        for folder in [&a, &s] {
            let gone = client.post(app.url(route)).json(&json!({"items": [folder], "confirm": true})).send().await.unwrap();
            assert_eq!(gone.status(), 403, "{route} {}", folder.display());
        }
    }
}

#[tokio::test]
async fn a_folder_with_too_much_for_one_zip_is_refused_and_not_cut_short() {
    let (app, home, client) = app_with_home().await;
    let many = std::fs::canonicalize(home.path()).unwrap().join("many");
    for folder in 0..6 {
        let sub = many.join(folder.to_string());
        std::fs::create_dir_all(&sub).unwrap();
        for n in 0..10_000 {
            std::fs::File::create(sub.join(n.to_string())).unwrap();
        }
    }
    let ask = |path: PathBuf| client.post(app.url("/api/files/zip-ticket")).json(&json!({"paths": [path]})).send();
    let refused = ask(many.clone()).await.unwrap();
    assert_eq!(refused.status(), 413);
    assert_eq!(refused.json::<Value>().await.unwrap()["error"], "too_many");
    assert_eq!(ask(many.join("0")).await.unwrap().status(), 200);
}

#[tokio::test]
async fn what_was_trashed_on_another_disk_is_listed_restored_and_emptied_too() {
    use std::os::unix::fs::MetadataExt;
    let (app, home, client) = app_with_home().await;
    let (Ok(disk), Ok(here)) = (tempfile::tempdir_in("/dev/shm"), std::fs::metadata(home.path())) else { return };
    if disk.path().metadata().unwrap().dev() == here.dev() {
        return;
    }
    let had = std::path::Path::new(&format!("/dev/shm/.Trash-{}", unsafe { libc::getuid() })).exists();
    let (kept, gone) = (disk.path().join("kept.txt"), disk.path().join("gone.txt"));
    for file in [&kept, &gone] {
        std::fs::write(file, "text").unwrap();
    }
    let trash = |body: Value| client.post(app.url("/api/files/trash")).json(&body).send();
    let trashed: Value = trash(json!({"items": [kept, gone]})).await.unwrap().json().await.unwrap();
    let folder = trashed["trashed"][0]["trash_dir"].as_str().unwrap().to_string();
    assert!(folder.starts_with("/dev/shm/"), "{folder}");

    let listed: Value = client.get(app.url("/api/files/trash")).send().await.unwrap().json().await.unwrap();
    let rows = listed["items"].as_array().unwrap();
    let row = rows.iter().find(|row| row["original_path"] == kept.to_str().unwrap()).expect("it is in the list");
    assert_eq!(row["trash_dir"], folder.as_str());
    let body = json!({"items": [{"id": row["id"], "trash_dir": row["trash_dir"]}]});
    assert_eq!(client.post(app.url("/api/files/trash/restore")).json(&body).send().await.unwrap().status(), 200);
    assert_eq!(std::fs::read_to_string(&kept).unwrap(), "text");

    // Emptied only where nothing but this test's file can be in it.
    if !had {
        assert_eq!(client.post(app.url("/api/files/trash/empty")).json(&json!({})).send().await.unwrap().status(), 200);
        let id = trashed["trashed"][1]["trash_id"].as_str().unwrap();
        assert!(!std::path::Path::new(&folder).join("files").join(id).exists());
        for part in ["files", "info", ""] {
            let _ = std::fs::remove_dir(std::path::Path::new(&folder).join(part));
        }
    }
}
