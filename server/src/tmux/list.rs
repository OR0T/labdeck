//! Reads every session, window and pane in one tmux call.

use serde::Serialize;

use super::ids::{PaneId, SessionId, WindowId};
use super::{Result, Tmux, TmuxError};

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Snapshot {
    pub sessions: Vec<Session>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Session {
    pub id: SessionId,
    pub name: String,
    pub activity: i64,
    pub windows: Vec<Window>,
    /// The workspace of the Programs screen whose terminal session this is, or nothing.
    #[serde(skip)]
    pub workspace: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Window {
    pub id: WindowId,
    pub index: u32,
    pub name: String,
    pub active: bool,
    pub activity: i64,
    /// In cells.
    pub width: u32,
    pub height: u32,
    /// One pane fills the window for now (tmux's own zoom).
    pub zoomed: bool,
    pub panes: Vec<Pane>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Pane {
    pub id: PaneId,
    pub index: u32,
    pub command: String,
    pub path: String,
    pub width: u32,
    pub height: u32,
    /// Where the pane starts inside its window, in cells.
    pub left: u32,
    pub top: u32,
    pub active: bool,
    pub dead: bool,
    pub agent: Option<Agent>,
    /// Used to find what runs in the pane; never sent to the browser.
    #[serde(skip)]
    pub pid: u32,
    /// In a workspace: `terminal` or `agent`.
    #[serde(skip)]
    pub part: String,
    /// In a workspace: the `DISPLAY` its shell was started with.
    #[serde(skip)]
    pub display: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Agent {
    pub kind: &'static str,
    pub session_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub process_id: Option<String>,
    pub state: &'static str,
    /// One line about what it waits for or said last.
    pub summary: String,
    /// When its transcript was last written to.
    pub since: i64,
    /// How many commands it left running when its turn ended.
    pub background: usize,
}

// A separator that cannot appear in a tmux name; tmux prints it unchanged.
const SEP: char = '\x1f';
const FIELDS: [&str; 25] = [
    "session_id", "session_name", "session_activity", "window_id", "window_index", "window_name",
    "window_active", "window_activity", "pane_id", "pane_index", "pane_current_command",
    "pane_current_path", "pane_pid", "pane_width", "pane_height", "pane_active", "pane_dead",
    "pane_left", "pane_top", "window_width", "window_height", "window_zoomed_flag",
    "@labdeck_workspace", "@labdeck_part", "@labdeck_display",
];

pub fn format() -> String {
    FIELDS.iter().map(|f| format!("#{{{f}}}")).collect::<Vec<_>>().join(&SEP.to_string())
}

pub async fn snapshot(tmux: &Tmux) -> Result<Snapshot> {
    match tmux.run(&["list-panes", "-a", "-F", &format()]).await {
        Ok(text) => Ok(parse(&text)),
        Err(TmuxError::NoServer) => Ok(Snapshot::default()),
        Err(error) => Err(error),
    }
}

/// tmux lists panes grouped by session and window, in order, so rows only need appending.
pub fn parse(text: &str) -> Snapshot {
    let mut sessions: Vec<Session> = Vec::new();
    let text = super::separated(text);
    for line in text.lines() {
        let f: Vec<&str> = line.split(SEP).collect();
        if f.len() != FIELDS.len() {
            continue;
        }
        let (Ok(session_id), Ok(window_id), Ok(pane_id)) =
            (f[0].parse::<SessionId>(), f[3].parse::<WindowId>(), f[8].parse::<PaneId>())
        else {
            continue;
        };
        let number = |i: usize| f[i].parse::<u32>().unwrap_or(0);
        let pane = Pane {
            id: pane_id,
            index: number(9),
            command: f[10].to_string(),
            path: f[11].to_string(),
            pid: number(12),
            width: number(13),
            height: number(14),
            left: number(17),
            top: number(18),
            active: f[15] == "1",
            dead: f[16] == "1",
            agent: None,
            part: f[23].to_string(),
            display: f[24].to_string(),
        };
        if sessions.last().is_none_or(|s| s.id != session_id) {
            sessions.push(Session {
                id: session_id,
                name: f[1].to_string(),
                activity: f[2].parse().unwrap_or(0),
                windows: Vec::new(),
                workspace: f[22].to_string(),
            });
        }
        let session = sessions.last_mut().expect("just pushed");
        if session.windows.last().is_none_or(|w| w.id != window_id) {
            session.windows.push(Window {
                id: window_id,
                index: number(4),
                name: f[5].to_string(),
                active: f[6] == "1",
                activity: f[7].parse().unwrap_or(0),
                width: number(19),
                height: number(20),
                zoomed: f[21] == "1",
                panes: Vec::new(),
            });
        }
        session.windows.last_mut().expect("just pushed").panes.push(pane);
    }
    Snapshot { sessions }
}
