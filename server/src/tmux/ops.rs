//! Changes to sessions and windows, and sending text into a pane.

use super::ids::{PaneId, SessionId, WindowId};
use super::{Result, Tmux};

/// Claude Code inside tmux draws pictures only when tmux names a terminal outside that can,
/// and tmux names none for labdeck's control client. This tells it to draw them anyway, as
/// kitty graphics that labdeck takes out of the output and the page draws
/// (`super::graphics`). A terminal attached by hand that cannot draw them shows the
/// placeholders as blank cells.
pub const PICTURES: &str = "CLAUDE_CODE_FORCE_TERMINAL_IMAGES=1";

/// tmux can reply after fork but before the child changes directory and runs the shell.
/// During that gap the pane reports the tmux server's folder. A second window opened
/// immediately would inherit it. Use the two pids printed by -P, without another tmux
/// call. Keep the new ids even if /proc is inaccessible or the child has already gone.
pub(crate) async fn started(reply: &str) -> &str {
    let reply = reply.trim();
    let Some((pids, ids)) = reply.split_once(':') else { return reply };
    let Some((server, pane)) = pids.split_once(' ') else { return ids };
    let (Ok(server), Ok(pane)) = (server.parse::<u32>(), pane.parse::<u32>()) else { return ids };
    let Ok(tmux) = std::fs::read_link(format!("/proc/{server}/exe")) else { return ids };
    let child = format!("/proc/{pane}/exe");
    for ms in [1, 2, 4, 8, 16, 32, 64, 128] {
        if std::fs::read_link(&child).as_ref().ok() != Some(&tmux) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(ms)).await;
    }
    ids
}

pub async fn new_session(tmux: &Tmux, name: &str, path: &str) -> Result<SessionId> {
    let (name, path) = (plain(name), plain(path));
    let args = ["new-session", "-d", "-P", "-F", "#{pid} #{pane_pid}:#{session_id}", "-e", PICTURES, "-s", &name, "-c", &path];
    let out = match tmux.run(&args).await {
        // tmux before 3.2 has no -e here; the session is made without it.
        Err(super::TmuxError::Failed(error)) if error.contains("unknown option") => {
            tmux.run(&[&args[..5], &args[7..]].concat()).await?
        }
        other => other?,
    };
    started(&out).await.parse().map_err(super::TmuxError::Failed)
}

/// tmux reads names and folders as formats, where `#` begins something, and takes a `;` at the
/// end of a word for the end of the command.
pub fn plain(text: &str) -> String {
    let text = text.replace('#', "##");
    text.strip_suffix(';').map(|rest| format!("{rest}\\;")).unwrap_or(text)
}

pub async fn rename_session(tmux: &Tmux, session: &SessionId, name: &str) -> Result<()> {
    tmux.run(&["rename-session", "-t", session.as_str(), "--", &plain(name)]).await.map(drop)
}

pub async fn kill_session(tmux: &Tmux, session: &SessionId) -> Result<()> {
    tmux.run(&["kill-session", "-t", session.as_str()]).await.map(drop)
}

pub async fn pane_path(tmux: &Tmux, pane: &PaneId) -> Result<String> {
    let out = tmux.run(&["display-message", "-p", "-t", pane.as_str(), "#{pane_current_path}"]).await?;
    Ok(out.trim_end_matches('\n').to_string())
}

pub async fn new_window(tmux: &Tmux, session: &SessionId, path: Option<&str>) -> Result<WindowId> {
    let (target, path) = (format!("{session}:"), path.map(plain));
    let mut args = vec!["new-window", "-P", "-F", "#{pid} #{pane_pid}:#{window_id}", "-e", PICTURES, "-t", &target];
    if let Some(path) = &path {
        args.extend(["-c", path]);
    }
    let out = tmux.run(&args).await?;
    started(&out).await.parse().map_err(super::TmuxError::Failed)
}

pub async fn rename_window(tmux: &Tmux, window: &WindowId, name: &str) -> Result<()> {
    tmux.run(&["rename-window", "-t", window.as_str(), "--", &plain(name)]).await.map(drop)
}

pub async fn kill_window(tmux: &Tmux, window: &WindowId) -> Result<()> {
    tmux.run(&["kill-window", "-t", window.as_str()]).await.map(drop)
}

pub async fn kill_pane(tmux: &Tmux, pane: &PaneId) -> Result<()> {
    tmux.run(&["kill-pane", "-t", pane.as_str()]).await.map(drop)
}

/// Puts text into the pane the way a terminal paste does, so newlines inside
/// it do not submit anything by themselves in programs that support pasting.
pub async fn paste(tmux: &Tmux, pane: &PaneId, text: &str) -> Result<()> {
    let buffer = format!("labdeck-{}", hex::encode(rand::random::<[u8; 6]>()));
    tmux.run_with_stdin(&["load-buffer", "-b", &buffer, "-"], Some(text.as_bytes())).await?;
    let pasted = tmux.run(&["paste-buffer", "-p", "-d", "-b", &buffer, "-t", pane.as_str()]).await;
    if pasted.is_err() {
        let _ = tmux.run(&["delete-buffer", "-b", &buffer]).await;
    }
    pasted.map(drop)
}

/// Sends one named key, such as `Enter`, `Escape` or `BTab`, to the program in the pane. In a
/// terminal that is scrolled back tmux would take the key for its copy mode, so that ends first.
pub async fn send_key(tmux: &Tmux, pane: &PaneId, key: &str) -> Result<()> {
    let end = format!("send-keys -t {pane} -X cancel");
    tmux.run(&["if-shell", "-F", "-t", pane.as_str(), "#{pane_in_mode}", &end, ";", "send-keys", "-t", pane.as_str(), key]).await.map(drop)
}

/// What tmux copied within the last few seconds (a drag over a pane with the mouse on, a copy
/// in copy mode), so the device that made it can have it in its own clipboard as well.
pub async fn just_copied(tmux: &Tmux, now: i64) -> Option<String> {
    const JUST: i64 = 5;
    let listed = tmux.run(&["list-buffers", "-F", "#{buffer_created} #{buffer_name}"]).await.ok()?;
    let (made, name) = listed
        .lines()
        .filter_map(|line| line.split_once(' '))
        .filter_map(|(made, name)| Some((made.parse::<i64>().ok()?, name)))
        // tmux lists the newest first.
        .find(|(_, name)| !name.starts_with("labdeck-"))?;
    if now - made > JUST {
        return None;
    }
    let text = tmux.run(&["show-buffer", "-b", name]).await.ok()?;
    // A line copied whole ends in a newline, which pasted into a shell would run it.
    Some(text.strip_suffix('\n').unwrap_or(&text).to_string())
}
