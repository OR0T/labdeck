use std::path::Path;

use labdeck::update::{take, ASSET};

/// A release as GitHub lists it, with its program and SHA-256 as files beside the list.
/// The program says `labdeck <says>` when asked for its version.
fn release(dir: &Path, tag: &str, says: &str, listed: Option<&str>) -> String {
    let program = dir.join(ASSET);
    std::fs::write(&program, format!("#!/bin/sh\necho 'labdeck {says}'\n")).unwrap();
    let sum = {
        use sha2::Digest;
        hex::encode(sha2::Sha256::digest(std::fs::read(&program).unwrap()))
    };
    std::fs::write(dir.join(format!("{ASSET}.sha256")), format!("{}  {ASSET}\n", listed.unwrap_or(&sum))).unwrap();
    let list = serde_json::json!({
        "tag_name": tag,
        "assets": [
            {"name": ASSET, "browser_download_url": format!("file://{}", program.display())},
            {"name": format!("{ASSET}.sha256"), "browser_download_url": format!("file://{}/{ASSET}.sha256", dir.display())},
        ],
    });
    std::fs::write(dir.join("latest.json"), list.to_string()).unwrap();
    format!("file://{}/latest.json", dir.display())
}

fn installed(dir: &Path) -> std::path::PathBuf {
    let program = dir.join("labdeck");
    std::fs::write(&program, "old").unwrap();
    program
}

#[test]
fn a_newer_release_takes_the_programs_place() {
    let (site, bin) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let from = release(site.path(), "v9.9.9", "9.9.9", None);
    let program = installed(bin.path());
    assert_eq!(take(&program, "1.0.2", None, &from).unwrap(), Some("9.9.9".to_string()));
    let out = std::process::Command::new(&program).arg("--version").output().unwrap();
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "labdeck 9.9.9");
    assert!(!bin.path().join(".labdeck.new").exists());
}

#[test]
fn a_release_that_was_put_back_is_not_taken_again_but_the_next_one_is() {
    use labdeck::update::{keep, put_back, refused};
    let (site, bin, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let from = release(site.path(), "v9.9.8", "9.9.8", None);
    let program = installed(bin.path());
    take(&program, "1.0.2", None, &from).unwrap();
    put_back(&program, state.path(), "9.9.8").unwrap();
    assert_eq!(std::fs::read_to_string(&program).unwrap(), "old");
    assert_eq!(std::fs::read_dir(bin.path()).unwrap().count(), 1, "nothing is left beside it");
    let seen = refused(state.path());
    assert_eq!(seen.as_deref(), Some("9.9.8"));
    assert_eq!(take(&program, "1.0.2", seen.as_deref(), &from).unwrap(), None);
    let from = release(site.path(), "v9.9.9", "9.9.9", None);
    assert_eq!(take(&program, "1.0.2", seen.as_deref(), &from).unwrap(), Some("9.9.9".to_string()));
    keep(&program, state.path());
    assert_eq!(refused(state.path()), None);
    assert_eq!(std::fs::read_dir(bin.path()).unwrap().count(), 1);
}

#[test]
fn the_previous_program_comes_back_even_when_nothing_can_be_noted() {
    let (site, bin) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let from = release(site.path(), "v9.9.9", "9.9.9", None);
    let program = installed(bin.path());
    take(&program, "1.0.2", None, &from).unwrap();
    labdeck::update::put_back(&program, &site.path().join("not there"), "9.9.9").unwrap();
    assert_eq!(std::fs::read_to_string(&program).unwrap(), "old");
}

#[test]
fn the_same_version_is_left_alone() {
    let (site, bin) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let from = release(site.path(), "v1.0.2", "1.0.2", None);
    let program = installed(bin.path());
    assert_eq!(take(&program, "1.0.2", None, &from).unwrap(), None);
    assert_eq!(std::fs::read_to_string(&program).unwrap(), "old");
}

#[test]
fn a_program_that_is_not_the_one_listed_is_not_taken() {
    let (site, bin) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let from = release(site.path(), "v9.9.9", "9.9.9", Some(&"0".repeat(64)));
    let program = installed(bin.path());
    assert!(take(&program, "1.0.2", None, &from).unwrap_err().contains("SHA-256"));
    assert_eq!(std::fs::read_to_string(&program).unwrap(), "old");
    assert!(!bin.path().join(".labdeck.new").exists());
}

#[test]
fn a_program_that_says_another_version_is_not_taken() {
    let (site, bin) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let from = release(site.path(), "v9.9.9", "1.0.0", None);
    let program = installed(bin.path());
    assert!(take(&program, "1.0.2", None, &from).unwrap_err().contains("not labdeck 9.9.9"));
    assert_eq!(std::fs::read_to_string(&program).unwrap(), "old");
}
