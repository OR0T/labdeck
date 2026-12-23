//! The settings file: what one installation differs in, in one place.

use std::path::{Path, PathBuf};

use labdeck::config::{self, Given, Settings};

fn built(text: &str, given: Given) -> config::Config {
    config::build(given, &Settings::parse(text).unwrap(), Path::new("/home/me"))
}

#[test]
fn without_a_file_everything_is_under_the_users_own_home() {
    let dir = tempfile::tempdir().unwrap();
    let settings = Settings::load(&dir.path().join("none.toml")).unwrap();
    let config = config::build(Given::default(), &settings, Path::new("/home/me"));
    assert_eq!(config.port, 8770);
    assert_eq!(config.home, PathBuf::from("/home/me"));
    assert_eq!(config.state_dir, PathBuf::from("/home/me/.local/share/labdeck"));
    assert_eq!(config.claude_dir, PathBuf::from("/home/me/.claude"));
    assert_eq!(config.tools_dir, PathBuf::from("/home/me/.config/labdeck/tools"));
    assert_eq!(config.disks, vec![PathBuf::from("/"), PathBuf::from("/home/me")]);
    // Nothing of one lab's is looked for unless it is asked for.
    assert_eq!(config.pods_dir, None);
}

#[test]
fn the_file_sets_what_this_installation_differs_in() {
    let config = built(
        r#"
        port = 9000
        tmux = "~/.local/bin/tmux"
        home = "/work/me"
        papers = "~/library"
        disks = ["/", "~/workspace", "/scratch"]
        public_host = " Deck.Example.com "
        tool_ports = [8443, 8444]

        [pods]
        dir = "/var/cache/pods"
        name = "cloud"
        "#,
        Given::default(),
    );
    assert_eq!(config.port, 9000);
    assert_eq!(config.tmux, PathBuf::from("/home/me/.local/bin/tmux"));
    assert_eq!(config.home, PathBuf::from("/work/me"));
    assert_eq!(config.disks, vec![PathBuf::from("/"), PathBuf::from("/home/me/workspace"), PathBuf::from("/scratch")]);
    assert_eq!(config.public_host.as_deref(), Some("deck.example.com"));
    assert_eq!(config.tool_ports, [8443, 8444]);
    assert_eq!(config.pods_dir, Some(PathBuf::from("/var/cache/pods")));
    assert_eq!(config.pods_name, "cloud");
    // The state stays with the account, not with the folder the files start in.
    assert_eq!(config.state_dir, PathBuf::from("/home/me/.local/share/labdeck"));
}

#[test]
fn what_is_given_on_the_command_line_comes_first() {
    let given = Given { port: Some(9100), tmux: Some("/opt/tmux".into()), pods_dir: Some("/elsewhere".into()), ..Given::default() };
    let config = built("port = 9000\ntmux = \"tmux\"\n[pods]\ndir = \"/var/cache/pods\"\n", given);
    assert_eq!(config.port, 9100);
    assert_eq!(config.tmux, PathBuf::from("/opt/tmux"));
    assert_eq!(config.pods_dir, Some(PathBuf::from("/elsewhere")));
    assert_eq!(config.pods_name, "pods");
}

#[test]
fn a_file_that_cannot_be_understood_is_told_and_nothing_is_guessed() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("config.toml");
    std::fs::write(&file, "prot = 9000\n").unwrap();
    let error = Settings::load(&file).unwrap_err();
    assert!(error.contains("config.toml") && error.contains("prot"), "{error}");
    std::fs::write(&file, "port = \"many\"\n").unwrap();
    assert!(Settings::load(&file).is_err());
}
