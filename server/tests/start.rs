//! Alone in its own binary: it sets a variable in labdeck's own environment.

use std::os::unix::fs::PermissionsExt;

#[test]
fn a_started_tool_does_not_get_labdecks_datadeck_home() {
    // labdeck reads datadeck's token under the account's home, so datadeck must write it there.
    std::env::set_var("DATADECK_HOME", "/somewhere/else");
    let folder = tempfile::tempdir().unwrap();
    let mark = folder.path().join("home");
    let script = folder.path().join("datadeck");
    std::fs::write(&script, format!("#!/bin/sh\necho \"${{DATADECK_HOME-unset}}\" > '{}'\n", mark.display())).unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    let start: labdeck::tools::Start = toml::from_str("command = \"~/datadeck\"\nargs = [\"serve\"]\n").unwrap();
    let command = labdeck::start::command(&start, folder.path());
    assert_eq!(command, script);
    assert!(labdeck::start::run(&start, &command));
    for _ in 0..40 {
        if std::fs::read_to_string(&mark).is_ok_and(|written| !written.trim().is_empty()) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert_eq!(std::fs::read_to_string(&mark).unwrap().trim(), "unset");
}
