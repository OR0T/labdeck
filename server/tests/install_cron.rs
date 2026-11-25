//! The crontab step of scripts/install.sh, run against a stand-in for `crontab`.
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;

const LINE: &str = "@reboot /home/me/.local/bin/labdeck supervise >/dev/null 2>&1";

/// A fake `crontab`: `-l` prints `$dir/table` or fails as `$dir/fail` says; `-` writes `$dir/table`.
fn fake_crontab(dir: &Path) -> std::path::PathBuf {
    let path = dir.join("crontab");
    let script = r#"#!/bin/sh
dir=$(dirname "$0")
if [ "$1" = "-l" ]; then
  if [ -f "$dir/fail" ]; then cat "$dir/fail" >&2; exit 1; fi
  cat "$dir/table"
else
  cat > "$dir/table"; echo wrote >> "$dir/writes"
fi
"#;
    std::fs::write(&path, script).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

fn add(dir: &Path) -> std::process::Output {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../scripts/cron.sh");
    Command::new("bash")
        .args(["-c", "set -euo pipefail; source \"$0\"; add_cron_line \"$1\"", script.to_str().unwrap(), LINE])
        .env("CRONTAB", fake_crontab(dir))
        .output()
        .unwrap()
}

#[test]
fn other_lines_are_kept_and_an_old_labdeck_line_is_replaced() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("table"), "0 3 * * * backup.sh\n@reboot /old/labdeck supervise --port 1\nMAILTO=me\n").unwrap();
    let out = add(dir.path());
    assert!(out.status.success(), "{out:?}");
    let table = std::fs::read_to_string(dir.path().join("table")).unwrap();
    assert_eq!(table, format!("0 3 * * * backup.sh\nMAILTO=me\n{LINE}\n"));
}

#[test]
fn a_user_without_a_crontab_gets_one_with_the_line() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("fail"), "no crontab for me\n").unwrap();
    let out = add(dir.path());
    assert!(out.status.success(), "{out:?}");
    assert_eq!(std::fs::read_to_string(dir.path().join("table")).unwrap(), format!("{LINE}\n"));
}

#[test]
fn a_crontab_that_cannot_be_read_is_left_alone() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("table"), "0 3 * * * backup.sh\n").unwrap();
    std::fs::write(dir.path().join("fail"), "crontab: can't open your crontab: Input/output error\n").unwrap();
    let out = add(dir.path());
    assert!(!out.status.success(), "it must stop instead of writing a crontab with one line");
    assert!(!dir.path().join("writes").exists());
    assert_eq!(std::fs::read_to_string(dir.path().join("table")).unwrap(), "0 3 * * * backup.sh\n");
    assert!(String::from_utf8_lossy(&out.stderr).contains("crontab"));
}
