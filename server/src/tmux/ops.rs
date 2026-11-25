//! Changes to sessions and windows, and sending text into a pane.

use super::ids::{PaneId, SessionId, WindowId};
use super::{Result, Tmux};

pub async fn new_session(tmux: &Tmux, name: &str, path: &str) -> Result<SessionId> {
    let out = tmux.run(&["new-session", "-d", "-P", "-F", "#{session_id}", "-s", name, "-c", path]).await?;
    out.trim().parse().map_err(super::TmuxError::Failed)
}

pub async fn kill_session(tmux: &Tmux, session: &SessionId) -> Result<()> {
    tmux.run(&["kill-session", "-t", session.as_str()]).await.map(drop)
}

pub async fn pane_path(tmux: &Tmux, pane: &PaneId) -> Result<String> {
    let out = tmux.run(&["display-message", "-p", "-t", pane.as_str(), "#{pane_current_path}"]).await?;
    Ok(out.trim_end_matches('\n').to_string())
}

pub async fn new_window(tmux: &Tmux, session: &SessionId, path: Option<&str>) -> Result<WindowId> {
    let target = format!("{session}:");
    let mut args = vec!["new-window", "-P", "-F", "#{window_id}", "-t", &target];
    if let Some(path) = path {
        args.extend(["-c", path]);
    }
    tmux.run(&args).await?.trim().parse().map_err(super::TmuxError::Failed)
}

pub async fn rename_window(tmux: &Tmux, window: &WindowId, name: &str) -> Result<()> {
    tmux.run(&["rename-window", "-t", window.as_str(), "--", name]).await.map(drop)
}

pub async fn kill_window(tmux: &Tmux, window: &WindowId) -> Result<()> {
    tmux.run(&["kill-window", "-t", window.as_str()]).await.map(drop)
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

/// Sends one named key, such as `Enter`, `Escape` or `BTab`.
pub async fn send_key(tmux: &Tmux, pane: &PaneId, key: &str) -> Result<()> {
    tmux.run(&["send-keys", "-t", pane.as_str(), key]).await.map(drop)
}
