//! labdeck keeps the tools it starts running: each at its own start, and again when one stops.

mod common;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use std::sync::Arc;

use common::tmux::TestTmux;

const BIN: &str = env!("CARGO_BIN_EXE_labdeck");

struct Run {
    dir: tempfile::TempDir,
    child: Child,
    /// The tool's process name.
    name: String,
    starts: PathBuf,
    _tmux: TestTmux,
}

impl Run {
    fn log(&self) -> String {
        std::fs::read_to_string(self.dir.path().join("labdeck.log")).unwrap_or_default()
    }
    fn pids(&self) -> Vec<i32> {
        std::fs::read_to_string(&self.starts).unwrap_or_default().lines().filter_map(|line| line.trim().parse().ok()).collect()
    }
    async fn wait_for(&self, starts: usize, within: Duration) {
        let until = Instant::now() + within;
        while self.pids().len() < starts {
            assert!(Instant::now() < until, "not started {starts} times: {}", self.log());
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
    async fn wait_in_log(&self, text: &str) {
        let until = Instant::now() + Duration::from_secs(5);
        while !self.log().contains(text) {
            assert!(Instant::now() < until, "no '{text}' in the log: {}", self.log());
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        let _ = Command::new(BIN).arg("stop").arg("--state-dir").arg(self.dir.path().join("state")).output();
        let _ = self.child.kill();
        let _ = self.child.wait();
        // The tool goes on when labdeck stops; only the copies this test started, and that still
        // run under the tool's name, are ended.
        for pid in self.pids() {
            if std::fs::read_to_string(format!("/proc/{pid}/comm")).is_ok_and(|comm| comm.trim() == self.name) {
                let _ = Command::new("kill").arg(pid.to_string()).stderr(Stdio::null()).status();
            }
        }
    }
}

fn alive(pid: i32) -> bool {
    match std::fs::read_to_string(format!("/proc/{pid}/stat")) {
        Ok(stat) => !stat.rsplit(')').next().unwrap_or("").trim_start().starts_with('Z'),
        Err(_) => false,
    }
}

/// `labdeck supervise` in a home whose tools folder adds a tool `kept`, started by `~/bin/<name>`:
/// a script that notes its pid and ends `seconds` later.
fn keep(name: &str, seconds: u32) -> Run {
    keep_as(name, name, seconds, |_| {}, false)
}

/// The same, with the tool's process name given as `listed` in its description, the home made
/// ready by `prepare`, and, when `no_processes`, an empty folder in place of /proc.
fn keep_as(name: &str, listed: &str, seconds: u32, prepare: impl FnOnce(&Path), no_processes: bool) -> Run {
    let tmux = TestTmux::start();
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let starts = home.join("starts");
    let script = home.join("bin").join(name);
    std::fs::create_dir_all(script.parent().unwrap()).unwrap();
    std::fs::write(&script, format!("#!/bin/sh\necho $$ >> '{}'\nsleep {seconds}\n", starts.display())).unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    let tools = home.join(".config/labdeck/tools");
    std::fs::create_dir_all(&tools).unwrap();
    let description = format!("name = \"kept\"\nkind = \"data\"\ncommands = [\"{listed}\"]\n[start]\ncommand = \"~/bin/{name}\"\n");
    std::fs::write(tools.join("kept.toml"), description).unwrap();
    prepare(home);
    let mut command = Command::new(BIN);
    command.args(["supervise", "--port", "0", "--tmux-socket", &tmux.socket]);
    if no_processes {
        std::fs::create_dir_all(home.join("proc")).unwrap();
        command.arg("--proc-dir").arg(home.join("proc"));
    }
    let child = command
        .arg("--tmux").arg(common::tmux_bin())
        .arg("--state-dir").arg(home.join("state"))
        .arg("--claude-dir").arg(home.join("claude"))
        .arg("--log-file").arg(home.join("labdeck.log"))
        .env("HOME", home)
        .env_remove("SUNLIGHT_SITE")
        .env_remove("LABDECK_CONFIG")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    Run { dir, child, name: name.to_string(), starts, _tmux: tmux }
}

#[tokio::test]
async fn a_tool_is_started_with_labdeck_and_again_when_it_stops() {
    // Unique on the machine, so no other process counts as the tool running; at most 15
    // characters, as the kernel keeps a process's name.
    let run = keep(&format!("kt{}", std::process::id()), 3);
    run.wait_for(1, Duration::from_secs(15)).await;
    let first = run.pids()[0];
    let until = Instant::now() + Duration::from_secs(10);
    while alive(first) {
        assert!(Instant::now() < until, "the tool did not end");
        // Never a second copy while one runs.
        assert_eq!(run.pids().len(), 1, "{}", run.log());
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    run.wait_for(2, Duration::from_secs(5)).await;
    assert_ne!(run.pids()[1], first);

    run.wait_in_log("kept stopped; started it again").await;
    let log = run.log();
    assert_eq!(log.matches("started kept (").count(), 1, "{log}");
    // The built-in tools are not installed in this home: said once each, never started.
    assert_eq!(log.matches("datadeck is not installed").count(), 1, "{log}");
}

#[tokio::test]
async fn a_tool_that_ends_at_once_is_started_again_later_each_time() {
    let run = keep(&format!("kq{}", std::process::id()), 0);
    run.wait_for(1, Duration::from_secs(15)).await;
    let first = Instant::now();
    // 2 s after the first start, then 4 s after the second: not held back until labdeck stops
    // counting the start as one that is still coming up (20 s).
    run.wait_for(3, Duration::from_secs(10)).await;
    assert!(first.elapsed() >= Duration::from_secs(5), "{}", run.log());
    run.wait_in_log("kept stopped soon after starting; starting it again in").await;
}

#[tokio::test]
async fn a_tool_running_under_another_name_is_started_once() {
    // The description names a process that never runs: the copy labdeck started, still running,
    // is what counts.
    let run = keep_as(&format!("ko{}", std::process::id()), "not-its-name", 30, |_| {}, false);
    run.wait_for(1, Duration::from_secs(15)).await;
    let until = Instant::now() + Duration::from_secs(24);
    while Instant::now() < until {
        assert_eq!(run.pids().len(), 1, "{}", run.log());
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

#[tokio::test]
async fn sunlight_false_leaves_sunlight_alone() {
    let mark = Arc::new(tempfile::tempdir().unwrap());
    let asked = mark.path().join("asked");
    let fake = asked.clone();
    // An installed Sunlight whose start leaves a mark, in a home whose settings say `sunlight = false`.
    let run = keep_as(&format!("ks{}", std::process::id()), &format!("ks{}", std::process::id()), 3, move |home| {
        let sunlight = home.join(".local/bin/sunlight");
        std::fs::create_dir_all(sunlight.parent().unwrap()).unwrap();
        std::fs::write(&sunlight, format!("#!/bin/sh\necho \"$1\" >> '{}'\n", fake.display())).unwrap();
        std::fs::set_permissions(&sunlight, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::create_dir_all(home.join(".config/labdeck")).unwrap();
        std::fs::write(home.join(".config/labdeck/config.toml"), "sunlight = false\n").unwrap();
    }, true);
    run.wait_for(1, Duration::from_secs(15)).await;
    tokio::time::sleep(Duration::from_secs(5)).await;
    assert!(!asked.exists(), "Sunlight was started: {}", run.log());
    assert!(!run.log().contains("sunlight"), "{}", run.log());
}
