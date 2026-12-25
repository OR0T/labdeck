//! Running the tmux command-line program.

pub mod control;
pub mod graphics;
pub mod ids;
pub mod list;
pub mod ops;
pub mod prefix;

use std::path::PathBuf;
use std::process::Stdio;

use tokio::io::AsyncWriteExt;
use tokio::process::Command;

#[derive(Debug, Clone)]
pub struct Tmux {
    pub bin: PathBuf,
    /// A private socket name, used by tests. `None` is the user's normal tmux server.
    pub socket: Option<String>,
}

#[derive(Debug)]
pub enum TmuxError {
    /// No tmux server is running, which simply means there are no sessions.
    NoServer,
    /// The session, window or pane no longer exists.
    NotFound,
    Failed(String),
}

impl std::fmt::Display for TmuxError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TmuxError::NoServer => write!(f, "no tmux server is running"),
            TmuxError::NotFound => write!(f, "tmux target not found"),
            TmuxError::Failed(message) => write!(f, "{message}"),
        }
    }
}

pub type Result<T> = std::result::Result<T, TmuxError>;

/// What tmux printed, with the separator `\x1f` as it was asked for. tmux 3.4 prints a control
/// character of a format as its octal escape (`\037`); the versions before and after print it
/// as it is.
pub fn separated(printed: &str) -> std::borrow::Cow<'_, str> {
    if printed.contains("\\037") {
        printed.replace("\\037", "\x1f").into()
    } else {
        printed.into()
    }
}

impl Tmux {
    pub fn command(&self) -> Command {
        let mut command = Command::new(&self.bin);
        // Inside a tmux pane TMUX points at the enclosing server; labdeck picks its own target.
        command.env_remove("TMUX");
        if let Some(socket) = &self.socket {
            command.args(["-L", socket]);
        }
        command
    }

    pub async fn run(&self, args: &[&str]) -> Result<String> {
        self.run_with_stdin(args, None).await
    }

    pub async fn run_with_stdin(&self, args: &[&str], input: Option<&[u8]>) -> Result<String> {
        let mut command = self.command();
        command.args(args).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
        command.stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() });
        let mut child = command.spawn().map_err(|e| TmuxError::Failed(format!("cannot run tmux: {e}")))?;
        if let (Some(bytes), Some(mut stdin)) = (input, child.stdin.take()) {
            stdin.write_all(bytes).await.map_err(|e| TmuxError::Failed(e.to_string()))?;
        }
        let output = child.wait_with_output().await.map_err(|e| TmuxError::Failed(e.to_string()))?;
        if output.status.success() {
            return Ok(String::from_utf8_lossy(&output.stdout).into_owned());
        }
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        if stderr.contains("no server running") || stderr.contains("error connecting to") {
            Err(TmuxError::NoServer)
        } else if stderr.contains("can't find") || stderr.contains("no such") {
            Err(TmuxError::NotFound)
        } else {
            Err(TmuxError::Failed(stderr))
        }
    }
}
