//! Reading what Claude Code writes under `~/.claude`.

pub mod commands;
pub mod locate;
pub mod status;
pub mod transcript;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::UNIX_EPOCH;

use crate::app::AppState;
use crate::tmux::ids::PaneId;
use crate::tmux::list::{Agent, Snapshot};

use locate::{Located, PaneProcess};
use status::{Last, LastKind, State};

/// What is known about the Claude Code session in one pane.
#[derive(Debug, Clone)]
pub struct Info {
    pub located: Located,
    pub state: State,
    pub summary: String,
    /// When the transcript was last written to, in seconds since the epoch.
    pub since: i64,
}

struct Cached {
    len: u64,
    modified: i64,
    last: Last,
}

#[derive(Default)]
pub struct Claude {
    /// The last item of each transcript, kept until the file changes.
    tails: Mutex<HashMap<PathBuf, Cached>>,
    /// What the latest look at each pane found.
    panes: Mutex<HashMap<PaneId, Info>>,
}

pub struct PaneRef {
    pub id: PaneId,
    pub pid: u32,
    pub command: String,
    pub path: String,
}

impl Claude {
    /// The latest known session of a pane, without looking again.
    pub fn info(&self, pane: &PaneId) -> Option<Info> {
        self.panes.lock().unwrap_or_else(|p| p.into_inner()).get(pane).cloned()
    }

    fn last_item(&self, path: &PathBuf) -> (Last, i64) {
        let Ok(meta) = std::fs::metadata(path) else {
            return (Last { kind: LastKind::Nothing, summary: String::new() }, 0);
        };
        let modified = meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs() as i64);
        let mut tails = self.tails.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(cached) = tails.get(path) {
            if cached.len == meta.len() && cached.modified == modified {
                return (cached.last.clone(), modified);
            }
        }
        let items = transcript::read_tail(path, None, 1).map(|page| page.items).unwrap_or_default();
        let last = status::last_of(&items);
        tails.insert(path.clone(), Cached { len: meta.len(), modified, last: last.clone() });
        if tails.len() > 256 {
            tails.retain(|known, _| known.exists());
        }
        (last, modified)
    }
}

/// Looks at the given panes now. Panes without Claude Code are absent from the result.
pub async fn look(state: &AppState, panes: Vec<PaneRef>) -> HashMap<PaneId, Info> {
    let files = state.clone();
    let found = tokio::task::spawn_blocking(move || {
        let processes: Vec<PaneProcess<'_>> =
            panes.iter().map(|p| PaneProcess { pid: p.pid, command: &p.command, path: &p.path }).collect();
        let mut located = locate::agents(&files.config.claude_dir, &files.config.proc_dir, &processes);
        let mut found = Vec::new();
        for pane in &panes {
            if let Some(located) = located.remove(&pane.pid) {
                let (last, modified) = files.claude.last_item(&located.transcript);
                found.push((pane.id.clone(), located, last, modified));
            }
        }
        found
    })
    .await
    .unwrap_or_default();

    let now = state.clock.now();
    let mut result = HashMap::new();
    for (pane, located, last, modified) in found {
        let quiet = now - modified;
        // The screen only matters for telling a permission prompt from a running tool.
        let menu = if last.kind == LastKind::ToolPending && quiet > 5 {
            let screen = state.tmux.run(&["capture-pane", "-p", "-t", pane.as_str()]).await.unwrap_or_default();
            status::has_menu(&screen)
        } else {
            false
        };
        let decided = status::decide(last.kind, quiet, located.status.as_deref(), menu);
        result.insert(pane, Info { located, state: decided, summary: last.summary, since: modified });
    }
    result
}

/// Fills in the `agent` field of every pane that runs Claude Code.
pub async fn annotate(state: &AppState, snapshot: &mut Snapshot) {
    let mut panes = Vec::new();
    for session in &snapshot.sessions {
        for window in &session.windows {
            for pane in &window.panes {
                panes.push(PaneRef { id: pane.id.clone(), pid: pane.pid, command: pane.command.clone(), path: pane.path.clone() });
            }
        }
    }
    let found = look(state, panes).await;
    for session in &mut snapshot.sessions {
        for window in &mut session.windows {
            for pane in &mut window.panes {
                pane.agent = found.get(&pane.id).map(|info| Agent {
                    kind: "claude",
                    state: info.state.as_str(),
                    summary: info.summary.clone(),
                    since: info.since,
                });
            }
        }
    }
    *state.claude.panes.lock().unwrap_or_else(|p| p.into_inner()) = found;
}

/// Looks at one pane now, for requests that must not act on stale information.
pub async fn inspect(state: &AppState, pane: &PaneId) -> Option<Info> {
    let format = "#{pane_pid}\x1f#{pane_current_command}\x1f#{pane_current_path}";
    let out = state.tmux.run(&["display-message", "-p", "-t", pane.as_str(), format]).await.ok()?;
    let out = crate::tmux::separated(&out);
    let mut fields = out.trim_end_matches('\n').split('\x1f');
    let reference = PaneRef {
        id: pane.clone(),
        pid: fields.next()?.parse().ok()?,
        command: fields.next()?.to_string(),
        path: fields.next()?.to_string(),
    };
    let info = look(state, vec![reference]).await.remove(pane);
    let mut known = state.claude.panes.lock().unwrap_or_else(|p| p.into_inner());
    match &info {
        Some(info) => known.insert(pane.clone(), info.clone()),
        None => known.remove(pane),
    };
    info
}
