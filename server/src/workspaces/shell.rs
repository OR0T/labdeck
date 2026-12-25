//! The terminal of a workspace: its tmux session, the shells in it, and text put into them.

use std::path::Path;
use std::time::{Duration, Instant};

use crate::tmux::ids::{PaneId, SessionId};
use crate::tmux::list::{self, Snapshot};
use crate::tmux::{ops, Result, Tmux, TmuxError};

/// The programs that take a command line.
const SHELLS: [&str; 9] = ["bash", "zsh", "sh", "dash", "csh", "tcsh", "ksh", "mksh", "fish"];

/// A word of a shell's command line that stands for exactly this text.
pub fn quote(word: &str) -> String {
    if !word.is_empty() && word.bytes().all(|b| b.is_ascii_alphanumeric() || b"/:._-".contains(&b)) {
        word.to_string()
    } else {
        format!("'{}'", word.replace('\'', r"'\''"))
    }
}

/// What the shells of a workspace find in their environment. Without a display `DISPLAY` is empty:
/// a program then says that it has none, and does not open on another one.
pub struct Env<'a> {
    pub display: String,
    pub xauthority: &'a Path,
    pub folder: &'a Path,
}

impl Env<'_> {
    fn pairs(&self) -> [(&'static str, String); 4] {
        [
            ("DISPLAY", self.display.clone()),
            ("XAUTHORITY", self.xauthority.display().to_string()),
            ("LABDECK_WORKSPACE", self.folder.display().to_string()),
            // Qt programs then follow the sharpness chosen in the page.
            ("QT_AUTO_SCREEN_SCALE_FACTOR", "1".to_string()),
        ]
    }
}

/// tmux reads names and folders as formats, where `#` begins something, and takes a `;` at the
/// end of a word for the end of the command.
fn plain(text: &str) -> String {
    let text = text.replace('#', "##");
    text.strip_suffix(';').map(|rest| format!("{rest}\\;")).unwrap_or(text)
}

/// The name of a session for a workspace's name: `.` and `:` are not allowed in one, and a name
/// another session has gets a number.
fn session_name(name: &str, taken: &[&str]) -> String {
    let name = name.replace(['.', ':'], "_");
    let numbered = (2..).map(|n| format!("{name} {n}"));
    std::iter::once(name.clone()).chain(numbered).find(|name| !taken.contains(&name.as_str())).expect("numbers do not end")
}

async fn free_name(tmux: &Tmux, name: &str, own: Option<&SessionId>) -> Result<String> {
    let snapshot = list::snapshot(tmux).await?;
    let taken: Vec<&str> = snapshot.sessions.iter().filter(|session| Some(&session.id) != own).map(|session| session.name.as_str()).collect();
    Ok(session_name(name, &taken))
}

fn failed<T>(_: T) -> TmuxError {
    TmuxError::Failed("unexpected answer".into())
}

/// Notes on the pane what it is in its workspace.
async fn mark(tmux: &Tmux, pane: &PaneId, part: &str, display: &str) -> Result<()> {
    let pane = pane.as_str();
    tmux.run(&["set-option", "-p", "-t", pane, "@labdeck_part", part, ";", "set-option", "-p", "-t", pane, "@labdeck_display", display]).await.map(drop)
}

/// Gives the workspace's session the environment, for the shells started in it from now on.
pub async fn set_env(tmux: &Tmux, session: &SessionId, env: &Env<'_>) -> Result<()> {
    for (name, value) in env.pairs() {
        tmux.run(&["set-environment", "-t", session.as_str(), name, &value]).await?;
    }
    Ok(())
}

/// Makes the workspace's session, with its terminal.
pub async fn new_session(tmux: &Tmux, workspace: &str, name: &str, folder: &str, env: &Env<'_>) -> Result<()> {
    let name = plain(&free_name(tmux, name, None).await?);
    let (folder, pairs) = (plain(folder), env.pairs().map(|(name, value)| format!("{name}={value}")));
    let mut args = vec!["new-session", "-d", "-P", "-F", "#{session_id} #{pane_id}", "-n", "terminal", "-s", &name, "-c", &folder, "-e", ops::PICTURES];
    for pair in &pairs {
        args.extend(["-e", pair]);
    }
    let made = tmux.run(&args).await?;
    let (session, pane) = made.trim().split_once(' ').ok_or(()).map_err(failed)?;
    let (session, pane): (SessionId, PaneId) = (session.parse().map_err(failed)?, pane.parse().map_err(failed)?);
    // Whoever attaches, labdeck's own readers too, would give the session their own DISPLAY.
    let id = session.as_str();
    tmux.run(&["set-option", "-t", id, "update-environment", "", ";", "set-option", "-t", id, "@labdeck_workspace", workspace]).await?;
    set_env(tmux, &session, env).await?;
    mark(tmux, &pane, "terminal", &env.display).await
}

/// Opens a window with a shell in the workspace's session, for its terminal or its agent.
pub async fn new_window(tmux: &Tmux, session: &SessionId, part: &str, folder: &str, display: &str) -> Result<PaneId> {
    let (target, folder) = (format!("{session}:"), plain(folder));
    let made = tmux.run(&["new-window", "-d", "-P", "-F", "#{pane_id}", "-n", part, "-e", ops::PICTURES, "-c", &folder, "-t", &target]).await?;
    let pane: PaneId = made.trim().parse().map_err(failed)?;
    mark(tmux, &pane, part, display).await?;
    Ok(pane)
}

/// The pane is the workspace's terminal no longer, but any other shell.
pub async fn unmark(tmux: &Tmux, pane: &PaneId) -> Result<()> {
    tmux.run(&["set-option", "-p", "-u", "-t", pane.as_str(), "@labdeck_part"]).await.map(drop)
}

/// Starts the shell of the pane anew where it was, with the session's environment as it is now.
pub async fn renew(tmux: &Tmux, pane: &PaneId, part: &str, display: &str) -> Result<()> {
    let folder = plain(&ops::pane_path(tmux, pane).await?);
    tmux.run(&["respawn-pane", "-k", "-t", pane.as_str(), "-c", &folder]).await?;
    mark(tmux, pane, part, display).await
}

pub async fn rename(tmux: &Tmux, session: &SessionId, name: &str) -> Result<()> {
    let name = plain(&free_name(tmux, name, Some(session)).await?);
    tmux.run(&["rename-session", "-t", session.as_str(), "--", &name]).await.map(drop)
}

/// A pane of a workspace, as tmux has it now.
#[derive(Debug, Clone, PartialEq)]
pub struct Place {
    pub session: SessionId,
    pub window: crate::tmux::ids::WindowId,
    pub pane: PaneId,
    pub pid: u32,
    pub command: String,
    pub path: String,
    /// The `DISPLAY` its shell was started with.
    pub display: String,
}

impl Place {
    /// Whether the shell has started something that is in front of it now.
    pub fn busy(&self, proc_dir: &Path) -> bool {
        front(proc_dir, &self.pid.to_string()).is_some_and(|front| front != self.pid.to_string())
    }
}

/// What a workspace has in tmux. Its session is known by the mark on it: ids start over with a new
/// tmux server, and names can be changed or taken.
pub fn session_of(snapshot: &Snapshot, workspace: &str) -> Option<SessionId> {
    snapshot.sessions.iter().find(|session| session.workspace == workspace).map(|session| session.id.clone())
}

pub fn part_of(snapshot: &Snapshot, workspace: &str, part: &str) -> Option<Place> {
    let session = snapshot.sessions.iter().find(|session| session.workspace == workspace)?;
    let mut panes = session.windows.iter().flat_map(|window| window.panes.iter().map(move |pane| (window, pane)));
    let (window, pane) = panes.find(|(_, pane)| pane.part == part && !pane.dead)?;
    Some(Place {
        session: session.id.clone(),
        window: window.id.clone(),
        pane: pane.id.clone(),
        pid: pane.pid,
        command: pane.command.clone(),
        path: pane.path.clone(),
        display: pane.display.clone(),
    })
}

/// The process group in front in the terminal of a pane's own shell.
pub fn front(proc_dir: &Path, pid: &str) -> Option<String> {
    let stat = std::fs::read_to_string(proc_dir.join(pid).join("stat")).ok()?;
    stat.get(stat.rfind(')')? + 1..)?.split_whitespace().nth(5).map(str::to_string)
}

/// Whether a shell waits for a command line in the pane.
pub async fn at_prompt(tmux: &Tmux, proc_dir: &Path, pane: &PaneId) -> bool {
    let Ok(told) = tmux.run(&["display-message", "-p", "-t", pane.as_str(), "#{pane_pid} #{pane_tty}"]).await else { return false };
    told.trim().split_once(' ').is_some_and(|(pid, tty)| waits(proc_dir, pid, tty))
}

fn waits(proc_dir: &Path, pid: &str, tty: &str) -> bool {
    let read = |pid: &str, file: &str| std::fs::read_to_string(proc_dir.join(pid).join(file)).unwrap_or_default();
    let Some(front) = front(proc_dir, pid) else { return false };
    if !SHELLS.contains(&read(&front, "comm").trim()) {
        return false;
    }
    // A line editor takes the keys one by one; a shell without one sleeps in the terminal's read.
    use std::os::unix::fs::OpenOptionsExt;
    let edits = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NOCTTY | libc::O_NONBLOCK).open(tty).is_ok_and(|tty| {
        use std::os::fd::AsRawFd;
        // SAFETY: the struct is only read after tcgetattr has filled it.
        let mut modes: libc::termios = unsafe { std::mem::zeroed() };
        unsafe { libc::tcgetattr(tty.as_raw_fd(), &mut modes) == 0 && modes.c_lflag & libc::ICANON == 0 }
    });
    edits || ["wait_woken", "n_tty_read"].contains(&read(&front, "wchan").trim())
}

/// Waits for a shell that is just starting.
pub async fn prompt_within(tmux: &Tmux, proc_dir: &Path, pane: &PaneId, most: Duration) -> bool {
    let began = Instant::now();
    while !at_prompt(tmux, proc_dir, pane).await {
        if began.elapsed() > most {
            return false;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_quoted_word_reaches_the_program_as_it_is() {
        for word in ["", "plain.gds", "두 칩", "it's", "a\"b", "$(id) `id` $HOME", "a;b|c&d>e", "back\\slash", "~", "*", "-x", "#1", "'''", "x=1"] {
            let out = std::process::Command::new("sh").arg("-c").arg(format!("printf %s {}", quote(word))).output().unwrap();
            assert_eq!(String::from_utf8_lossy(&out.stdout), word);
        }
    }

    #[test]
    fn a_sessions_name_has_no_mark_tmux_refuses_and_is_its_own() {
        assert_eq!(session_name("칩 v1.2: \"top\"", &[]), "칩 v1_2_ \"top\"");
        assert_eq!(session_name("작업 1", &["작업 1", "작업 1 2", "작업"]), "작업 1 3");
    }
}
