//! labdeck keeps the account's own Sunlight at the version its site lists, while Sunlight has
//! no work in progress. A stand-in plays the `sunlight` command here.

use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use labdeck::sunlight::{keep_current, Kept};

/// A home with Sunlight `version` installed. Its command notes what it was asked; `status` says
/// what `$HOME/status-says` holds, and `update` installs 2.0.4.
fn home_with(version: &str) -> tempfile::TempDir {
    let home = tempfile::tempdir().unwrap();
    let current = home.path().join(".local/opt/sunlight/current");
    std::fs::create_dir_all(&current).unwrap();
    std::fs::write(current.join("VERSION"), format!("{version}\n")).unwrap();
    let command = home.path().join(".local/bin/sunlight");
    std::fs::create_dir_all(command.parent().unwrap()).unwrap();
    let body = "#!/bin/sh\necho \"$@\" >> \"$HOME/asked\"\ncase \"$1\" in\n  status) cat \"$HOME/status-says\" 2>/dev/null ;;\n  update) echo 2.0.4 > \"$HOME/.local/opt/sunlight/current/VERSION\" ;;\nesac\n";
    std::fs::write(&command, body).unwrap();
    std::fs::set_permissions(&command, std::fs::Permissions::from_mode(0o755)).unwrap();
    home
}

/// A site whose list names `version`.
fn site_listing(version: &str) -> (tempfile::TempDir, String) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("linux.json"), format!("{{\n  \"version\": \"{version}\",\n  \"file\": \"sunlight-{version}-linux-x64.tar.gz\"\n}}\n")).unwrap();
    let url = format!("file://{}", dir.path().display());
    (dir, url)
}

fn asked(home: &Path) -> String {
    std::fs::read_to_string(home.join("asked")).unwrap_or_default()
}

#[test]
fn a_newer_sunlight_is_taken_while_nothing_is_in_progress() {
    let home = home_with("2.0.2");
    std::fs::write(home.path().join("status-says"), "Sunlight: 실행 중 · 포트 21003\n  진행 중인 작업 없음\n").unwrap();
    let (_site, url) = site_listing("2.0.4");
    assert_eq!(keep_current(home.path(), 8770, &url), Kept::Updated("2.0.4".into()));
    assert_eq!(asked(home.path()), "status\nupdate\n");
    // Its pages may still be held in labdeck's frames.
    let config = std::fs::read_to_string(home.path().join(".local/share/sunlight/config.ini")).unwrap();
    assert!(config.contains("http://localhost:8770"), "{config}");
}

#[test]
fn a_sunlight_at_work_is_left_until_later() {
    let home = home_with("2.0.2");
    std::fs::write(home.path().join("status-says"), "Sunlight: 실행 중 · 포트 21003\n  진행 중: 논문 3편 변환\n").unwrap();
    let (_site, url) = site_listing("2.0.4");
    assert_eq!(keep_current(home.path(), 8770, &url), Kept::Busy);
    assert_eq!(asked(home.path()), "status\n");
}

#[test]
fn a_current_sunlight_is_not_touched() {
    let home = home_with("2.0.4");
    let (_site, url) = site_listing("2.0.4");
    assert_eq!(keep_current(home.path(), 8770, &url), Kept::Current);
    assert_eq!(asked(home.path()), "");
}

#[test]
fn a_sunlight_the_account_does_not_own_is_left_to_its_administrator() {
    let home = tempfile::tempdir().unwrap();
    let (_site, url) = site_listing("2.0.4");
    assert_eq!(keep_current(home.path(), 8770, &url), Kept::NotHere);
}

#[test]
fn a_site_that_cannot_be_read_changes_nothing() {
    let home = home_with("2.0.2");
    let missing = format!("file://{}/nowhere", home.path().display());
    assert!(matches!(keep_current(home.path(), 8770, &missing), Kept::Failed(_)));
    assert_eq!(asked(home.path()), "");
}
