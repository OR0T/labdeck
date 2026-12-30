//! The terminal of a workspace: its tmux session, the shells in it, and text put into them.

use std::path::Path;
use std::time::{Duration, Instant};

use crate::tmux::ids::{PaneId, SessionId};
use crate::tmux::list::{self, Snapshot};
use crate::tmux::ops::{self, plain};
use crate::tmux::{Result, Tmux, TmuxError};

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
    let mut args = vec!["new-session", "-d", "-P", "-F", "#{pid} #{pane_pid}:#{session_id} #{pane_id}", "-n", "terminal", "-s", &name, "-c", &folder, "-e", ops::PICTURES];
    for pair in &pairs {
        args.extend(["-e", pair]);
    }
    let made = tmux.run(&args).await?;
    let (session, pane) = ops::started(&made).await.split_once(' ').ok_or(()).map_err(failed)?;
    let (session, pane): (SessionId, PaneId) = (session.parse().map_err(failed)?, pane.parse().map_err(failed)?);
    // Whoever attaches, labdeck's own readers too, would give the session their own DISPLAY.
    let id = session.as_str();
    tmux.run(&["set-option", "-t", id, "update-environment", "", ";", "set-option", "-t", id, "@labdeck_workspace", workspace]).await?;
    set_env(tmux, &session, env).await?;
    mark(tmux, &pane, "terminal", &env.display).await
}

/// Opens a window with a shell in the workspace's session, for its terminal or its agent.
pub async fn new_window(tmux: &Tmux, session: &SessionId, part: &str, folder: &str, display: &str) -> Result<(PaneId, u32)> {
    let (target, folder) = (format!("{session}:"), plain(folder));
    let name = if part == "starting" { "agent" } else { part };
    let made = tmux.run(&["new-window", "-d", "-P", "-F", "#{pid} #{pane_pid}:#{pane_id} #{pane_pid}", "-n", name, "-e", ops::PICTURES, "-c", &folder, "-t", &target]).await?;
    let mut fields = ops::started(&made).await.split_whitespace();
    let pane: PaneId = fields.next().unwrap_or_default().parse().map_err(failed)?;
    let Some(pid) = fields.next().and_then(|pid| pid.parse::<u32>().ok()).filter(|pid| *pid > 0) else {
        let _ = ops::kill_pane(tmux, &pane).await;
        return Err(failed(()));
    };
    // Once new-window succeeds, a failure in either set-option must not leak the pane.
    if let Err(error) = mark(tmux, &pane, part, display).await {
        discard(tmux, &pane, pid).await;
        return Err(error);
    }
    Ok((pane, pid))
}

/// Keep the check in the tmux command queue with the operation it guards.
/// Only simple command names may be used as literal tmux format operands.
fn same_job(place: &Place, part: &str) -> Option<String> {
    let command = &place.command;
    if command.is_empty() || !command.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-/+".contains(&b)) {
        return None;
    }
    Some(format!("#{{==:#{{pane_pid}} #{{@labdeck_part}} #{{pane_current_command}},{} {part} {command}}}", place.pid))
}

pub(super) async fn close_agent(tmux: &Tmux, place: &Place, prompt: Option<&Prompt>) -> Result<bool> {
    let Some(job) = same_job(place, "agent") else { return Ok(false) };
    kill_if_same(tmux, &place.pane, prompt.map_or(&job, |p| &p.guard)).await
}

async fn kill_if_same(tmux: &Tmux, pane: &PaneId, same: &str) -> Result<bool> {
    let kill = format!("kill-pane -t {pane}");
    let answer = tmux.run(&["if-shell", "-F", "-t", pane.as_str(), same, &kill, "display-message -p changed"]).await?;
    Ok(answer.trim().is_empty())
}

pub(super) async fn discard(tmux: &Tmux, pane: &PaneId, pid: u32) {
    let same = format!("#{{==:#{{pane_pid}},{pid}}}");
    if let Err(TmuxError::Failed(error)) = kill_if_same(tmux, pane, &same).await {
        tracing::warn!(%pane, %error, "could not remove provisional pane");
    }
}

/// The pane is the workspace's terminal no longer, but any other shell.
pub async fn unmark(tmux: &Tmux, pane: &PaneId) -> Result<()> {
    tmux.run(&["set-option", "-p", "-u", "-t", pane.as_str(), "@labdeck_part"]).await.map(drop)
}

/// Starts the shell of the pane anew where it was, with the session's environment as it is now.
pub async fn renew(tmux: &Tmux, pane: &PaneId, part: &str, display: &str) -> Result<()> {
    let folder = plain(&ops::pane_path(tmux, pane).await?);
    let target = pane.as_str();
    let made = tmux.run(&[
        "respawn-pane", "-k", "-t", target, "-c", &folder, ";",
        "display-message", "-p", "-t", target, "#{pid} #{pane_pid}:",
    ]).await?;
    ops::started(&made).await;
    mark(tmux, pane, part, display).await
}

pub async fn rename(tmux: &Tmux, session: &SessionId, name: &str) -> Result<()> {
    ops::rename_session(tmux, session, &free_name(tmux, name, Some(session)).await?).await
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
    part_at(snapshot, workspace, part, None)
}

/// During a switch both panes can be marked briefly. Never pick one by window order.
pub fn part_at(snapshot: &Snapshot, workspace: &str, part: &str, id: Option<&PaneId>) -> Option<Place> {
    let session = snapshot.sessions.iter().find(|session| session.workspace == workspace)?;
    let mut panes = session.windows.iter().flat_map(|window| window.panes.iter().map(move |pane| (window, pane)));
    let (window, pane) = panes.find(|(_, pane)| pane.part == part && !pane.dead && id.is_none_or(|id| id == &pane.id))?;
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

pub(super) struct Prompt {
    pub fingerprint: String,
    plain: bool,
    guard: String,
}

impl Prompt {
    pub(super) fn matches(&self, saved: Option<&str>) -> bool {
        // Older workspaces have no fingerprint. Only accept a bare shell
        // prompt there, not an arbitrary line ending in a prompt sign.
        saved.map_or(self.plain, |saved| saved == self.fingerprint)
    }
}

/// Compare the complete visible input with the empty prompt seen in the
/// newly created shell. Do not store the prompt or any terminal text.
pub(super) async fn agent_prompt(tmux: &Tmux, place: &Place, part: &str) -> Result<Option<Prompt>> {
    use sha2::{Digest, Sha256};
    let Some(job) = same_job(place, part) else { return Ok(None) };
    let pane = place.pane.as_str();
    let pos = "#{history_size} #{cursor_x} #{cursor_y} #{pane_height} #{alternate_on} #{pane_in_mode} #{pane_tty}";
    // The ordinary capture locates the cursor row. The joined one catches
    // input wrapping onto another row, including from the scrollback.
    let out = tmux.run(&[
        "display-message", "-p", "-t", pane, pos, ";", "capture-pane", "-p", "-t", pane,
        ";", "capture-pane", "-p", "-J", "-S", "-100", "-t", pane,
    ]).await?;
    let mut rows = out.lines();
    let position = rows.next().ok_or_else(|| failed(()))?;
    let fields: Vec<_> = position.split_whitespace().collect();
    let [_, x, y, height, "0", "0", tty] = fields[..] else { return Ok(None) };
    // A canonical reader with echo disabled may have invisible input.
    if tty_modes(tty).is_none_or(|m| m & (libc::ICANON | libc::ECHO) == libc::ICANON) {
        return Ok(None);
    }
    let y = y.parse::<usize>().map_err(failed)?;
    let height = height.parse::<usize>().map_err(failed)?;
    if y >= height { return Ok(None); }
    let line = rows.nth(y).unwrap_or_default().trim_end();
    if line.is_empty() || rows.by_ref().take(height - y - 1).any(|row| !row.trim().is_empty())
        || rows.filter(|row| !row.trim().is_empty()).next_back().map(str::trim_end) != Some(line)
    {
        return Ok(None);
    }
    let fingerprint = hex::encode(Sha256::digest(format!("{} {x} {line}", place.pid)));
    let plain = x == "2" && matches!(line, "$" | "#" | "%");
    let guard = format!("#{{&&:{job},#{{==:{pos},{position}}}}}");
    Ok(Some(Prompt { fingerprint, plain, guard }))
}

/// A shell takes keys a moment before it has drawn its prompt.
pub(super) async fn agent_prompt_within(tmux: &Tmux, place: &Place, part: &str, most: Duration) -> Result<Option<Prompt>> {
    let began = Instant::now();
    loop {
        let prompt = agent_prompt(tmux, place, part).await?;
        if prompt.is_some() || began.elapsed() >= most {
            return Ok(prompt);
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// Never clear a reused shell's input. Paste and Enter only if the same
/// shell is still at the position inspected above, in a single tmux request.
pub(super) async fn launch(tmux: &Tmux, proc: &Path, place: &Place, prompt: &Prompt, line: &str) -> Result<bool> {
    let pane = &place.pane;
    let buffer = format!("labdeck-{}", hex::encode(rand::random::<[u8; 6]>()));
    tmux.run_with_stdin(&["load-buffer", "-b", &buffer, "-"], Some(line.as_bytes())).await?;
    let send = format!("paste-buffer -p -d -b {buffer} -t {pane} ; send-keys -t {pane} Enter ; display-message -p sent");
    let pid = place.pid.to_string();
    let answer = if front(proc, &pid).as_ref() == Some(&pid) {
        tmux.run(&["if-shell", "-F", "-t", pane.as_str(), &prompt.guard, &send]).await
    } else {
        Ok(String::new())
    };
    if answer.as_ref().is_ok_and(|s| s.trim() == "sent") {
        return Ok(true);
    }
    let _ = tmux.run(&["delete-buffer", "-b", &buffer]).await;
    answer.map(|_| false)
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
    let edits = tty_modes(tty).is_some_and(|m| m & libc::ICANON == 0);
    edits || ["wait_woken", "n_tty_read"].contains(&read(&front, "wchan").trim())
}

fn tty_modes(tty: &str) -> Option<libc::tcflag_t> {
    use std::os::fd::AsRawFd;
    use std::os::unix::fs::OpenOptionsExt;
    let tty = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NOCTTY | libc::O_NONBLOCK).open(tty).ok()?;
    // SAFETY: the struct is only read after tcgetattr has filled it.
    let mut modes: libc::termios = unsafe { std::mem::zeroed() };
    (unsafe { libc::tcgetattr(tty.as_raw_fd(), &mut modes) } == 0).then(|| modes.c_lflag)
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
