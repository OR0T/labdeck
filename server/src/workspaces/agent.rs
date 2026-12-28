//! Starting an agent (claude, agy, codex) in a workspace.

use std::collections::HashMap;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::sync::OnceCell;

use super::shell::{front, quote};
use crate::desk_tool::GUIDE;
use crate::xpra::write_private_file;

const LOGIN_TIMEOUT: Duration = Duration::from_secs(5);
/// The tools that only look, which claude need not ask for.
const LOOKS: &str = "mcp__labdeck__windows,mcp__labdeck__look,mcp__labdeck__shell,mcp__labdeck__wait";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Claude,
    Agy,
    Codex,
}

pub const KINDS: [Kind; 3] = [Kind::Claude, Kind::Agy, Kind::Codex];

/// The foreground group may outlive the CLI it launched. PID alone is
/// reusable, so remember the start ticks of both processes (stat field 22).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Running {
    kind: Kind,
    shell: u32,
    group: u32,
    leader_start: u64,
    pid: u32,
    start: u64,
}

impl Running {
    pub(super) fn still_running(&self, proc: &Path, shell: u32) -> bool {
        self.shell == shell && self.kind.foreground(proc, shell).as_ref() == Some(self)
    }

    pub(super) fn version(self) -> String {
        format!("{}-{}-{}-{}", self.group, self.leader_start, self.pid, self.start)
    }
}

/// /proc/<pid>/stat, only for live members of this foreground job.
fn member(proc: &Path, pid: u32, parent: u32, group: u32) -> Option<(String, u64)> {
    let stat = std::fs::read_to_string(proc.join(format!("{pid}/stat"))).ok()?;
    let (name, rest) = stat.rsplit_once(')')?;
    let (_, command) = name.split_once('(')?;
    let mut fields = rest.split_whitespace();
    if matches!(fields.next()?, "Z" | "X" | "T" | "t")
        || fields.next()?.parse::<u32>().ok()? != parent
        || fields.next()?.parse::<u32>().ok()? != group
        || fields.nth(2)?.parse::<u32>().ok()? != group
    {
        return None;
    }
    Some((command.to_string(), fields.nth(13)?.parse().ok()?))
}

/// Skip Node options, never search arbitrary script arguments for a CLI name.
fn node_script(dir: &Path, kind: Kind) -> Option<()> {
    use std::io::Read;
    let mut bytes = [0; 4096];
    let n = std::fs::File::open(dir.join("cmdline")).ok()?.read(&mut bytes).ok()?;
    let mut args = bytes[..n].split(|c| *c == 0).skip(1);
    let script = loop {
        match args.next()? {
            b"-r" | b"--require" | b"--import" | b"--loader" => { args.next()?; }
            b"--" => break args.next()?,
            b"-e" | b"--eval" | b"-p" | b"--print" => return None,
            option if option.starts_with(b"--") => continue,
            script => break script,
        }
    };
    let script = Path::new(std::str::from_utf8(script).ok()?);
    (script.file_stem()? == kind.name()
        || (kind == Kind::Claude && script.ends_with("@anthropic-ai/claude-code/cli.js"))).then_some(())
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Claude => "claude",
            Kind::Agy => "agy",
            Kind::Codex => "codex",
        }
    }

    /// Only the requested CLI in front of this shell. A job the owner started
    /// after an agent exited must not be mistaken for that agent.
    pub(super) fn foreground(self, proc: &Path, shell: u32) -> Option<Running> {
        let group = front(proc, &shell.to_string())?.parse::<u32>().ok()?;
        if group <= 1 || group == shell {
            return None;
        }
        let (command, leader_start) = member(proc, group, shell, group)?;
        let running = |pid, start| Running { kind: self, shell, group, leader_start, pid, start };
        if command == self.name() {
            return Some(running(group, leader_start));
        }
        let dir = proc.join(group.to_string());
        match command.as_str() {
            "node" | "nodejs" => {
                node_script(&dir, self)?;
                // Claude Code can itself be JavaScript. The Codex npm script
                // only launches the native CLI, and can wait without one.
                if self != Kind::Codex {
                    return Some(running(group, leader_start));
                }
            }
            "sh" | "bash" | "dash" | "zsh" => {}
            _ => return None,
        }
        let children = std::fs::read_to_string(dir.join(format!("task/{group}/children"))).ok()?;
        let mut found = None;
        for (index, child) in children.split_whitespace().enumerate() {
            if index >= 64 { return None; }
            let pid = child.parse().ok()?;
            let Some((name, start)) = member(proc, pid, group, group) else { continue };
            if name == self.name() && found.replace(running(pid, start)).is_some() {
                return None;
            }
        }
        found
    }

    /// Enter only queues input. Allow the shell to start the CLI, then catch
    /// launchers that immediately exit (bad options, missing runtime, etc.).
    /// A launcher may take long to bring up its CLI on a busy server or a cold disk:
    /// it is waited for as long as it stays in front.
    pub(super) async fn started(self, proc: &Path, shell: u32) -> Option<Running> {
        let began = tokio::time::Instant::now();
        let agent = loop {
            if let Some(agent) = self.foreground(proc, shell) {
                break agent;
            }
            let launching = front(proc, &shell.to_string()).is_some_and(|group| group != shell.to_string());
            if began.elapsed() >= Duration::from_secs(if launching { 20 } else { 3 }) {
                return None;
            }
            tokio::time::sleep(Duration::from_millis(40)).await;
        };
        tokio::time::sleep(Duration::from_millis(500)).await;
        agent.still_running(proc, shell).then_some(agent)
    }
}

/// The line that starts the agent, for the shell in its window. `labdeck` is this program and
/// `workspace` the workspace's folder, where claude's list of servers is written.
pub fn command(kind: Kind, labdeck: &Path, workspace: &Path) -> std::io::Result<String> {
    let labdeck = labdeck.display().to_string();
    // One line: a shell takes a line at a time.
    let guide = || quote(&instructions(&labdeck));
    Ok(match kind {
        Kind::Claude => {
            let server = json!({"command": labdeck, "args": ["tool", "mcp"], "env": {"LABDECK_WORKSPACE": workspace}, "alwaysLoad": true});
            let file = workspace.join("mcp.json");
            write_private_file(&file, json!({"mcpServers": {"labdeck": server}}).to_string().as_bytes())?;
            format!("claude --mcp-config {} --append-system-prompt {} --allowedTools {LOOKS}", quote(&file.display().to_string()), guide())
        }
        Kind::Agy => format!("agy -i {}", guide()),
        Kind::Codex => {
            // Each value is TOML, whose strings are written as JSON's are.
            let set = |key: &str, value: String| format!(" -c {}", quote(&format!("mcp_servers.labdeck.{key}={value}")));
            let text = |text: &str| json!(text).to_string();
            let mut line = format!("codex{}", set("command", text(&labdeck)));
            line += &set("args", json!(["tool", "mcp"]).to_string());
            // A positional prompt would start a paid turn before the owner asks anything.
            // Deliver the guide on MCP initialization, leaving the owner's instructions intact.
            line += &set("env", format!("{{LABDECK_WORKSPACE={},LABDECK_MCP_GUIDE=\"1\"}}", text(&workspace.display().to_string())));
            line
        }
    })
}

pub(crate) fn instructions(labdeck: &str) -> String {
    GUIDE.split_whitespace().collect::<Vec<_>>().join(" ").replace("{tool}", &format!("{} tool", quote(labdeck)))
}

/// This program, also when a new release was put in its place since it was started.
pub fn labdeck() -> PathBuf {
    let program = std::env::current_exe().unwrap_or_else(|_| "labdeck".into()).display().to_string();
    program.strip_suffix(" (deleted)").unwrap_or(&program).into()
}

/// Where the owner's shell finds programs.
#[derive(Default)]
pub struct Agents {
    path: OnceCell<String>,
    asking: tokio::sync::Mutex<()>,
}

impl Agents {
    /// The `PATH` of the owner's interactive login shell, asked once.
    async fn path(&self, home: &Path) -> String {
        let own = || std::env::var("PATH").unwrap_or_default();
        let asked = self.path.get_or_try_init(|| async {
            if std::env::var("LABDECK_XPRA_LOGIN_ENV").ok().as_deref() == Some("0") {
                return Ok(own());
            }
            let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/bash".to_string());
            let output = tokio::time::timeout(LOGIN_TIMEOUT, login_shell(&shell, home).output()).await;
            // A shell that was too slow this once, on a busy machine, is asked again.
            output.ok().and_then(Result::ok).filter(|out| out.status.success()).and_then(|out| path_in(&out.stdout)).ok_or(())
        });
        asked.await.cloned().unwrap_or_else(|()| own())
    }

    /// Asks for the `PATH` if it is not known. False when it was known, or is not known now either.
    pub async fn learn(&self, home: &Path) -> bool {
        let Ok(_one) = self.asking.try_lock() else { return false };
        if self.path.initialized() {
            return false;
        }
        self.path(home).await;
        self.path.initialized()
    }

    /// The agents that are seen without waiting for the owner's shell.
    pub fn known(&self) -> HashMap<&'static str, PathBuf> {
        found_on(&self.path.get().cloned().unwrap_or_else(|| std::env::var("PATH").unwrap_or_default()))
    }

    /// The agents there are, and where.
    pub async fn installed(&self, home: &Path) -> HashMap<&'static str, PathBuf> {
        found_on(&self.path(home).await)
    }
}

fn found_on(path: &str) -> HashMap<&'static str, PathBuf> {
    KINDS.iter().filter_map(|kind| Some((kind.name(), on_path(kind.name(), path)?))).collect()
}

/// The owner's shell, asked for the environment an interactive terminal has.
fn login_shell(shell: &str, home: &Path) -> tokio::process::Command {
    let mut command = tokio::process::Command::new(shell);
    // tcsh takes -l only alone. Like every shell it is a login shell too when its name starts with -.
    if shell.ends_with("csh") {
        command.arg0(format!("-{shell}")).args(["-ic", "env -0"]);
    } else {
        command.args(["-lic", "env -0"]);
    }
    command
        .env("HOME", home)
        .env_remove("DISPLAY")
        .env_remove("XAUTHORITY")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    // An interactive shell in the background of a terminal stops its whole process group until
    // it is in front. In a session of its own it has no terminal and does not stop labdeck.
    // SAFETY: setsid is async-signal-safe and takes no arguments.
    unsafe {
        command.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    command
}

/// `PATH` in what `env -0` printed.
fn path_in(printed: &[u8]) -> Option<String> {
    printed.split(|b| *b == 0).find_map(|entry| Some(String::from_utf8_lossy(entry.strip_prefix(b"PATH=")?).into_owned()))
}

fn on_path(name: &str, path: &str) -> Option<PathBuf> {
    let runs = |file: &PathBuf| std::fs::metadata(file).is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0);
    std::env::split_paths(path).map(|dir| dir.join(name)).find(runs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_launch_must_stay_in_the_same_live_foreground_group() {
        let dir = tempfile::tempdir().unwrap();
        let proc = dir.path();
        for pid in ["11", "22", "33"] {
            std::fs::create_dir(proc.join(pid)).unwrap();
        }
        let front = |group| std::fs::write(proc.join("11/stat"), format!("11 (sh) S 1 11 11 5 {group}")).unwrap();
        let stat = |head: &str, start: u64| format!("{head} {}{start}", "0 ".repeat(13));
        let job = |name, state| std::fs::write(proc.join("22/stat"), stat(&format!("22 ({name}) {state} 11 22 11 5 22"), 100)).unwrap();
        front(22);
        job("node", "S");
        std::fs::write(proc.join("22/cmdline"), b"node\0/bin/other.js\0codex\0").unwrap();
        assert_eq!(Kind::Codex.foreground(proc, 11), None);
        std::fs::write(proc.join("22/cmdline"), b"node\0/bin/codex.js\0").unwrap();
        assert_eq!(Kind::Codex.foreground(proc, 11), None, "only the launcher");
        std::fs::create_dir_all(proc.join("22/task/22")).unwrap();
        std::fs::write(proc.join("22/task/22/children"), "33").unwrap();
        let child = |start| std::fs::write(proc.join("33/stat"), stat("33 (codex) S 22 22 11 5 22", start)).unwrap();
        child(101);
        let wrapped = Kind::Codex.started(proc, 11).await.unwrap();
        std::fs::write(proc.join("22/cmdline"), b"node\0--enable-source-maps\0/bin/codex.js\0").unwrap();
        assert!(wrapped.still_running(proc, 11));
        std::fs::write(proc.join("22/cmdline"), b"node\0/bin/other.js\0codex\0").unwrap();
        assert!(!wrapped.still_running(proc, 11));
        std::fs::write(proc.join("22/cmdline"), b"node\0/bin/codex.js\0").unwrap();
        child(102);
        assert!(!wrapped.still_running(proc, 11), "same pid, different child");
        std::fs::write(proc.join("33/stat"), stat("33 (codex) S 22 33 11 5 22", 101)).unwrap();
        assert_eq!(Kind::Codex.foreground(proc, 11), None, "background child");
        std::fs::write(proc.join("22/cmdline"), b"node\0-r\0init\0/lib/@anthropic-ai/claude-code/cli.js\0").unwrap();
        assert!(Kind::Claude.foreground(proc, 11).is_some());
        // A wrapper which execs the CLI must also work.
        std::fs::write(proc.join("22/cmdline"), b"node\0/bin/codex.js\0").unwrap();
        let (running, ()) = tokio::join!(biased; Kind::Codex.started(proc, 11), async { job("codex", "S") });
        let running = running.unwrap();
        assert!(running.still_running(proc, 11));
        assert!(!running.still_running(proc, 12));
        std::fs::write(proc.join("22/stat"), stat("22 (codex) S 11 22 11 5 22", 200)).unwrap();
        assert!(!running.still_running(proc, 11), "reused group id");
        for state in ["Z", "T"] {
            job("codex", state);
            assert!(!running.still_running(proc, 11));
        }
        job("sleep", "S");
        assert!(!running.still_running(proc, 11));
        std::fs::write(proc.join("33/stat"), stat("33 (codex) S 11 33 11 5 33", 300)).unwrap();
        front(33);
        assert!(!running.still_running(proc, 11));
        // The first poll sees the CLI. Hand the terminal back to the shell
        // immediately, before the second poll, without relying on wall time.
        let (started, ()) = tokio::join!(biased; Kind::Codex.started(proc, 11), async { front(11) });
        assert!(started.is_none());
        assert_eq!(Kind::Codex.foreground(proc, 11), None);
    }

    /// What the program gets when a shell runs the line.
    fn words(line: &str) -> Vec<String> {
        let (_, rest) = line.split_once(' ').unwrap();
        let out = std::process::Command::new("sh").arg("-c").arg(format!("printf '%s\\0' {rest}")).output().unwrap();
        String::from_utf8(out.stdout).unwrap().trim_end_matches('\0').split('\0').map(str::to_string).collect()
    }

    #[test]
    fn each_agent_is_started_with_the_guide_and_the_workspaces_tools() {
        let dir = tempfile::tempdir().unwrap();
        let workspace = dir.path().join("it's 내 것");
        std::fs::create_dir(&workspace).unwrap();
        let line = |kind| command(kind, Path::new("/opt/lab deck/labdeck"), &workspace).unwrap();
        for kind in KINDS {
            assert!(line(kind).starts_with(&format!("{} ", kind.name())));
            assert!(!line(kind).contains(['\n', '\t', '!']), "nothing in it does something in a shell's line editor");
        }

        let claude = words(&line(Kind::Claude));
        let file = workspace.join("mcp.json");
        assert_eq!(claude[..3], ["--mcp-config", file.to_str().unwrap(), "--append-system-prompt"]);
        assert!(claude[3].starts_with("You share") && claude[3].contains("`'/opt/lab deck/labdeck' tool <name>`") && claude[3].chars().count() < 1500);
        assert_eq!(claude[4..], ["--allowedTools", LOOKS]);
        let told: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(told["mcpServers"]["labdeck"]["command"], "/opt/lab deck/labdeck");
        assert_eq!(told["mcpServers"]["labdeck"]["env"]["LABDECK_WORKSPACE"], workspace.to_str().unwrap());

        assert_eq!(words(&line(Kind::Agy)), ["-i", &claude[3]]);

        let codex = words(&line(Kind::Codex));
        let set: toml::Table = codex.iter().filter(|word| word.starts_with("mcp_servers.")).map(|word| word.as_str()).collect::<Vec<_>>().join("\n").parse().unwrap();
        let server = &set["mcp_servers"]["labdeck"];
        assert_eq!(server["command"].as_str(), Some("/opt/lab deck/labdeck"));
        assert_eq!(server["env"]["LABDECK_WORKSPACE"].as_str(), workspace.to_str());
        assert_eq!(server["env"]["LABDECK_MCP_GUIDE"].as_str(), Some("1"));
        assert_eq!(server["args"].as_array().unwrap().iter().filter_map(|a| a.as_str()).collect::<Vec<_>>(), ["tool", "mcp"]);
        assert_eq!(codex.len(), 6);
        for pair in codex.chunks_exact(2) {
            assert_eq!(pair[0], "-c");
            assert!(pair[1].starts_with("mcp_servers.labdeck."));
        }
    }

    #[tokio::test]
    async fn the_login_shell_has_a_session_of_its_own() {
        let dir = tempfile::tempdir().unwrap();
        let shell = dir.path().join("shell");
        std::fs::write(&shell, "#!/bin/sh\necho $$ $(ps -o sid= -p $$)\n").unwrap();
        std::fs::set_permissions(&shell, std::fs::Permissions::from_mode(0o755)).unwrap();
        let out = login_shell(shell.to_str().unwrap(), dir.path()).output().await.unwrap();
        let text = String::from_utf8(out.stdout).unwrap();
        let ids: Vec<&str> = text.split_whitespace().collect();
        assert_eq!(ids.len(), 2, "{text}");
        assert_eq!(ids[0], ids[1]);
    }

    #[tokio::test]
    async fn the_path_is_found_whatever_the_login_shell_is() {
        for (shell, file, line) in [("/bin/bash", ".bash_profile", "PATH=/mine/bin:$PATH"), ("/usr/bin/zsh", ".zprofile", "PATH=/mine/bin:$PATH"), ("/usr/bin/tcsh", ".login", "setenv PATH /mine/bin:$PATH")] {
            if !Path::new(shell).is_file() {
                eprintln!("skipped: no {shell}");
                continue;
            }
            let dir = tempfile::tempdir().unwrap();
            std::fs::write(dir.path().join(file), format!("{line}\n")).unwrap();
            let out = login_shell(shell, dir.path()).output().await.unwrap();
            assert!(out.status.success(), "{shell}");
            assert!(path_in(&out.stdout).unwrap().split(':').any(|dir| dir == "/mine/bin"), "{shell}");
        }
    }

    #[tokio::test]
    async fn a_login_shell_that_failed_once_is_asked_again() {
        let dir = tempfile::tempdir().unwrap();
        let shell = dir.path().join("sh");
        std::fs::write(&shell, format!("#!/bin/sh\n[ -e {0}/again ] || {{ touch {0}/again; exit 1; }}\nprintf 'A=1\\0PATH=/mine/bin\\0'\n", dir.path().display())).unwrap();
        std::fs::set_permissions(&shell, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::env::set_var("SHELL", &shell);
        let agents = Agents::default();
        assert_ne!(agents.path(dir.path()).await, "/mine/bin");
        assert_eq!(agents.path(dir.path()).await, "/mine/bin");
    }
}
