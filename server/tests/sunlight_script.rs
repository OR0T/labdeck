use std::path::Path;
use std::process::Command;

fn script() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../scripts/sunlight.sh")
}

/// A folder that looks like a Sunlight source but cannot be built.
fn source(dir: &Path, with_fonts: bool) {
    std::fs::write(dir.join("Cargo.toml"), "[package]\nname = \"sunlight\"\nversion = \"9.9.9\"\n").unwrap();
    std::fs::create_dir_all(dir.join("static")).unwrap();
    std::fs::write(dir.join("static/index.html"), "old pages").unwrap();
    if with_fonts {
        std::fs::create_dir_all(dir.join("fonts")).unwrap();
        std::fs::write(dir.join("fonts/a.ttf"), "font").unwrap();
    }
}

#[test]
fn refuses_a_source_without_fonts_before_touching_the_prefix() {
    let (src, prefix) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    source(src.path(), false);
    std::fs::create_dir_all(prefix.path().join("static")).unwrap();
    std::fs::write(prefix.path().join("static/index.html"), "installed pages").unwrap();
    let run = Command::new(script()).arg(src.path()).arg("--prefix").arg(prefix.path()).output().unwrap();
    assert!(!run.status.success());
    assert!(String::from_utf8_lossy(&run.stderr).contains("not a Sunlight source folder"), "{:?}", run);
    assert_eq!(std::fs::read_to_string(prefix.path().join("static/index.html")).unwrap(), "installed pages");
    assert!(!prefix.path().join("build").exists(), "nothing was built");
}

#[test]
fn refuses_to_install_into_the_source_folder() {
    let src = tempfile::tempdir().unwrap();
    source(src.path(), true);
    for prefix in [src.path().to_path_buf(), src.path().join("static")] {
        let run = Command::new(script()).arg(src.path()).arg("--prefix").arg(&prefix).output().unwrap();
        assert!(!run.status.success());
        assert!(String::from_utf8_lossy(&run.stderr).contains("inside the source folder"), "{:?}", run);
    }
    assert_eq!(std::fs::read_to_string(src.path().join("static/index.html")).unwrap(), "old pages");
    assert!(src.path().join("fonts/a.ttf").exists());
    assert!(!src.path().join("build").exists());
}
