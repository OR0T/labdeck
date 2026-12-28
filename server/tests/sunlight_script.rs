use std::path::Path;
use std::process::Command;

fn script() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../scripts/sunlight.sh")
}

/// A site laid out as Sunlight's: `linux.json` beside a package whose install.sh leaves a mark
/// in the home folder. `listed` is the SHA-256 the list gives, None for the package's own.
fn site(dir: &Path, listed: Option<&str>) {
    let package = dir.join("sunlight-9.9.9-linux-x64");
    std::fs::create_dir_all(&package).unwrap();
    std::fs::write(package.join("VERSION"), "9.9.9").unwrap();
    std::fs::write(package.join("install.sh"), "#!/bin/sh\necho installed > \"$HOME/installed\"\n").unwrap();
    std::fs::set_permissions(package.join("install.sh"), std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let made = Command::new("tar").current_dir(dir).args(["-czf", "sunlight-9.9.9-linux-x64.tar.gz", "sunlight-9.9.9-linux-x64"]).status().unwrap();
    assert!(made.success());
    let summed = Command::new("sha256sum").arg(dir.join("sunlight-9.9.9-linux-x64.tar.gz")).output().unwrap();
    let own = String::from_utf8_lossy(&summed.stdout).split_whitespace().next().unwrap().to_string();
    let sha = listed.unwrap_or(&own);
    std::fs::write(dir.join("linux.json"), format!("{{\n  \"version\": \"9.9.9\",\n  \"file\": \"sunlight-9.9.9-linux-x64.tar.gz\",\n  \"sha256\": \"{sha}\"\n}}\n")).unwrap();
}

fn run(home: &Path, site: &Path) -> std::process::Output {
    Command::new(script()).env("HOME", home).env("SUNLIGHT_SITE", format!("file://{}", site.display())).output().unwrap()
}

#[test]
fn installs_the_package_the_site_lists() {
    let (home, place) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    site(place.path(), None);
    let out = run(home.path(), place.path());
    assert!(out.status.success(), "{out:?}");
    assert_eq!(std::fs::read_to_string(home.path().join("installed")).unwrap(), "installed\n");
}

#[test]
fn installs_nothing_when_the_download_is_not_the_one_listed() {
    let (home, place) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    site(place.path(), Some(&"0".repeat(64)));
    let out = run(home.path(), place.path());
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("SHA-256"), "{out:?}");
    assert!(!home.path().join("installed").exists());
}

#[test]
fn an_installed_sunlight_updates_itself() {
    let (home, place) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    site(place.path(), None);
    let command = home.path().join(".local/bin/sunlight");
    std::fs::create_dir_all(command.parent().unwrap()).unwrap();
    std::fs::write(&command, "#!/bin/sh\necho \"$@\" > \"$HOME/asked\"\n").unwrap();
    std::fs::set_permissions(&command, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let out = run(home.path(), place.path());
    assert!(out.status.success(), "{out:?}");
    assert_eq!(std::fs::read_to_string(home.path().join("asked")).unwrap(), "update\n");
    assert!(!home.path().join("installed").exists());
}

#[test]
fn a_source_folder_is_no_longer_taken() {
    let home = tempfile::tempdir().unwrap();
    let out = Command::new(script()).env("HOME", home.path()).arg("/some/source").output().unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("takes no arguments"), "{out:?}");
}

#[test]
fn a_list_that_names_no_package_is_told() {
    let (home, place) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    std::fs::write(place.path().join("linux.json"), "{\"version\": \"9.9.9\"}\n").unwrap();
    let out = run(home.path(), place.path());
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("does not name a package"), "{out:?}");
}
