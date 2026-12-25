mod common;

use std::ffi::CString;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::os::unix::net::UnixListener;
use std::path::Path;
use std::time::Duration;

use common::{spawn_app_with, TestApp};
use serde_json::{json, Value};

fn encode(s: &str) -> String {
    s.bytes().map(|b| format!("%{b:02X}")).collect()
}

fn encode_path(path: &Path) -> String {
    encode(path.to_str().unwrap())
}

async fn app_with_home() -> (TestApp, tempfile::TempDir, reqwest::Client) {
    let home = tempfile::tempdir_in("/tmp").unwrap();
    let home_path = std::fs::canonicalize(home.path()).unwrap();
    let app = spawn_app_with(|c| (c.home, c.account) = (home_path.clone(), home_path)).await;
    let client = app.login().await;
    (app, home, client)
}

fn make_fifo(path: &Path) {
    let c = CString::new(path.as_os_str().as_bytes()).unwrap();
    let rc = unsafe { libc::mkfifo(c.as_ptr(), 0o600) };
    assert_eq!(rc, 0, "mkfifo failed: {}", std::io::Error::last_os_error());
}

// ---------------------------------------------------------------------------
// 1. Delete for good & empty trash
// ---------------------------------------------------------------------------

#[tokio::test]
async fn empty_trash_refuses_symlinked_trash_dir_and_files_subdir() {
    let (app, home, client) = app_with_home().await;
    let h = std::fs::canonicalize(home.path()).unwrap();

    // Real folder with precious data outside trash
    let precious = h.join("precious_data");
    std::fs::create_dir_all(&precious).unwrap();
    let keep = precious.join("thesis.tex");
    std::fs::write(&keep, "do not delete").unwrap();

    // Case A: ~/.local/share/Trash itself is a symlink to a folder containing files/
    let fake_trash_target = h.join("fake_trash_target");
    std::fs::create_dir_all(fake_trash_target.join("files")).unwrap();
    std::fs::create_dir_all(fake_trash_target.join("info")).unwrap();
    std::fs::write(fake_trash_target.join("files/important.txt"), "keep me").unwrap();

    std::fs::create_dir_all(h.join(".local/share")).unwrap();
    let trash_link = h.join(".local/share/Trash");
    std::os::unix::fs::symlink(&fake_trash_target, &trash_link).unwrap();

    let resp = client.post(app.url("/api/files/trash/empty")).json(&json!({})).send().await.unwrap();
    assert!(!resp.status().is_success(), "empty_trash must refuse symlinked Trash dir, got {}", resp.status());
    assert!(
        fake_trash_target.join("files/important.txt").exists(),
        "empty_trash wiped target of symlinked Trash dir!"
    );
    std::fs::remove_file(&trash_link).unwrap();

    // Case B: ~/.local/share/Trash/files is a symlink pointing to `precious_data`
    std::fs::create_dir_all(trash_link.join("info")).unwrap();
    std::os::unix::fs::symlink(&precious, trash_link.join("files")).unwrap();

    let resp = client.post(app.url("/api/files/trash/empty")).json(&json!({})).send().await.unwrap();
    assert!(!resp.status().is_success(), "empty_trash must refuse symlinked Trash/files, got {}", resp.status());
    assert!(keep.exists(), "empty_trash wiped precious_data through symlinked Trash/files!");
    std::fs::remove_file(trash_link.join("files")).unwrap();

    // Case C: Real trash containing a symlink inside files/ pointing to precious_data:
    // emptying trash must remove ONLY the symlink and leave precious_data intact.
    std::fs::create_dir_all(trash_link.join("files")).unwrap();
    std::os::unix::fs::symlink(&precious, trash_link.join("files/link_to_precious")).unwrap();
    std::fs::write(
        trash_link.join("info/link_to_precious.trashinfo"),
        format!("[Trash Info]\nPath={}\nDeletionDate=2026-12-22T12:00:00\n", h.join("link").display()),
    )
    .unwrap();

    let resp = client.post(app.url("/api/files/trash/empty")).json(&json!({})).send().await.unwrap();
    assert_eq!(resp.status(), 200);
    assert!(std::fs::symlink_metadata(trash_link.join("files/link_to_precious")).is_err());
    assert_eq!(std::fs::read_to_string(&keep).unwrap(), "do not delete");
}

#[tokio::test]
async fn empty_trash_preserves_trashinfo_when_file_removal_fails() {
    let (app, home, client) = app_with_home().await;
    let h = std::fs::canonicalize(home.path()).unwrap();
    let files_dir = h.join(".local/share/Trash/files");
    let info_dir = h.join(".local/share/Trash/info");
    std::fs::create_dir_all(&files_dir).unwrap();
    std::fs::create_dir_all(&info_dir).unwrap();

    // Put a read-only directory containing a file in trash so unprivileged remove_dir_all fails
    // unless handled, or if it fails, info must not be silently dropped while data remains.
    let locked = files_dir.join("locked_dir");
    std::fs::create_dir(&locked).unwrap();
    std::fs::write(locked.join("child.txt"), "still here").unwrap();
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o500)).unwrap();
    let info_file = info_dir.join("locked_dir.trashinfo");
    std::fs::write(
        &info_file,
        format!("[Trash Info]\nPath={}\nDeletionDate=2026-12-22T12:00:00\n", h.join("locked_dir").display()),
    )
    .unwrap();

    let _resp = client.post(app.url("/api/files/trash/empty")).json(&json!({})).send().await.unwrap();

    // Restore perms for cleanup inspection
    if locked.exists() {
        let _ = std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o700));
    }
    // Invariant: NEVER leave orphaned data in files/ whose .trashinfo was already deleted!
    if locked.exists() {
        assert!(
            info_file.exists(),
            "empty_trash deleted .trashinfo even though files/locked_dir was NOT removed!"
        );
    }
}

#[tokio::test]
async fn restore_trash_rejects_hostile_trashinfo_paths_and_arbitrary_trash_dir() {
    let (app, home, client) = app_with_home().await;
    let h = std::fs::canonicalize(home.path()).unwrap();
    let files_dir = h.join(".local/share/Trash/files");
    let info_dir = h.join(".local/share/Trash/info");
    std::fs::create_dir_all(&files_dir).unwrap();
    std::fs::create_dir_all(&info_dir).unwrap();

    // 1. Path with `..` traversal (use a nested sandbox so h.parent() is a private temp dir)
    let sandbox_dir = h.join("sandbox_sub");
    std::fs::create_dir(&sandbox_dir).unwrap();
    std::fs::write(files_dir.join("dotdot"), "payload").unwrap();
    std::fs::write(
        info_dir.join("dotdot.trashinfo"),
        format!(
            "[Trash Info]\nPath={}/sub/../../escaped_dotdot.txt\nDeletionDate=2026-12-22T12:00:00\n",
            sandbox_dir.display()
        ),
    )
    .unwrap();
    let r = client
        .post(app.url("/api/files/trash/restore"))
        .json(&json!({"items": [{"id": "dotdot"}]}))
        .send()
        .await
        .unwrap();
    assert!(!r.status().is_success(), "must reject .. in .trashinfo Path, got {}", r.status());
    assert!(!h.join("escaped_dotdot.txt").exists());

    // 2. Relative traversal in home trash (`../../escaped2.txt`)
    std::fs::write(files_dir.join("rel_esc"), "payload").unwrap();
    std::fs::write(
        info_dir.join("rel_esc.trashinfo"),
        "[Trash Info]\nPath=../../escaped2.txt\nDeletionDate=2026-12-22T12:00:00\n",
    )
    .unwrap();
    let r = client
        .post(app.url("/api/files/trash/restore"))
        .json(&json!({"items": [{"id": "rel_esc"}]}))
        .send()
        .await
        .unwrap();
    assert!(!r.status().is_success(), "must reject relative .. in .trashinfo Path, got {}", r.status());

    // 3. Other user's file / root-owned directory (e.g., /tmp/labdeck_hostile_restore_test)
    let tmp_victim = format!("/tmp/labdeck-hostile-restore-{}", std::process::id());
    let _ = std::fs::remove_file(&tmp_victim);
    std::fs::write(files_dir.join("other_user"), "payload").unwrap();
    std::fs::write(
        info_dir.join("other_user.trashinfo"),
        format!("[Trash Info]\nPath={tmp_victim}\nDeletionDate=2026-12-22T12:00:00\n"),
    )
    .unwrap();
    let r = client
        .post(app.url("/api/files/trash/restore"))
        .json(&json!({"items": [{"id": "other_user"}]}))
        .send()
        .await
        .unwrap();
    let created = Path::new(&tmp_victim).exists();
    let _ = std::fs::remove_file(&tmp_victim);
    assert!(
        !r.status().is_success() && !created,
        "must reject restoring to root-owned /tmp or other user's dir, got {} (created={created})",
        r.status()
    );

    // 4. Hostile absolute path targeting /etc/hosts (other user's file)
    std::fs::write(files_dir.join("etc_hosts"), "payload").unwrap();
    std::fs::write(
        info_dir.join("etc_hosts.trashinfo"),
        "[Trash Info]\nPath=/etc/hosts\nDeletionDate=2026-12-22T12:00:00\n",
    )
    .unwrap();
    let r = client
        .post(app.url("/api/files/trash/restore"))
        .json(&json!({"items": [{"id": "etc_hosts"}], "overwrite": true}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 403, "must reject restoring over other user's file /etc/hosts, got {}", r.status());

    // 5. Arbitrary client-supplied `trash_dir` outside real trash folders
    let fake_trash = h.join("not_a_trash");
    std::fs::create_dir_all(fake_trash.join("files")).unwrap();
    std::fs::create_dir_all(fake_trash.join("info")).unwrap();
    std::fs::write(fake_trash.join("files/x"), "evil").unwrap();
    std::fs::write(
        fake_trash.join("info/x.trashinfo"),
        format!("[Trash Info]\nPath={}/restored_from_fake.txt\nDeletionDate=2026-12-22T12:00:00\n", h.display()),
    )
    .unwrap();
    let r = client
        .post(app.url("/api/files/trash/restore"))
        .json(&json!({"items": [{"id": "x", "trash_dir": fake_trash}]}))
        .send()
        .await
        .unwrap();
    assert!(!r.status().is_success(), "must reject arbitrary trash_dir, got {}", r.status());
    assert!(!h.join("restored_from_fake.txt").exists());
}

// ---------------------------------------------------------------------------
// 2. Races between check and act (concurrent rename/move/edit)
// ---------------------------------------------------------------------------

#[tokio::test]
async fn concurrent_renames_to_same_dest_never_silently_overwrite() {
    let (app, home, client) = app_with_home().await;
    let work = std::fs::canonicalize(home.path()).unwrap().join("race");
    std::fs::create_dir(&work).unwrap();

    for round in 0..25 {
        let a = work.join(format!("a_{round}.txt"));
        let b = work.join(format!("b_{round}.txt"));
        let dst = work.join(format!("target_{round}.txt"));
        std::fs::write(&a, "from_a").unwrap();
        std::fs::write(&b, "from_b").unwrap();

        let c1 = client.clone();
        let c2 = client.clone();
        let u = app.url("/api/files/rename");
        let u2 = u.clone();
        let a_s = a.to_string_lossy().into_owned();
        let b_s = b.to_string_lossy().into_owned();
        let dst_name = format!("target_{round}.txt");
        let dst_name2 = dst_name.clone();

        let (r1, r2) = tokio::join!(
            c1.post(&u).json(&json!({"path": a_s, "new_name": dst_name, "overwrite": false})).send(),
            c2.post(&u2).json(&json!({"path": b_s, "new_name": dst_name2, "overwrite": false})).send(),
        );
        let s1 = r1.unwrap().status();
        let s2 = r2.unwrap().status();
        assert!(
            (s1 == 200 && s2 == 409) || (s1 == 409 && s2 == 200),
            "round {round}: exactly one rename must win and the other get 409, got ({s1}, {s2})"
        );
        assert!(dst.exists());
        // The loser MUST still exist intact!
        assert!(
            a.exists() ^ b.exists(),
            "round {round}: losing source file was lost! a.exists()={}, b.exists()={}",
            a.exists(),
            b.exists()
        );
    }
}

// ---------------------------------------------------------------------------
// 3. Cross-FS move & copy: special files (FIFO/socket), perms, times, hardlinks, sparse
// ---------------------------------------------------------------------------

#[tokio::test]
async fn fifo_never_hangs_content_copy_or_zip_and_cross_fs_move_preserves_source_on_special_file() {
    let (app, home, client) = app_with_home().await;
    let h = std::fs::canonicalize(home.path()).unwrap();
    let fifo = h.join("pipe.fifo");
    make_fifo(&fifo);

    // 1. GET /api/files/content on a FIFO must fail promptly (never hang!)
    let content_res = tokio::time::timeout(
        Duration::from_secs(2),
        client.get(app.url(&format!("/api/files/content?path={}", encode_path(&fifo)))).send(),
    )
    .await
    .expect("GET /api/files/content hung on FIFO!")
    .unwrap();
    assert_eq!(content_res.status(), 400);

    // 2. Folder containing a FIFO + socket: cross-FS move (/tmp -> /dev/shm) must FAIL
    // instead of silently dropping the FIFO/socket and deleting the source!
    let src_dir = h.join("with_special");
    std::fs::create_dir(&src_dir).unwrap();
    std::fs::write(src_dir.join("normal.txt"), "hello").unwrap();
    make_fifo(&src_dir.join("my.fifo"));
    let _sock = UnixListener::bind(src_dir.join("my.sock")).unwrap();

    let shm_dest = tempfile::tempdir_in("/dev/shm").unwrap();
    assert_ne!(
        std::fs::metadata(&src_dir).unwrap().dev(),
        std::fs::metadata(shm_dest.path()).unwrap().dev(),
        "test requires /tmp and /dev/shm to be different filesystems"
    );

    let move_res = tokio::time::timeout(
        Duration::from_secs(3),
        client
            .post(app.url("/api/files/move"))
            .json(&json!({"items": [src_dir], "dest": shm_dest.path()}))
            .send(),
    )
    .await
    .expect("cross-FS move hung on FIFO!")
    .unwrap();
    assert!(
        !move_res.status().is_success(),
        "cross-FS move must not silently drop FIFO/socket and succeed, got {}",
        move_res.status()
    );
    assert!(src_dir.join("my.fifo").exists(), "source FIFO was destroyed!");
    assert!(src_dir.join("normal.txt").exists(), "source dir was deleted after special-file error!");

    // 3. Zip on a folder with a FIFO must complete promptly without hanging
    let tick = client
        .post(app.url("/api/files/zip-ticket"))
        .json(&json!({"paths": [src_dir]}))
        .send()
        .await
        .unwrap()
        .json::<Value>()
        .await
        .unwrap()["ticket"]
        .as_str()
        .unwrap()
        .to_string();
    let zip_res = tokio::time::timeout(
        Duration::from_secs(3),
        client.get(app.url(&format!("/api/files/zip?ticket={tick}"))).send(),
    )
    .await
    .expect("zip hung on FIFO!")
    .unwrap();
    assert_eq!(zip_res.status(), 200);
    let _ = tokio::time::timeout(Duration::from_secs(3), zip_res.bytes())
        .await
        .expect("zip body hung on FIFO!")
        .unwrap();
}

#[tokio::test]
async fn cross_fs_copy_and_move_keep_times_perms_hardlinks_and_sparseness() {
    let (app, home, client) = app_with_home().await;
    let h = std::fs::canonicalize(home.path()).unwrap();
    let src_dir = h.join("dataset");
    std::fs::create_dir(&src_dir).unwrap();

    // File with custom permissions and historical mtime
    let script = src_dir.join("run.sh");
    std::fs::write(&script, "#!/bin/sh\necho hi\n").unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o750)).unwrap();
    let old_mtime: i64 = 1_700_000_123;
    let times = [
        libc::timespec { tv_sec: old_mtime, tv_nsec: 0 },
        libc::timespec { tv_sec: old_mtime, tv_nsec: 456_000_000 },
    ];
    let c_script = CString::new(script.as_os_str().as_bytes()).unwrap();
    assert_eq!(unsafe { libc::utimensat(libc::AT_FDCWD, c_script.as_ptr(), times.as_ptr(), 0) }, 0);

    // Hard link pair inside directory
    let hl1 = src_dir.join("link_a.bin");
    let hl2 = src_dir.join("link_b.bin");
    std::fs::write(&hl1, "shared inode data").unwrap();
    std::fs::hard_link(&hl1, &hl2).unwrap();

    // Sparse file: 8 MiB logical size with only 4 KiB written at the end
    let sparse = src_dir.join("sparse.bin");
    {
        use std::io::{Seek, SeekFrom, Write};
        let mut f = std::fs::File::create(&sparse).unwrap();
        f.seek(SeekFrom::Start(8 * 1024 * 1024 - 4096)).unwrap();
        f.write_all(&[0xAB; 4096]).unwrap();
        f.sync_all().unwrap();
    }
    let orig_sparse_blocks = std::fs::metadata(&sparse).unwrap().blocks();
    assert!(orig_sparse_blocks * 512 < 1024 * 1024, "test setup sparse file should be sparse");

    // Cross-FS copy to /dev/shm
    let shm_dest = tempfile::tempdir_in("/dev/shm").unwrap();
    let resp = client
        .post(app.url("/api/files/copy"))
        .json(&json!({"items": [src_dir], "dest": shm_dest.path()}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);

    let copied = shm_dest.path().join("dataset");
    let copied_script = copied.join("run.sh");
    let meta = std::fs::metadata(&copied_script).unwrap();
    assert_eq!(meta.mode() & 0o777, 0o750, "permissions not preserved");
    assert_eq!(meta.mtime(), old_mtime, "mtime seconds not preserved across copy");

    // Hard links preserved (same inode!)
    let m1 = std::fs::metadata(copied.join("link_a.bin")).unwrap();
    let m2 = std::fs::metadata(copied.join("link_b.bin")).unwrap();
    assert_eq!(m1.ino(), m2.ino(), "hard links were broken into separate inodes on copy");
    assert_eq!(m1.nlink(), 2);

    // Sparseness preserved
    let copied_sparse = copied.join("sparse.bin");
    let smeta = std::fs::metadata(&copied_sparse).unwrap();
    assert_eq!(smeta.len(), 8 * 1024 * 1024);
    assert!(
        smeta.blocks() * 512 < 1024 * 1024,
        "sparse file was expanded on copy: allocated {} bytes for 8 MiB sparse file",
        smeta.blocks() * 512
    );
}

// ---------------------------------------------------------------------------
// 4. Protected paths: .., //, symlinked home, bind mounts, /proc/self/root
// ---------------------------------------------------------------------------

#[tokio::test]
async fn protected_paths_block_dotdot_mkdir_symlinked_home_and_proc_self_root() {
    let base = tempfile::tempdir_in("/tmp").unwrap();
    let real_home = base.path().join("real_home");
    std::fs::create_dir(&real_home).unwrap();
    let sym_home = base.path().join("sym_home");
    std::os::unix::fs::symlink(&real_home, &sym_home).unwrap();

    let sym_home_cfg = sym_home.clone();
    let app = spawn_app_with(|c| (c.home, c.account) = (sym_home_cfg.clone(), sym_home_cfg)).await;
    let client = app.login().await;
    let state_dir = std::fs::canonicalize(app.state_dir.path()).unwrap();

    // 1. mkdir(recursive: true) with nonexistent/../<state_dir>/evil must be BLOCKED!
    let traversal = format!(
        "{}/nonexistent/../../../..{}/pwn_dir",
        real_home.display(),
        state_dir.display()
    );
    let r = client
        .post(app.url("/api/files/mkdir"))
        .json(&json!({"path": traversal, "recursive": true}))
        .send()
        .await
        .unwrap();
    assert!(
        r.status() == 403 || r.status() == 400,
        "mkdir recursive bypassed state_dir protection via ..! status={}",
        r.status()
    );
    assert!(!state_dir.join("pwn_dir").exists(), "mkdir recursive created dir inside state_dir!");

    // 2. upload(mkdirs=1) with nonexistent/../<state_dir>/pwn.txt must be BLOCKED!
    let up_trav = format!(
        "{}/nonexistent2/../../../..{}/pwn.txt",
        real_home.display(),
        state_dir.display()
    );
    let r = client
        .put(app.url(&format!("/api/files/content?path={}&mkdirs=1", encode(&up_trav))))
        .body("owned")
        .send()
        .await
        .unwrap();
    assert!(
        r.status() == 403 || r.status() == 400,
        "upload mkdirs bypassed state_dir protection via ..! status={}",
        r.status()
    );
    assert!(!state_dir.join("pwn.txt").exists(), "upload mkdirs wrote inside state_dir!");

    // 3. Symlinked home itself MUST NOT be deletable or renamable!
    let r = client
        .post(app.url("/api/files/delete_permanent"))
        .json(&json!({"items": [sym_home], "confirm": true}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 403, "delete_permanent deleted symlinked home! status={}", r.status());
    assert!(std::fs::symlink_metadata(&sym_home).is_ok());

    let r = client
        .post(app.url("/api/files/rename"))
        .json(&json!({"path": sym_home, "new_name": "renamed_home"}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 403, "rename moved symlinked home! status={}", r.status());

    // 4. /proc/self/root spelling of root and home must be BLOCKED!
    let proc_root_home = format!("/proc/self/root{}", real_home.display());
    for target in ["/proc/self/root", proc_root_home.as_str(), "//"] {
        let r = client
            .post(app.url("/api/files/delete_permanent"))
            .json(&json!({"items": [target], "confirm": true}))
            .send()
            .await
            .unwrap();
        assert!(
            r.status() == 403 || r.status() == 400,
            "delete_permanent on {target} gave {}",
            r.status()
        );
    }
}

// ---------------------------------------------------------------------------
// 5. Replace: non-empty folder never silently replaced on copy/move; NFC/NFD & case rename
// ---------------------------------------------------------------------------

#[tokio::test]
async fn copy_overwrite_never_destroys_nonempty_folder() {
    let (app, home, client) = app_with_home().await;
    let h = std::fs::canonicalize(home.path()).unwrap();
    let src_folder = h.join("src/proj");
    let dst_root = h.join("dst");
    let dst_folder = dst_root.join("proj");
    std::fs::create_dir_all(&src_folder).unwrap();
    std::fs::create_dir_all(&dst_folder).unwrap();
    std::fs::write(src_folder.join("new.txt"), "new").unwrap();
    std::fs::write(dst_folder.join("existing_work.txt"), "do not wipe").unwrap();

    let r = client
        .post(app.url("/api/files/copy"))
        .json(&json!({"items": [src_folder], "dest": dst_root, "overwrite": true}))
        .send()
        .await
        .unwrap();
    assert_eq!(
        r.status(),
        409,
        "copy with overwrite=true must refuse wiping an existing non-empty folder, got {}",
        r.status()
    );
    assert_eq!(
        std::fs::read_to_string(dst_folder.join("existing_work.txt")).unwrap(),
        "do not wipe"
    );
}

// ---------------------------------------------------------------------------
// 6. Undo: refuses when target changed since, never overwrites
// ---------------------------------------------------------------------------

#[tokio::test]
async fn undo_refuses_when_target_changed_since() {
    let (app, home, client) = app_with_home().await;
    let h = std::fs::canonicalize(home.path()).unwrap();

    // Rename a.txt -> b.txt and get stamp
    let a = h.join("a.txt");
    let b = h.join("b.txt");
    std::fs::write(&a, "original").unwrap();
    let ren: Value = client
        .post(app.url("/api/files/rename"))
        .json(&json!({"path": a, "new_name": "b.txt"}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let stamp = ren["stamp"].as_str().expect("rename response must include `stamp` for safe undo");

    // Modify b.txt on disk after rename
    std::fs::write(&b, "modified by researcher").unwrap();

    // Undo rename with expected_stamp MUST fail with 409 changed!
    let undo_resp = client
        .post(app.url("/api/files/rename"))
        .json(&json!({"path": b, "new_name": "a.txt", "overwrite": false, "expected_stamp": stamp}))
        .send()
        .await
        .unwrap();
    assert_eq!(undo_resp.status(), 409);
    assert_eq!(undo_resp.json::<Value>().await.unwrap()["error"], "changed");
    assert!(b.exists() && !a.exists());

    // Move b.txt -> sub/b.txt and get stamp
    let sub = h.join("sub");
    std::fs::create_dir(&sub).unwrap();
    let mv: Value = client
        .post(app.url("/api/files/move"))
        .json(&json!({"items": [b], "dest": sub}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let mv_stamp = mv["moved"][0]["stamp"].as_str().expect("move response must include `stamp`");

    // Modify sub/b.txt
    let moved_b = sub.join("b.txt");
    std::fs::write(&moved_b, "edited after move").unwrap();

    // Undo move with expected_stamps MUST fail with 409 changed!
    let undo_mv = client
        .post(app.url("/api/files/move"))
        .json(&json!({
            "items": [moved_b],
            "dest": h,
            "overwrite": false,
            "expected_stamps": [mv_stamp]
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(undo_mv.status(), 409);
    assert_eq!(undo_mv.json::<Value>().await.unwrap()["error"], "changed");
    assert!(moved_b.exists() && !b.exists());
}

// ---------------------------------------------------------------------------
// 7. Text editing: CP949, CRLF, BOM, no final newline, binary after 8 KiB, symlink save
// ---------------------------------------------------------------------------

#[tokio::test]
async fn text_editing_preserves_cp949_crlf_bom_no_newline_rejects_binary_and_symlink() {
    let (app, home, client) = app_with_home().await;
    let h = std::fs::canonicalize(home.path()).unwrap();

    // 1. CP949 file (including extended Hangul 0x81 0x41 = '갂' and CRLF and no final newline)
    // "가갂\r\n나" in CP949: [0xB0, 0xA1, 0x81, 0x41, 0x0D, 0x0A, 0xB3, 0xAA]
    let cp949_bytes: Vec<u8> = vec![0xB0, 0xA1, 0x81, 0x41, 0x0D, 0x0A, 0xB3, 0xAA];
    let cp949_file = h.join("korean_cp949.txt");
    std::fs::write(&cp949_file, &cp949_bytes).unwrap();

    let get = client
        .get(app.url(&format!("/api/files/content?path={}&decode=1", encode_path(&cp949_file))))
        .send()
        .await
        .unwrap();
    assert_eq!(get.status(), 200);
    assert_eq!(
        get.headers().get("x-labdeck-encoding").and_then(|v| v.to_str().ok()),
        Some("cp949"),
        "CP949 file must be detected as cp949"
    );
    assert_eq!(
        get.headers().get("x-labdeck-eol").and_then(|v| v.to_str().ok()),
        Some("crlf"),
        "CRLF must be reported"
    );
    let etag = get.headers()["etag"].to_str().unwrap().to_string();
    let decoded = get.text().await.unwrap();
    assert_eq!(decoded, "가갂\n나");

    // Save edited UTF-8 text back with encoding=cp949&eol=crlf&edit=1 -> disk must have CP949 + CRLF + no final newline
    let save = client
        .put(app.url(&format!(
            "/api/files/content?path={}&overwrite=1&if_match={}&encoding=cp949&eol=crlf&edit=1",
            encode_path(&cp949_file),
            encode(&etag)
        )))
        .body("가갂\n다")
        .send()
        .await
        .unwrap();
    assert_eq!(save.status(), 201);
    let expected_cp949: Vec<u8> = vec![0xB0, 0xA1, 0x81, 0x41, 0x0D, 0x0A, 0xB4, 0xD9];
    assert_eq!(std::fs::read(&cp949_file).unwrap(), expected_cp949);

    // 2. UTF-8 with BOM + CRLF + no final newline
    let bom_file = h.join("bom_crlf.txt");
    let mut bom_bytes = vec![0xEF, 0xBB, 0xBF];
    bom_bytes.extend_from_slice(b"line1\r\nline2");
    std::fs::write(&bom_file, &bom_bytes).unwrap();

    let get_bom = client
        .get(app.url(&format!("/api/files/content?path={}&decode=1", encode_path(&bom_file))))
        .send()
        .await
        .unwrap();
    assert_eq!(get_bom.headers().get("x-labdeck-bom").and_then(|v| v.to_str().ok()), Some("1"));
    assert_eq!(get_bom.headers().get("x-labdeck-eol").and_then(|v| v.to_str().ok()), Some("crlf"));
    let bom_etag = get_bom.headers()["etag"].to_str().unwrap().to_string();
    assert_eq!(get_bom.text().await.unwrap(), "line1\nline2");

    let save_bom = client
        .put(app.url(&format!(
            "/api/files/content?path={}&overwrite=1&if_match={}&bom=1&eol=crlf&edit=1",
            encode_path(&bom_file),
            encode(&bom_etag)
        )))
        .body("line1\nline3")
        .send()
        .await
        .unwrap();
    assert_eq!(save_bom.status(), 201);
    assert_eq!(std::fs::read(&bom_file).unwrap(), b"\xEF\xBB\xBFline1\r\nline3");

    // 3. Binary file with NUL bytes AFTER the 8 KiB head must be served as binary (octet-stream)
    let sneaky_bin = h.join("sneaky.log");
    let mut data = vec![b'A'; 16 * 1024];
    data.extend_from_slice(&[0u8, 0xFF, 0x00, 0xFE]);
    std::fs::write(&sneaky_bin, &data).unwrap();
    let bin_get = client
        .get(app.url(&format!("/api/files/content?path={}", encode_path(&sneaky_bin))))
        .send()
        .await
        .unwrap();
    assert_eq!(
        bin_get.headers()["content-type"],
        "application/octet-stream",
        "binary file with NUL after 8 KiB must NOT be treated as text!"
    );

    // 4. Saving an edit through a symlink must be refused with 400 symlink (never corrupt target or destroy symlink!)
    let real_txt = h.join("real.txt");
    let link_txt = h.join("link.txt");
    std::fs::write(&real_txt, "keep target").unwrap();
    std::os::unix::fs::symlink(&real_txt, &link_txt).unwrap();

    let get_sym = client
        .get(app.url(&format!("/api/files/content?path={}", encode_path(&link_txt))))
        .send()
        .await
        .unwrap();
    assert_eq!(
        get_sym.headers().get("x-labdeck-symlink").and_then(|v| v.to_str().ok()),
        Some("1"),
        "GET on symlink must advertise x-labdeck-symlink: 1"
    );
    let sym_etag = get_sym.headers()["etag"].to_str().unwrap().to_string();

    let edit_sym = client
        .put(app.url(&format!(
            "/api/files/content?path={}&overwrite=1&if_match={}&edit=1",
            encode_path(&link_txt),
            encode(&sym_etag)
        )))
        .body("clobber")
        .send()
        .await
        .unwrap();
    assert_eq!(edit_sym.status(), 400);
    assert_eq!(edit_sym.json::<Value>().await.unwrap()["error"], "symlink");
    assert!(std::fs::symlink_metadata(&link_txt).unwrap().file_type().is_symlink());
    assert_eq!(std::fs::read_to_string(&real_txt).unwrap(), "keep target");
}

// ---------------------------------------------------------------------------
// 8. Resource bounds & cancellation when client goes away
// ---------------------------------------------------------------------------

#[tokio::test]
async fn zip_ticket_does_not_follow_top_level_symlink() {
    let (app, home, client) = app_with_home().await;
    let h = std::fs::canonicalize(home.path()).unwrap();
    let real = h.join("secret_dir");
    std::fs::create_dir(&real).unwrap();
    std::fs::write(real.join("secret.txt"), "top secret").unwrap();
    let link = h.join("link_to_secret");
    std::os::unix::fs::symlink(&real, &link).unwrap();

    let r = client
        .post(app.url("/api/files/zip-ticket"))
        .json(&json!({"paths": [link]}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    let ticket = r.json::<Value>().await.unwrap()["ticket"].as_str().unwrap().to_string();
    let bytes = client
        .get(app.url(&format!("/api/files/zip?ticket={ticket}")))
        .send()
        .await
        .unwrap()
        .bytes()
        .await
        .unwrap();
    // Should NOT contain secret.txt by following the top-level symlink!
    let text = String::from_utf8_lossy(&bytes);
    assert!(!text.contains("top secret"), "zip followed top-level symlink into target directory!");
}

#[tokio::test]
async fn cross_fs_move_succeeds_and_removes_source_only_after_synced_copy() {
    let (app, home, client) = app_with_home().await;
    let h = std::fs::canonicalize(home.path()).unwrap();
    let src_dir = h.join("move_me");
    std::fs::create_dir(&src_dir).unwrap();
    let f = src_dir.join("data.txt");
    std::fs::write(&f, "cross-fs payload").unwrap();
    std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o740)).unwrap();

    let shm_dest = tempfile::tempdir_in("/dev/shm").unwrap();
    let r = client
        .post(app.url("/api/files/move"))
        .json(&json!({"items": [src_dir], "dest": shm_dest.path()}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    assert!(!src_dir.exists(), "source must be removed after complete cross-FS move");
    let moved_f = shm_dest.path().join("move_me/data.txt");
    assert_eq!(std::fs::read_to_string(&moved_f).unwrap(), "cross-fs payload");
    assert_eq!(std::fs::metadata(&moved_f).unwrap().mode() & 0o777, 0o740);
}

#[tokio::test]
async fn case_only_and_nfc_nfd_renames_and_trash_undo_stamp_work() {
    let (app, home, client) = app_with_home().await;
    let h = std::fs::canonicalize(home.path()).unwrap();

    // Case-only rename
    let upper = h.join("Readme.md");
    std::fs::write(&upper, "hi").unwrap();
    let r = client
        .post(app.url("/api/files/rename"))
        .json(&json!({"path": upper, "new_name": "readme.md"}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    assert!(h.join("readme.md").exists());

    // NFD -> NFC rename
    let nfd = h.join("\u{1100}\u{1161}.txt");
    std::fs::write(&nfd, "korean").unwrap();
    let r = client
        .post(app.url("/api/files/rename"))
        .json(&json!({"path": nfd, "new_name": "가.txt"}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    assert!(h.join("가.txt").exists());
    assert!(!nfd.exists());

    // Trash undo with expected_stamp refuses if trashed item changed
    let doc = h.join("doc.txt");
    std::fs::write(&doc, "v1").unwrap();
    let tr: Value = client
        .post(app.url("/api/files/trash"))
        .json(&json!({"items": [doc]}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let id = tr["trashed"][0]["trash_id"].as_str().unwrap().to_string();
    let stamp = tr["trashed"][0]["stamp"].as_str().unwrap().to_string();
    // Mutate item inside trash
    std::fs::write(h.join(".local/share/Trash/files").join(&id), "tampered").unwrap();
    let restore = client
        .post(app.url("/api/files/trash/restore"))
        .json(&json!({"items": [{"id": id, "expected_stamp": stamp}]}))
        .send()
        .await
        .unwrap();
    assert_eq!(restore.status(), 409);
    assert_eq!(restore.json::<Value>().await.unwrap()["error"], "changed");
    assert!(!doc.exists());
}

#[tokio::test]
async fn concurrent_if_match_saves_allow_only_one_winner() {
    let (app, home, client) = app_with_home().await;
    let h = std::fs::canonicalize(home.path()).unwrap();
    let f = h.join("shared.txt");
    std::fs::write(&f, "initial").unwrap();
    let get = client
        .get(app.url(&format!("/api/files/content?path={}", encode_path(&f))))
        .send()
        .await
        .unwrap();
    let etag = get.headers()["etag"].to_str().unwrap().to_string();

    let url = app.url(&format!(
        "/api/files/content?path={}&overwrite=1&if_match={}&edit=1",
        encode_path(&f),
        encode(&etag)
    ));
    let (r1, r2) = tokio::join!(
        client.put(&url).body("writer 1").send(),
        client.put(&url).body("writer 2").send(),
    );
    let s1 = r1.unwrap().status();
    let s2 = r2.unwrap().status();
    assert!(
        (s1 == 201 && s2 == 409) || (s1 == 409 && s2 == 201),
        "exactly one concurrent if_match save must win, got ({s1}, {s2})"
    );
}

#[tokio::test]
async fn search_stops_promptly_when_client_disconnects() {
    let (app, home, client) = app_with_home().await;
    let h = std::fs::canonicalize(home.path()).unwrap();
    let big = h.join("tree");
    std::fs::create_dir(&big).unwrap();
    for i in 0..30 {
        let sub = big.join(format!("d{i:02}"));
        std::fs::create_dir(&sub).unwrap();
        for j in 0..50 {
            std::fs::write(sub.join(format!("f{j:03}.txt")), "").unwrap();
        }
    }
    // Start a no-hit search and drop the response immediately; must not hang or panic.
    let resp = client
        .get(app.url(&format!("/api/files/search?path={}&q=zzzz_no_match", encode_path(&big))))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    drop(resp);
    // Subsequent request succeeds immediately.
    let ping = client.get(app.url("/api/health")).send().await.unwrap();
    assert_eq!(ping.status(), 200);
}
