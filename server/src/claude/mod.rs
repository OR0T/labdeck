//! The conversation shared by Claude Code and Codex panes.

pub mod codex;

pub mod commands;
pub mod locate;
pub mod menu;
pub mod overview;
pub mod reading;
pub mod status;
pub mod transcript;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant, UNIX_EPOCH};

use crate::app::AppState;
use crate::tmux::ids::PaneId;
use crate::tmux::list::{Agent, Snapshot};

use locate::{Located, PaneProcess};
use status::{Last, LastKind, State};

pub fn is_codex(path: &std::path::Path) -> bool {
    // A new Codex pane has no rollout until the first turn.
    path.as_os_str().is_empty() || path.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("rollout-") && n.ends_with(".jsonl"))
}

impl Info {
    pub fn kind(&self) -> &'static str {
        if self.located.process_id.is_some() { "codex" } else { "claude" }
    }
}

/// What is known about the session in one pane.
#[derive(Debug, Clone)]
pub struct Info {
    pub located: Located,
    pub state: State,
    pub summary: String,
    /// It asks whether its plan is good.
    pub plan: bool,
    /// When the transcript was last written to, in seconds since the epoch.
    pub since: i64,
}

const MAX_TAILS: usize = 128;
/// How long after a device read a talk its pushes may still begin there.
const JUST_READ: Duration = Duration::from_secs(30);

struct Cached {
    len: u64,
    modified: i64,
    last: Last,
    accessed: u64,
}

#[derive(Default)]
struct TailCache {
    clock: u64,
    entries: HashMap<PathBuf, Cached>,
}

#[derive(Default)]
pub struct Claude {
    /// The last item of each transcript, kept until the file changes, bounded by LRU.
    tails: Mutex<TailCache>,
    /// What the latest look at each pane found.
    panes: Mutex<HashMap<PaneId, Info>>,
    /// How far a device last read the talk of a pane, for the pushes that begin where it ended.
    read: Mutex<HashMap<(i64, PaneId), (PathBuf, u64, Instant)>>,
    /// What the agents screen has read, kept from one look to the next.
    pub overview: Mutex<overview::Kept>,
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

    /// A device read the talk of a pane up to `end` of this file.
    pub fn has_read(&self, device: i64, pane: &PaneId, path: PathBuf, end: u64) {
        let mut read = self.read.lock().unwrap_or_else(|p| p.into_inner());
        read.retain(|_, (_, _, at)| at.elapsed() < JUST_READ);
        read.insert((device, pane.clone()), (path, end, Instant::now()));
    }

    /// Where that was, if it was just now.
    pub fn just_read(&self, device: i64, pane: &PaneId) -> Option<(PathBuf, u64)> {
        let found = self.read.lock().unwrap_or_else(|p| p.into_inner()).remove(&(device, pane.clone()));
        found.filter(|(_, _, at)| at.elapsed() < JUST_READ).map(|(path, end, _)| (path, end))
    }

    fn last_item(&self, path: &PathBuf) -> (Last, i64) {
        let Ok(meta) = std::fs::metadata(path) else {
            return (Last { kind: LastKind::Nothing, summary: String::new() }, 0);
        };
        let modified = meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs() as i64);
        let len = meta.len();
        {
            let mut tails = self.tails.lock().unwrap_or_else(|p| p.into_inner());
            let tick = tails.clock.wrapping_add(1);
            if let Some(cached) = tails.entries.get_mut(path) {
                if cached.len == len && cached.modified == modified {
                    cached.accessed = tick;
                    let last = cached.last.clone();
                    tails.clock = tick;
                    return (last, modified);
                }
            }
        }
        // Read outside the cache lock so concurrent panes do not stall on one transcript.
        let last = if is_codex(path) {
            transcript::codex_last(path).unwrap_or_else(|_| status::last_of(&[]))
        } else {
            let items = transcript::read_tail(path, None, 1).map(|page| page.items).unwrap_or_default();
            status::last_of(&items)
        };
        let mut tails = self.tails.lock().unwrap_or_else(|p| p.into_inner());
        tails.clock = tails.clock.wrapping_add(1);
        let tick = tails.clock;
        if !tails.entries.contains_key(path) && tails.entries.len() >= MAX_TAILS {
            if let Some(oldest) = tails.entries.iter().min_by_key(|(_, c)| c.accessed).map(|(k, _)| k.clone()) {
                tails.entries.remove(&oldest);
            }
        }
        tails.entries.insert(path.clone(), Cached { len, modified, last: last.clone(), accessed: tick });
        (last, modified)
    }
}

/// Looks at the given panes now. Panes without a supported agent are absent from the result.
pub async fn look(state: &AppState, panes: Vec<PaneRef>) -> HashMap<PaneId, Info> {
    look_at(state, panes, false).await.0
}

/// The same, and the sessions that run in none of the panes.
pub async fn look_everywhere(state: &AppState, panes: Vec<PaneRef>) -> (HashMap<PaneId, Info>, Vec<Info>) {
    look_at(state, panes, true).await
}

async fn look_at(state: &AppState, panes: Vec<PaneRef>, everywhere: bool) -> (HashMap<PaneId, Info>, Vec<Info>) {
    let files = state.clone();
    let found = tokio::task::spawn_blocking(move || {
        let processes: Vec<PaneProcess<'_>> =
            panes.iter().map(|p| PaneProcess { pid: p.pid, command: &p.command, path: &p.path }).collect();
        let (mut located, mut outside) = locate::all(&files.config.claude_dir, &files.config.proc_dir, &processes);
        codex::find(&files.config, &processes, &mut located, everywhere.then_some(&mut outside));
        let mut found = Vec::new();
        for pane in &panes {
            if let Some(located) = located.remove(&pane.pid) {
                let (last, modified) = files.claude.last_item(&located.transcript);
                found.push((Some(pane.id.clone()), located, last, modified));
            }
        }
        for located in outside.into_iter().filter(|_| everywhere) {
            let (last, modified) = files.claude.last_item(&located.transcript);
            found.push((None, located, last, modified));
        }
        found
    })
    .await
    .unwrap_or_default();

    let mut inside = HashMap::new();
    let mut outside = Vec::new();
    for (pane, located, last, modified) in found {
        let info = judge(state, pane.as_ref(), located, last, modified).await;
        match pane {
            Some(pane) => {
                inside.insert(pane, info);
            }
            None => outside.push(info),
        }
    }
    (inside, outside)
}

async fn judge(state: &AppState, pane: Option<&PaneId>, located: Located, last: Last, modified: i64) -> Info {
    if located.process_id.is_some() {
        let screen = match pane {
            Some(pane) => state.tmux.run(&["capture-pane", "-p", "-t", pane.as_str()]).await.unwrap_or_default(),
            None => String::new(),
        };
        return codex::judge(located, last, modified, &screen);
    }
    let quiet = state.clock.now() - modified;
    let waits = located.status.as_deref() == Some("waiting");
    // The screen tells a permission prompt from a running tool, and what a question says.
    let screen = match pane {
        Some(pane) if waits || (matches!(last.kind, LastKind::ToolPending | LastKind::QuestionOpen) && quiet > 5) => {
            state.tmux.run(&["capture-pane", "-p", "-t", pane.as_str()]).await.unwrap_or_default()
        }
        _ => String::new(),
    };
    let menu = status::has_menu(&menu::under_box(&screen));
    let decided = status::waiting(located.status.as_deref(), located.waiting_for.as_deref())
        // Some other dialog, such as the one of /model: nothing may be typed into it.
        .or(waits.then_some(if menu { State::Permission } else { State::Question }))
        .unwrap_or_else(|| status::decide(last.kind, quiet, located.status.as_deref(), menu));
    let mut plan = decided == State::Permission && last.summary == "ExitPlanMode";
    let mut summary = last.summary;
    if waits && !matches!(last.kind, LastKind::ToolPending | LastKind::QuestionOpen) {
        // The transcript ends before what is asked.
        let asked = menu::parse(&screen);
        plan = asked.as_ref().is_some_and(|menu| menu.context.first().is_some_and(|line| line == "Ready to code?"));
        summary = asked.map_or(String::new(), |menu| match decided {
            State::Permission => menu.context.last().cloned().unwrap_or(menu.title),
            _ => menu.title,
        });
    }
    Info { located, state: decided, summary, plan, since: modified }
}

pub fn panes_of(snapshot: &Snapshot) -> Vec<PaneRef> {
    let windows = snapshot.sessions.iter().flat_map(|session| &session.windows);
    windows
        .flat_map(|window| &window.panes)
        .map(|pane| PaneRef { id: pane.id.clone(), pid: pane.pid, command: pane.command.clone(), path: pane.path.clone() })
        .collect()
}

/// Fills in the `agent` field of every pane with a supported agent.
pub async fn annotate(state: &AppState, snapshot: &mut Snapshot) {
    let found = look(state, panes_of(snapshot)).await;
    for session in &mut snapshot.sessions {
        for window in &mut session.windows {
            for pane in &mut window.panes {
                pane.agent = found.get(&pane.id).map(|info| Agent {
                    kind: info.kind(),
                    session_id: info.located.session_id.clone(),
                    process_id: info.located.process_id.clone(),
                    state: info.state.as_str(),
                    summary: info.summary.clone(),
                    since: info.since,
                    background: info.located.background,
                });
            }
        }
    }
    *state.claude.panes.lock().unwrap_or_else(|p| p.into_inner()) = found;
}

/// Looks at one pane now, for requests that must not act on stale information.
pub async fn inspect(state: &AppState, pane: &PaneId) -> Option<Info> {
    inspect_with_tty(state, pane).await.map(|(info, _)| info)
}

pub(crate) async fn inspect_with_tty(state: &AppState, pane: &PaneId) -> Option<(Info, PathBuf)> {
    let format = "#{pane_tty}\x1f#{pane_pid}\x1f#{pane_current_command}\x1f#{pane_current_path}";
    let out = state.tmux.run(&["display-message", "-p", "-t", pane.as_str(), format]).await.ok()?;
    let out = crate::tmux::separated(&out);
    let mut fields = out.trim_end_matches('\n').split('\x1f');
    let tty = PathBuf::from(fields.next()?);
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
    info.map(|agent| (agent, tty))
}
