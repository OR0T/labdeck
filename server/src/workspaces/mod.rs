//! The workspaces of the Programs screen: each has a terminal (a tmux session of its own), a
//! display where the tools started in it open their windows (`xpra`), and an agent beside the
//! owner when they start one.
//!
//! A workspace is a folder, `<state_dir>/xpra/w/<id>/`, with `workspace.json` and the display's
//! `session.json`. The terminal and the display live on when labdeck ends and are found again.

pub mod agent;
pub mod control;
pub mod display;
pub mod page;
pub mod service;
pub mod shell;

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::api::tmux::tmux_error;
use crate::app::AppState;
use crate::config::Config;
use crate::desk_tool;
use crate::error::ApiError;
use crate::events::Hub;
use crate::machine::processes::{self, Process};
use crate::tmux::ids::PaneId;
use crate::tmux::list::{self, Snapshot};
use crate::tmux::ops;
use crate::xpra::{self, ensure_private_dir, windows, write_private_file, Session, XpraAvailability};

use agent::{Agents, Kind};
use control::{Control, Typist};
use display::{Display, Phase};
use page::Page;
use service::Service;
use shell::{Env, Place};

/// The one shared session there was before workspaces, by the id it is asked for with. It lies in
/// the folder the workspaces' folders are in.
pub const OLD: &str = "old";
/// How long a shell may take to come to its prompt, with whatever its settings load.
const SHELL_WAIT: Duration = Duration::from_secs(30);
/// How long the list of processes is good for adding up memory.
const PROCESSES_KEPT: Duration = Duration::from_secs(5);
/// How long a labdeck that stops waits for its agents' actions. Its supervisor gives it 5 seconds.
const LEAVING: Duration = Duration::from_secs(3);

/// `workspace.json`
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Record {
    id: String,
    name: String,
    created_at: i64,
    /// Where its terminal was opened.
    folder: String,
    /// The agent started last.
    agent: Option<Kind>,
    /// The exact pane, even while both panes have their tmux marks. Older
    /// workspaces only have the mark.
    #[serde(default)]
    agent_pane: Option<PaneId>,
    #[serde(default)]
    agent_run: Option<agent::Running>,
    #[serde(default)]
    agent_prompt: Option<String>,
    /// The shell can be reused, even for the same kind of agent.
    #[serde(default)]
    generation: u64,
    /// The owner stopped the agent, which holds after a restart of labdeck too.
    #[serde(default)]
    paused: bool,
}

pub struct Workspace {
    pub id: String,
    dir: PathBuf,
    record: Mutex<Record>,
    pub control: Arc<Control>,
    pub display: Arc<Display>,
    /// What an agent uses the windows and the terminal with.
    tool: Arc<Service>,
    /// Held while its terminal, its agent or its name is changed.
    busy: tokio::sync::Mutex<()>,
    closed: AtomicBool,
}

impl Workspace {
    fn record(&self) -> MutexGuard<'_, Record> {
        self.record.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Changes `workspace.json`.
    fn note(&self, change: impl FnOnce(&mut Record)) -> Result<(), ApiError> {
        let mut record = self.record();
        let mut next = record.clone();
        change(&mut next);
        self.save(&next)?;
        *record = next;
        Ok(())
    }

    fn save(&self, record: &Record) -> Result<(), ApiError> {
        write_private_file(&self.dir.join("workspace.json"), json!(record).to_string().as_bytes())
            .map_err(|_| ApiError::internal("작업 공간을 저장하지 못했습니다."))
    }

    /// Pause can change concurrently. Restore only the agent, keeping the old
    /// pane reachable in memory even if the disk also fails during rollback.
    fn restore_agent(&self, previous: &Record) -> Result<(), ApiError> {
        let mut record = self.record();
        record.agent = previous.agent;
        record.agent_pane = previous.agent_pane.clone();
        record.agent_run = previous.agent_run;
        record.agent_prompt = previous.agent_prompt.clone();
        record.generation = previous.generation;
        self.save(&record)
    }

    /// The workspace, for one change at a time; not when it was closed meanwhile.
    async fn take(&self) -> Result<tokio::sync::MutexGuard<'_, ()>, ApiError> {
        let one = self.busy.lock().await;
        if self.closed.load(Ordering::SeqCst) {
            return Err(gone());
        }
        Ok(one)
    }

    /// Where a shell is opened: the folder as noted, or the home when it is gone.
    fn folder(&self, config: &Config) -> String {
        there(self.record().folder.clone(), config)
    }
}

/// A workspace with its terminal and its agent.
type Looked = (String, Option<Place>, Option<Place>);

pub struct Workspaces {
    hub: Arc<Hub>,
    all: Mutex<BTreeMap<String, Arc<Workspace>>>,
    /// The old shared session, until it ends.
    old: Arc<Display>,
    /// The display number each has, by id: its own also while its display is off, because the
    /// shells in its terminal were started with it.
    numbers: Mutex<BTreeMap<String, u32>>,
    /// Held while one is made, so that two do not get one name.
    making: tokio::sync::Mutex<()>,
    agents: Agents,
    processes: Mutex<Option<(Instant, Arc<Vec<Process>>)>>,
    /// What the pages were last told of the workspaces' panes.
    looked: Mutex<Vec<Looked>>,
}

fn gone() -> ApiError {
    ApiError::not_found("이미 닫혔거나 없는 작업 공간입니다.")
}

/// Does the work to its end, also when the page that asked goes away.
async fn to_the_end<T: Send + 'static>(work: impl std::future::Future<Output = Result<T, ApiError>> + Send + 'static) -> Result<T, ApiError> {
    tokio::spawn(work).await.map_err(|_| ApiError::internal("작업을 완료하지 못했습니다."))?
}

fn there(folder: String, config: &Config) -> String {
    if Path::new(&folder).is_dir() { folder } else { config.home.display().to_string() }
}

/// A folder the owner named, or none.
fn named_folder(folder: Option<String>) -> Result<Option<String>, ApiError> {
    let folder = folder.map(|folder| folder.trim().to_string()).filter(|folder| !folder.is_empty());
    if folder.as_ref().is_some_and(|folder| !Path::new(folder).is_absolute() || !Path::new(folder).is_dir()) {
        return Err(ApiError::bad_request("bad_path", "그 폴더가 없습니다. 전체 경로로 적어 주세요."));
    }
    Ok(folder)
}

/// A line for the shell's prompt: one line, with nothing in it that would act by itself.
pub fn check_line(line: &str) -> Result<(), ApiError> {
    if line.trim().is_empty() || line.chars().count() > 4000 || line.chars().any(char::is_control) {
        return Err(ApiError::bad_request("bad_line", "명령은 한 줄로 적어 주세요."));
    }
    Ok(())
}

pub fn check_name(name: &str) -> Result<String, ApiError> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 64 || name.chars().any(char::is_control) {
        return Err(ApiError::bad_request("bad_name", "이름은 1~64자 사이여야 합니다."));
    }
    Ok(name.to_string())
}

impl Workspaces {
    /// Reads the workspaces there are; `resume` finds what of them still runs.
    pub fn load(config: &Config, hub: &Arc<Hub>) -> Workspaces {
        let root = xpra::runtime_dir(config);
        let old = Arc::new(Display::new(root.clone(), hub.clone()));
        let mut numbers: BTreeMap<String, u32> = Session::read(&root).filter(Session::runs).and_then(|session| session.number()).map(|number| (OLD.to_string(), number)).into_iter().collect();
        let mut all = BTreeMap::new();
        for dir in std::fs::read_dir(root.join("w")).into_iter().flatten().flatten().map(|entry| entry.path()) {
            let read = std::fs::read(dir.join("workspace.json")).ok().and_then(|text| serde_json::from_slice::<Record>(&text).ok());
            let Some(record) = read.filter(|record| dir.file_name().is_some_and(|name| name == record.id.as_str())) else {
                tracing::warn!("no workspace can be read in {}", dir.display());
                continue;
            };
            numbers.extend(Session::read(&dir).and_then(|session| session.number()).map(|number| (record.id.clone(), number)));
            let workspace = Workspace::new(dir, record, hub);
            all.insert(workspace.id.clone(), Arc::new(workspace));
        }
        Workspaces {
            hub: hub.clone(),
            all: Mutex::new(all),
            old,
            numbers: Mutex::new(numbers),
            making: tokio::sync::Mutex::default(),
            agents: Agents::default(),
            processes: Mutex::default(),
            looked: Mutex::default(),
        }
    }

    fn all(&self) -> MutexGuard<'_, BTreeMap<String, Arc<Workspace>>> {
        self.all.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn numbers(&self) -> MutexGuard<'_, BTreeMap<String, u32>> {
        self.numbers.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn get(&self, id: &str) -> Result<Arc<Workspace>, ApiError> {
        self.all().get(id).cloned().ok_or_else(gone)
    }

    /// The ids a page can have a display open under.
    pub fn ids(&self) -> Vec<String> {
        self.all().keys().cloned().chain([OLD.to_string()]).collect()
    }

    pub fn display(&self, id: &str) -> Option<Arc<Display>> {
        if id == OLD {
            return Some(self.old.clone());
        }
        self.get(id).ok().map(|workspace| workspace.display.clone())
    }

    /// The owner's hands are on the tool's window of this workspace.
    pub fn used(&self, id: &str) {
        if let Ok(workspace) = self.get(id) {
            workspace.control.used();
        }
    }

    /// A page connects to the display. None for the old session, where no agent is.
    pub fn page(&self, id: &str) -> Option<Page> {
        self.get(id).ok().map(|workspace| Page::new(workspace.control.clone(), workspace.tool.clone()))
    }

    /// Whose terminal the pane is, for noticing that the owner types there.
    pub async fn terminal_at(&self, tmux: &crate::tmux::Tmux, proc_dir: &Path, pane: &PaneId) -> Option<Typist> {
        let told = tmux.run(&["display-message", "-p", "-t", pane.as_str(), "#{@labdeck_part} #{pane_pid} #{@labdeck_workspace}"]).await.ok()?;
        let (shell, id) = told.trim().strip_prefix("terminal ")?.split_once(' ')?;
        self.get(id).ok().map(|workspace| Typist { control: workspace.control.clone(), proc_dir: proc_dir.to_path_buf(), shell: shell.to_string() })
    }

    /// Gives the workspace a display number nobody has.
    fn number_for(&self, config: &Config, id: &str) -> Result<u32, String> {
        let mut numbers = self.numbers();
        let number = xpra::free_number(config, |number| numbers.values().any(|taken| *taken == number)).ok_or("사용 가능한 X11 디스플레이 번호가 없습니다.")?;
        numbers.insert(id.to_string(), number);
        Ok(number)
    }

    /// Told of every listing of tmux: the pages hear of a terminal or an agent that came or went.
    pub fn look(&self, hub: &Hub, snapshot: &Snapshot) {
        let ids: Vec<String> = self.all().keys().cloned().collect();
        let now: Vec<_> = ids
            .into_iter()
            .map(|id| {
                // What runs in the terminal changes all the time and is not told here.
                let terminal = shell::part_of(snapshot, &id, "terminal").map(|place| Place { command: String::new(), ..place });
                let agent = shell::part_of(snapshot, &id, "agent");
                (id, terminal, agent)
            })
            .collect();
        let mut looked = self.looked.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if *looked != now {
            *looked = now;
            hub.programs();
        }
    }

    /// The agents there are, for the page. The first time the owner's shell is asked where they
    /// are, which can take seconds, and the page is told when it has answered.
    pub fn agents(state: &AppState) -> HashMap<&'static str, PathBuf> {
        let known = state.workspaces.agents.known();
        let state = state.clone();
        tokio::spawn(async move {
            if state.workspaces.agents.learn(&state.config.account).await {
                state.hub.programs();
            }
        });
        known
    }

    /// Every process, as it was at most some seconds ago.
    async fn processes(&self, config: &Config) -> Arc<Vec<Process>> {
        let kept = || self.processes.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some((_, processes)) = kept().as_ref().filter(|(at, _)| at.elapsed() < PROCESSES_KEPT) {
            return processes.clone();
        }
        let proc_dir = config.proc_dir.clone();
        let read = Arc::new(tokio::task::spawn_blocking(move || processes::read(&proc_dir)).await.unwrap_or_default());
        *kept() = Some((Instant::now(), read.clone()));
        read
    }
}

impl Workspace {
    fn new(dir: PathBuf, record: Record, hub: &Arc<Hub>) -> Workspace {
        Workspace {
            id: record.id.clone(),
            control: Arc::new(Control::new(hub.clone(), record.paused)),
            display: Arc::new(Display::new(dir.clone(), hub.clone())),
            tool: Arc::default(),
            dir,
            record: Mutex::new(record),
            busy: tokio::sync::Mutex::default(),
            closed: AtomicBool::new(false),
        }
    }

    fn env(&self, number: Option<u32>) -> (String, PathBuf) {
        (number.map(|number| format!(":{number}")).unwrap_or_default(), self.dir.join("xauthority"))
    }
}

/// Whether there is an xpra. It is asked for its version once, on a thread that may wait for it.
pub async fn availability(state: &AppState) -> Result<XpraAvailability, ApiError> {
    let (config, xpra) = (state.config.clone(), state.xpra.clone());
    tokio::task::spawn_blocking(move || xpra.availability(&config)).await.map_err(|_| ApiError::internal("xpra 상태를 확인하지 못했습니다."))
}

/// Finds what runs since before labdeck was started. Call once, inside the runtime.
pub fn resume(state: &AppState) {
    let old = state.workspaces.old.clone();
    tokio::spawn(async move {
        let _one = old.busy.lock().await;
        if let Some(session) = old.resume().await {
            old.on(session);
        }
    });
    let all: Vec<_> = state.workspaces.all().values().cloned().collect();
    for workspace in all {
        let state = state.clone();
        tokio::spawn(async move {
            let _one = workspace.display.busy.lock().await;
            if workspace.closed.load(Ordering::SeqCst) {
                return;
            }
            if let Some(session) = workspace.display.resume().await {
                open_display(&state, &workspace, session).await;
            }
        });
    }
}

/// Lets the pages to a display that is ready, and an agent before them: what a labdeck that was
/// killed left pressed for an agent is let go then, and must not be a button of the owner's.
async fn open_display(state: &AppState, workspace: &Workspace, session: Session) {
    serve_tool(state, workspace, &session, true).await;
    workspace.display.on(session.clone());
    // Another terminal that was opened meanwhile did not find the display on.
    serve_tool(state, workspace, &session, false).await;
}

async fn terminal_pane(state: &AppState, workspace: &Workspace) -> String {
    let snapshot = list::snapshot(&state.tmux).await.unwrap_or_default();
    shell::part_of(&snapshot, &workspace.id, "terminal").map(|place| place.pane.as_str().to_string()).unwrap_or_default()
}

/// Tells the tool part of another terminal, whatever becomes of the display.
async fn serve_terminal(state: &AppState, workspace: &Workspace) {
    let now = async |served: Option<desk_tool::Workspace>| {
        let (served, pane) = (served?, terminal_pane(state, workspace).await);
        (served.pane != pane).then_some(desk_tool::Workspace { pane, ..served })
    };
    workspace.tool.start(workspace.control.clone(), now).await;
}

/// Hands the workspace to the tool part, as it is now: on `fresh` in any case, else when its
/// terminal is another one.
async fn serve_tool(state: &AppState, workspace: &Workspace, session: &Session, fresh: bool) {
    let (Some(display), Some(xpra)) = (session.number(), availability(state).await.ok().and_then(|xpra| xpra.path)) else { return };
    let now = async |served: Option<desk_tool::Workspace>| {
        let pane = terminal_pane(state, workspace).await;
        (fresh || served.is_none_or(|served| served.pane != pane)).then(|| desk_tool::Workspace {
            folder: workspace.dir.clone(),
            display,
            xauthority: session.xauthority.clone(),
            xpra: xpra.into(),
            xpra_socket: session.socket.clone(),
            tmux: state.tmux.bin.clone(),
            tmux_socket: state.tmux.socket.clone(),
            pane,
        })
    };
    workspace.tool.start(workspace.control.clone(), now).await;
}

/// Ends what agents do just now, for a labdeck that stops: a button held for one is let go.
pub async fn leave(state: &AppState) {
    let all: Vec<_> = state.workspaces.all().values().cloned().collect();
    let left = futures_util::future::join_all(all.iter().map(|workspace| workspace.tool.stop()));
    let _ = tokio::time::timeout(LEAVING, left).await;
}

/// Starts the display at the number the workspace has, unless it is on or starting. `first`: the
/// terminal was opened with it just now, and must not keep the number when nothing comes of it.
fn start_display(state: &AppState, workspace: &Arc<Workspace>, number: u32, first: bool) {
    if !workspace.display.begin() {
        return;
    }
    let (state, workspace) = (state.clone(), workspace.clone());
    tokio::spawn(async move {
        let _one = workspace.display.busy.lock().await;
        if workspace.closed.load(Ordering::SeqCst) {
            return;
        }
        // Asked here first, where it may take its time.
        let _ = availability(&state).await;
        if let Some(session) = workspace.display.start(&state, number).await {
            open_display(&state, &workspace, session).await;
        } else if first {
            state.workspaces.numbers().remove(&workspace.id);
            if let Err(error) = without_display(&state, &workspace).await {
                tracing::warn!(%error, "cannot take a dead display from a terminal");
            }
        }
        state.hub.programs();
    });
}

/// The terminal's shell was started with a display that did not come up: it is started again
/// without one, unless something runs in it already.
async fn without_display(state: &AppState, workspace: &Workspace) -> crate::tmux::Result<()> {
    let snapshot = list::snapshot(&state.tmux).await?;
    let Some(place) = shell::part_of(&snapshot, &workspace.id, "terminal") else { return Ok(()) };
    let (display, xauthority) = workspace.env(None);
    shell::set_env(&state.tmux, &place.session, &Env { display, xauthority: &xauthority, folder: &workspace.dir }).await?;
    let children = processes::read(&state.config.proc_dir).iter().any(|process| process.parent == place.pid);
    if !place.busy(&state.config.proc_dir) && !children {
        shell::renew(&state.tmux, &place.pane, "terminal", "").await?;
    }
    Ok(())
}

/// Makes a workspace: its terminal is there when this returns, its display some seconds later.
pub async fn create(state: &AppState, folder: Option<String>, line: Option<String>) -> Result<Arc<Workspace>, ApiError> {
    let folder = named_folder(folder)?.unwrap_or_else(|| state.config.home.display().to_string());
    if let Some(line) = &line {
        check_line(line)?;
    }
    let state = state.clone();
    to_the_end(async move { make(&state, folder, line).await }).await
}

async fn make(state: &AppState, folder: String, line: Option<String>) -> Result<Arc<Workspace>, ApiError> {
    let workspaces = &state.workspaces;
    let _one = workspaces.making.lock().await;
    let id = hex::encode(rand::random::<[u8; 4]>());
    let dir = xpra::runtime_dir(&state.config).join("w").join(&id);
    for dir in [dir.ancestors().nth(2).unwrap_or(&dir), dir.parent().unwrap_or(&dir), &dir] {
        ensure_private_dir(dir).map_err(|_| ApiError::internal("작업 공간의 폴더를 만들지 못했습니다."))?;
    }
    let name = {
        let all = workspaces.all();
        (1..).map(|n| format!("작업 {n}")).find(|name| all.values().all(|other| other.record().name != *name)).expect("numbers do not end")
    };
    let record = Record {
        id: id.clone(), name: name.clone(), created_at: state.clock.now(), folder: folder.clone(),
        agent: None, agent_pane: None, agent_run: None, agent_prompt: None, generation: 0, paused: false,
    };
    let workspace = Arc::new(Workspace::new(dir, record, &workspaces.hub));

    // Without an xpra there is no use in a number.
    let availability = availability(state).await?;
    let number = if availability.available {
        workspaces.number_for(&state.config, &id)
    } else {
        Err(availability.reason.unwrap_or_else(|| "xpra를 사용할 수 없습니다.".into()))
    };
    let (display, xauthority) = workspace.env(number.as_ref().ok().copied());
    let made = shell::new_session(&state.tmux, &id, &name, &folder, &Env { display, xauthority: &xauthority, folder: &workspace.dir }).await;
    let noted = made.map_err(tmux_error).and_then(|()| workspace.note(|_| {}));
    if let Err(error) = noted {
        if let Some(session) = shell::session_of(&list::snapshot(&state.tmux).await.unwrap_or_default(), &id) {
            let _ = ops::kill_session(&state.tmux, &session).await;
        }
        workspaces.numbers().remove(&id);
        let _ = std::fs::remove_dir_all(&workspace.dir);
        return Err(error);
    }
    workspaces.all().insert(id, workspace.clone());
    match number {
        Ok(number) => start_display(state, &workspace, number, true),
        Err(why) => workspace.display.failed(why),
    }
    if let Some(line) = line {
        let (state, workspace) = (state.clone(), workspace.clone());
        tokio::spawn(async move { put_line(&state, &workspace, &line, SHELL_WAIT).await });
    }
    changed(state);
    Ok(workspace)
}

/// The tmux sessions or windows of a workspace are others now.
fn changed(state: &AppState) {
    state.hub.programs();
    state.hub.refresh();
    state.terminals.changed();
}

async fn place(state: &AppState, workspace: &Workspace, part: &str) -> Result<Option<Place>, ApiError> {
    let snapshot = list::snapshot(&state.tmux).await.map_err(tmux_error)?;
    let pane = if part == "agent" { workspace.record().agent_pane.clone() } else { None };
    Ok(shell::part_at(&snapshot, &workspace.id, part, pane.as_ref()))
}

/// Puts a line at the prompt of the workspace's terminal and leaves Enter to the owner.
pub async fn put_line(state: &AppState, workspace: &Workspace, line: &str, wait: Duration) -> Result<(), ApiError> {
    check_line(line)?;
    let _one = workspace.take().await?;
    let place = place(state, workspace, "terminal").await?.ok_or_else(closed_terminal)?;
    if !shell::prompt_within(&state.tmux, &state.config.proc_dir, &place.pane, wait).await {
        return Err(ApiError::conflict("not_at_prompt", "터미널에서 다른 프로그램이 돌고 있어 명령을 넣지 않았습니다."));
    }
    ops::paste(&state.tmux, &place.pane, line).await.map_err(tmux_error)
}

fn closed_terminal() -> ApiError {
    ApiError::conflict("terminal_closed", "터미널이 닫혀 있습니다. 새 터미널을 여세요.")
}

pub async fn rename(state: &AppState, workspace: &Workspace, name: &str) -> Result<(), ApiError> {
    let name = check_name(name)?;
    let _one = workspace.take().await?;
    let snapshot = list::snapshot(&state.tmux).await.map_err(tmux_error)?;
    if let Some(session) = shell::session_of(&snapshot, &workspace.id) {
        shell::rename(&state.tmux, &session, &name).await.map_err(tmux_error)?;
    }
    workspace.note(|record| record.name = name)?;
    changed(state);
    Ok(())
}

/// Starts a display that is off, at the number its terminal knows.
pub fn display_again(state: &AppState, workspace: &Arc<Workspace>) -> Result<(), ApiError> {
    if matches!(workspace.display.phase(), Phase::On | Phase::Starting) {
        return Ok(());
    }
    let had = state.workspaces.numbers().get(&workspace.id).copied();
    let number = match had {
        Some(number) if xpra::can_have(&workspace.dir, number) => number,
        Some(number) => {
            let why = format!("화면 번호 :{number}을 다른 프로그램이 쓰고 있습니다. 새 터미널을 여세요.");
            workspace.display.taken(why.clone());
            return Err(ApiError::conflict("display_taken", why));
        }
        None => fresh_number(state, workspace)?,
    };
    start_display(state, workspace, number, false);
    Ok(())
}

fn fresh_number(state: &AppState, workspace: &Workspace) -> Result<u32, ApiError> {
    state.workspaces.number_for(&state.config, &workspace.id).map_err(|why| {
        workspace.display.failed(why.clone());
        ApiError::conflict("no_display", why)
    })
}

/// Opens a terminal in place of one that was closed, or of one whose shell knows another display
/// than the workspace has. That one stays, as a window like any other.
pub async fn new_terminal(state: &AppState, workspace: &Arc<Workspace>) -> Result<(), ApiError> {
    let (state, workspace) = (state.clone(), workspace.clone());
    to_the_end(async move {
        let _one = workspace.take().await?;
        let had = state.workspaces.numbers().get(&workspace.id).copied();
        let phase = workspace.display.phase();
        let off = !matches!(phase, Phase::On | Phase::Starting);
        // A number that is lost is given up here, where a new shell learns the new one.
        let lost = phase == Phase::Taken || (off && had.is_some_and(|number| !xpra::can_have(&workspace.dir, number)));
        let number = match had.filter(|_| !lost) {
            Some(number) => Some(number),
            None if availability(&state).await?.available => Some(fresh_number(&state, &workspace)?),
            None => None,
        };
        let (display, xauthority) = workspace.env(number);
        let snapshot = list::snapshot(&state.tmux).await.map_err(tmux_error)?;
        let last = shell::part_of(&snapshot, &workspace.id, "terminal");
        if last.as_ref().is_some_and(|last| last.display == display) {
            return Err(ApiError::conflict("terminal_open", "터미널이 이미 열려 있습니다."));
        }
        let folder = last.as_ref().map_or_else(|| workspace.folder(&state.config), |last| there(last.path.clone(), &state.config));
        let env = Env { display: display.clone(), xauthority: &xauthority, folder: &workspace.dir };
        let made = match shell::session_of(&snapshot, &workspace.id) {
            Some(session) => async {
                shell::set_env(&state.tmux, &session, &env).await?;
                if let Some(last) = &last {
                    shell::unmark(&state.tmux, &last.pane).await?;
                }
                shell::new_window(&state.tmux, &session, "terminal", &folder, &display).await.map(drop)
            }
            .await,
            None => {
                let name = workspace.record().name.clone();
                shell::new_session(&state.tmux, &workspace.id, &name, &folder, &env).await
            }
        };
        made.map_err(tmux_error)?;
        serve_terminal(&state, &workspace).await;
        match number {
            Some(number) if off => start_display(&state, &workspace, number, false),
            _ => {
                if let Some(session) = workspace.display.session() {
                    serve_tool(&state, &workspace, &session, false).await;
                }
            }
        }
        changed(&state);
        Ok(())
    })
    .await
}

/// A confirmation is for this launch in this pane, also when another device uses the workspace.
fn agent_status(state: &AppState, place: &Place, record: &Record) -> (bool, String) {
    let shell = place.pid.to_string();
    let front = shell::front(&state.config.proc_dir, &shell).unwrap_or_default();
    let alive = !front.is_empty() && front != shell;
    let job = record.agent.filter(|_| alive).and_then(|kind| kind.foreground(&state.config.proc_dir, place.pid));
    let identity = job.map(agent::Running::version).unwrap_or(front);
    (alive, format!("{}-{}-{shell}-{identity}", record.generation, place.pane.as_str().trim_start_matches('%')))
}

/// Check the process again after any wait, including the new agent's startup.
fn check_running(state: &AppState, place: &Place, record: &Record, expected: &str) -> Result<(), ApiError> {
    let job = record.agent.and_then(|kind| kind.foreground(&state.config.proc_dir, place.pid));
    // Older records have neither a prompt nor a saved job. A new launch
    // which could not be verified must never adopt a later, same-named job.
    if job.is_none() || (record.agent_prompt.is_some() && record.agent_run != job) {
        return Err(ApiError::conflict("agent_changed", "AI 창에서 실행 중인 작업을 확인할 수 없습니다. 터미널에서 먼저 확인하세요."));
    }
    if agent_status(state, place, record).1 != expected {
        return Err(agent_changed());
    }
    Ok(())
}

fn agent_changed() -> ApiError {
    ApiError::conflict("agent_changed", "연결된 AI가 바뀌었습니다. 현재 상태를 확인하고 다시 선택해 주세요.")
}

fn start_failed() -> ApiError {
    ApiError::conflict("agent_start_failed", "새 AI가 실행 중인지 확인하지 못해 변경을 취소했습니다. 터미널에서 해당 AI의 설치와 실행을 확인해 주세요.")
}

fn input_pending() -> ApiError {
    ApiError::conflict("agent_input_pending", "AI 터미널의 빈 프롬프트를 확인하지 못했습니다. 입력을 복사하거나 직접 정리한 뒤 다시 시도하세요. 계속되면 셸에서 exit로 닫고 새로 시작하세요.")
}

/// Retiring the confirmed pane is the last fallible step. Check both ends
/// again after tmux setup and the disk write.
async fn retire(
    state: &AppState, previous: &Record, old: &Place, expected: &str, pane: &PaneId, running: agent::Running,
) -> Result<(), ApiError> {
    let snapshot = list::snapshot(&state.tmux).await.map_err(tmux_error)?;
    let current = |id| shell::part_at(&snapshot, &previous.id, "agent", Some(id));
    if current(pane).is_none_or(|new| !running.still_running(&state.config.proc_dir, new.pid)) {
        return Err(start_failed());
    }
    let old = current(&old.pane).ok_or_else(agent_changed)?;
    check_running(state, &old, previous, expected)?;
    close_agent_pane(state, &old, None).await
}

async fn close_agent_pane(state: &AppState, place: &Place, prompt: Option<&shell::Prompt>) -> Result<(), ApiError> {
    if !shell::close_agent(&state.tmux, place, prompt).await.map_err(tmux_error)? {
        return Err(agent_changed());
    }
    Ok(())
}

/// Starts an agent in the workspace, in a window of its own beside the terminal.
pub async fn start_agent(
    state: &AppState, workspace: &Arc<Workspace>, kind: Kind, folder: Option<String>, expected: Option<String>, replace: bool,
) -> Result<(), ApiError> {
    let folder = named_folder(folder)?;
    if !state.workspaces.agents.installed(&state.config.account).await.contains_key(kind.name()) {
        return Err(ApiError::conflict("no_agent", format!("서버에 {}가 없습니다.", kind.name())));
    }
    let (state, workspace) = (state.clone(), workspace.clone());
    to_the_end(async move {
        let _one = workspace.take().await?;
        let snapshot = list::snapshot(&state.tmux).await.map_err(tmux_error)?;
        let session = shell::session_of(&snapshot, &workspace.id).ok_or_else(closed_terminal)?;
        let previous = workspace.record().clone();
        let last = shell::part_at(&snapshot, &workspace.id, "agent", previous.agent_pane.as_ref());
        let (alive, version) = last.as_ref().map(|pane| agent_status(&state, pane, &previous)).unwrap_or((false, "none".into()));
        if expected.as_ref().is_some_and(|seen| seen != &version) || (replace && (!alive || expected.is_none())) {
            return Err(agent_changed());
        }
        if alive && !replace {
            return Err(ApiError::conflict("agent_running", "이 작업 공간에서 에이전트가 이미 돌고 있습니다."));
        }
        let replacing = last.as_ref().filter(|_| replace);
        if let Some(old) = replacing {
            check_running(&state, old, &previous, &version)?;
        }
        let terminal = shell::part_of(&snapshot, &workspace.id, "terminal").ok_or_else(closed_terminal)?;
        let folder = folder.unwrap_or_else(|| there(terminal.path, &state.config));
        let command = agent::command(kind, &agent::labdeck(), &workspace.dir).map_err(|_| ApiError::internal("에이전트의 설정을 저장하지 못했습니다."))?;
        let mut line = format!("cd {} && {command}", shell::quote(&folder));
        // A shell that is used again goes back where it was: most prompts name the folder, and the
        // next start or end here knows the empty prompt by how it looked before.
        if last.as_ref().is_some_and(|last| !replace && std::fs::canonicalize(&folder).ok() != std::fs::canonicalize(&last.path).ok()) {
            line += "; cd - >/dev/null";
        }
        check_line(&line)?;
        let fresh = replace || last.is_none();
        let (pane, pid) = match last.as_ref().filter(|_| !replace) {
            Some(last) => (last.pane.clone(), last.pid),
            None => {
                let number = state.workspaces.numbers().get(&workspace.id).copied();
                shell::new_window(&state.tmux, &session, "starting", &folder, &workspace.env(number).0).await.map_err(tmux_error)?
            }
        };
        let mut discard = fresh;
        let started = async {
            let wait = if fresh { SHELL_WAIT } else { Duration::from_secs(1) };
            if !shell::prompt_within(&state.tmux, &state.config.proc_dir, &pane, wait).await {
                return Err(ApiError::conflict("not_at_prompt", "에이전트 창의 셸이 준비되지 않았습니다. 잠시 뒤에 다시 해 보세요."));
            }
            // A prompt in a respawned pane or nested shell is not ours to type into.
            let ready = list::snapshot(&state.tmux).await.map_err(tmux_error)?;
            let part = if fresh { "starting" } else { "agent" };
            let target = shell::part_at(&ready, &workspace.id, part, Some(&pane)).ok_or_else(agent_changed)?;
            let shell_pid = pid.to_string();
            if target.pid != pid || shell::front(&state.config.proc_dir, &shell_pid).as_ref() != Some(&shell_pid) {
                return Err(agent_changed());
            }
            if shell::part_of(&ready, &workspace.id, "terminal").is_none() {
                return Err(closed_terminal());
            }
            let prompt = shell::agent_prompt_within(&state.tmux, &target, part, Duration::from_secs(1)).await.map_err(tmux_error)?.ok_or_else(input_pending)?;
            if !fresh && !prompt.matches(previous.agent_prompt.as_deref()) {
                return Err(input_pending());
            }
            if let Some(old) = replacing {
                check_running(&state, old, &previous, &version)?;
            }
            let save = |run| workspace.note(|record| {
                record.agent = Some(kind);
                record.agent_pane = Some(pane.clone());
                record.agent_prompt = Some(prompt.fingerprint.clone());
                record.agent_run = run;
                record.generation = previous.generation.wrapping_add(1);
            });
            // A reused shell is the owner's. Reserve its new kind and generation
            // before sending anything: it cannot be discarded on a write error.
            if !fresh {
                save(None)?;
            }
            let sent = shell::launch(&state.tmux, &state.config.proc_dir, &target, &prompt, &line).await.map_err(tmux_error);
            if !matches!(sent, Ok(true)) {
                if !fresh && (sent.is_ok() || !target.busy(&state.config.proc_dir)) {
                    workspace.restore_agent(&previous)?;
                }
                return Err(sent.err().unwrap_or_else(input_pending));
            }
            // Keep the output of a short-lived ordinary launch. Only a switch
            // requires a verified replacement before committing the change.
            let running = kind.started(&state.config.proc_dir, pid).await;
            if replace && running.is_none() {
                return Err(start_failed());
            }
            if fresh {
                state.tmux.run(&["set-option", "-p", "-t", pane.as_str(), "@labdeck_part", "agent"]).await.map_err(tmux_error)?;
            }
            if let Err(error) = save(running) {
                if !fresh {
                    // The kind and generation are already durable. Keep this
                    // exact job manageable even if persisting its PID failed.
                    workspace.record().agent_run = running;
                }
                return Err(error);
            }
            if let (Some(old), Some(agent)) = (replacing, running) {
                if let Err(error) = retire(&state, &previous, old, &version, &pane, agent).await {
                    // The client can report an error *after* kill-pane took
                    // effect. Never remove our only survivor on an uncertain result.
                    discard = false;
                    let after = list::snapshot(&state.tmux).await.map_err(tmux_error)?;
                    let current = |id| shell::part_at(&after, &workspace.id, "agent", Some(id));
                    let new_alive = current(&pane).is_some_and(|p| agent.still_running(&state.config.proc_dir, p.pid));
                    if current(&old.pane).is_some_and(|p| p.pid == old.pid) {
                        workspace.restore_agent(&previous)?;
                        // The provisional shell may itself now contain a
                        // different job or owner input. Leave it alone then.
                        discard = new_alive;
                    } else if new_alive {
                        return Ok(());
                    }
                    return Err(error);
                }
            }
            Ok(())
        }.await;
        if started.is_err() && discard {
            shell::discard(&state.tmux, &pane, pid).await;
        }
        changed(&state);
        started
    })
    .await
}

/// Ends the agent with its pane. What else was opened in its window stays.
pub async fn end_agent(state: &AppState, workspace: &Workspace, expected: &str) -> Result<(), ApiError> {
    let _one = workspace.take().await?;
    let agent = place(state, workspace, "agent").await?.ok_or_else(|| ApiError::not_found("이 작업 공간에는 에이전트가 없습니다."))?;
    let record = workspace.record().clone();
    let (alive, version) = agent_status(state, &agent, &record);
    if version != expected {
        return Err(agent_changed());
    }
    let prompt = if alive {
        check_running(state, &agent, &record, expected)?;
        None
    } else {
        if !shell::prompt_within(&state.tmux, &state.config.proc_dir, &agent.pane, Duration::from_secs(1)).await {
            return Err(agent_changed());
        }
        let prompt = shell::agent_prompt(&state.tmux, &agent, "agent").await.map_err(tmux_error)?.ok_or_else(input_pending)?;
        if !prompt.matches(record.agent_prompt.as_deref()) {
            return Err(input_pending());
        }
        if agent_status(state, &agent, &record).1 != expected {
            return Err(agent_changed());
        }
        Some(prompt)
    };
    close_agent_pane(state, &agent, prompt.as_ref()).await?;
    changed(state);
    Ok(())
}

/// Stops the agent at once, or lets it go on.
pub async fn pause(state: &AppState, workspace: &Workspace, paused: bool) -> Result<(), ApiError> {
    // The tool part refuses from here on, whatever becomes of the rest.
    let control = workspace.control.clone();
    let changed = tokio::task::spawn_blocking(move || control.pause(paused)).await;
    if !changed.map_err(|_| ApiError::internal("에이전트를 멈추지 못했습니다."))? {
        return Ok(());
    }
    let noted = workspace.note(|record| record.paused = paused);
    if paused {
        if let Some(agent) = place(state, workspace, "agent").await?.filter(|agent| agent.busy(&state.config.proc_dir)) {
            ops::send_key(&state.tmux, &agent.pane, "Escape").await.map_err(tmux_error)?;
        }
    }
    noted
}

/// Asks a program to close one of its windows.
pub async fn close_window(state: &AppState, id: &str, wid: u32) -> Result<(), ApiError> {
    let none = || ApiError::not_found("이미 닫힌 창입니다.");
    let session = state.workspaces.display(id).and_then(|display| display.session()).ok_or_else(none)?;
    let asked = tokio::task::spawn_blocking(move || windows::close(&session, wid));
    match tokio::time::timeout(Duration::from_secs(5), asked).await {
        Ok(Ok(true)) => Ok(()),
        Ok(_) => Err(none()),
        Err(_) => Err(ApiError::new(axum::http::StatusCode::GATEWAY_TIMEOUT, "no_answer", "프로그램 화면이 답하지 않습니다.")),
    }
}

fn stays() -> ApiError {
    ApiError::internal("프로그램 화면이 끝나지 않습니다. 잠시 뒤에 다시 닫아 주세요.")
}

/// Ends the agent, the terminal and the display of a workspace.
async fn end(state: &AppState, workspace: &Workspace) -> Result<(), ApiError> {
    let snapshot = list::snapshot(&state.tmux).await.map_err(tmux_error)?;
    if let Some(agent) = shell::part_of(&snapshot, &workspace.id, "agent") {
        let _ = ops::kill_window(&state.tmux, &agent.window).await;
    }
    if let Some(session) = shell::session_of(&snapshot, &workspace.id) {
        match ops::kill_session(&state.tmux, &session).await {
            // With its last window the session is gone already.
            Ok(()) | Err(crate::tmux::TmuxError::NotFound | crate::tmux::TmuxError::NoServer) => {}
            Err(error) => return Err(tmux_error(error)),
        }
    }
    if workspace.display.stop().await { Ok(()) } else { Err(stays()) }
}

/// Ends the workspace: its agent, its terminal, its display and everything on it.
pub async fn close(state: &AppState, id: &str) -> Result<(), ApiError> {
    let (state, id) = (state.clone(), id.to_string());
    to_the_end(async move {
        if id == OLD {
            let old = &state.workspaces.old;
            let _one = old.busy.lock().await;
            if !old.stop().await {
                return Err(stays());
            }
            state.workspaces.numbers().remove(OLD);
            state.doors.close(&crate::doors::Behind::Screen(id));
            return Ok(());
        }
        let workspace = state.workspaces.get(&id)?;
        let _one = workspace.take().await?;
        let _display = workspace.display.busy.lock().await;
        workspace.tool.stop().await;
        if let Err(error) = end(&state, &workspace).await {
            // It goes on, with an agent that may still be in it.
            if let Some(session) = workspace.display.session() {
                serve_tool(&state, &workspace, &session, true).await;
            }
            return Err(error);
        }
        workspace.closed.store(true, Ordering::SeqCst);
        state.workspaces.all().remove(&id);
        state.workspaces.numbers().remove(&id);
        state.doors.close(&crate::doors::Behind::Screen(id));
        if let Err(error) = std::fs::remove_dir_all(&workspace.dir) {
            tracing::warn!(%error, "cannot remove the folder of a closed workspace");
            // Without its file it is not taken for a workspace again.
            let _ = std::fs::remove_file(workspace.dir.join("workspace.json"));
        }
        changed(&state);
        Ok(())
    })
    .await
}

/// The parent of a process, from `/proc`.
fn parent(proc_dir: &Path, pid: u32) -> Option<u32> {
    let stat = std::fs::read_to_string(proc_dir.join(pid.to_string()).join("stat")).ok()?;
    stat.get(stat.rfind(')')? + 1..)?.split_whitespace().nth(1)?.parse().ok()
}

/// The pane a window's program was started in: by its ancestors, else by what its environment
/// says, when that is a pane of the workspace. One started from outside has none.
fn pane_of(state: &AppState, snapshot: &Snapshot, id: &str, pid: u32) -> Option<PaneId> {
    let proc_dir = &state.config.proc_dir;
    let panes = || snapshot.sessions.iter().flat_map(|session| session.windows.iter().flat_map(move |window| window.panes.iter().map(move |pane| (session, pane))));
    let mut ancestor = Some(pid);
    for _ in 0..32 {
        let Some(pid) = ancestor.filter(|pid| *pid > 1) else { break };
        if let Some((_, pane)) = panes().find(|(_, pane)| pane.pid == pid) {
            return Some(pane.id.clone());
        }
        ancestor = parent(proc_dir, pid);
    }
    let env = std::fs::read(proc_dir.join(pid.to_string()).join("environ")).ok()?;
    let value = |name: &str| env.split(|b| *b == 0).find_map(|entry| std::str::from_utf8(entry).ok()?.strip_prefix(name));
    let socket = value("TMUX=")?.split(',').next()?.rsplit('/').next()?;
    let own = socket == state.tmux.socket.as_deref().unwrap_or("default");
    let told = value("TMUX_PANE=").filter(|_| own)?;
    panes().find(|(session, pane)| session.workspace == id && pane.id.as_str() == told).map(|(_, pane)| pane.id.clone())
}

/// The windows of a display as the page is told them.
fn windows_on(state: &AppState, snapshot: &Snapshot, id: &str, display: &Display) -> Vec<Value> {
    let windows = display.windows().into_iter();
    windows
        .map(|window| {
            let pane = window.pid.and_then(|pid| pane_of(state, snapshot, id, pid));
            json!({"wid": window.wid, "title": window.title, "class_name": window.class_name, "pid": window.pid, "pane": pane})
        })
        .collect()
}

/// The memory of the processes under any of `roots`, those included.
fn memory(processes: &HashMap<u32, &Process>, roots: &[u32]) -> u64 {
    // SAFETY: sysconf has no preconditions.
    let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) }.max(4096) as u64;
    let under = |process: &Process| {
        let mut pid = process.pid;
        (0..64).any(|_| {
            if roots.contains(&pid) {
                return true;
            }
            pid = processes.get(&pid).map_or(0, |process| process.parent);
            false
        })
    };
    processes.values().filter(|process| under(process)).map(|process| process.pages * page).sum()
}

/// The workspaces as the page is told them, oldest first.
pub async fn report(state: &AppState, only: Option<&str>) -> Result<Vec<Value>, ApiError> {
    let mut all: Vec<_> = state.workspaces.all().values().filter(|workspace| only.is_none_or(|id| id == workspace.id)).cloned().collect();
    all.sort_by_key(|workspace| (workspace.record().created_at, workspace.id.clone()));
    if all.is_empty() {
        return Ok(Vec::new());
    }
    let snapshot = list::snapshot(&state.tmux).await.map_err(tmux_error)?;
    let processes = state.workspaces.processes(&state.config).await;
    // SAFETY: getuid has no preconditions.
    let me = unsafe { libc::getuid() };
    let processes: HashMap<u32, &Process> = processes.iter().filter(|process| process.uid == me).map(|process| (process.pid, process)).collect();
    Ok(all.iter().map(|workspace| describe(state, workspace, &snapshot, &processes)).collect())
}

fn describe(state: &AppState, workspace: &Workspace, snapshot: &Snapshot, processes: &HashMap<u32, &Process>) -> Value {
    let id = &workspace.id;
    let record = workspace.record().clone();
    let number = state.workspaces.numbers().get(id).copied();
    let terminal = shell::part_of(snapshot, id, "terminal");
    let agent = shell::part_at(snapshot, id, "agent", record.agent_pane.as_ref()).zip(record.agent);
    let stale = terminal.as_ref().is_some_and(|terminal| terminal.display != workspace.env(number).0);

    let mut roots: Vec<u32> = workspace.display.windows().iter().filter_map(|window| window.pid).collect();
    roots.extend(workspace.display.session().into_iter().flat_map(|session| [Some(session.pid), session.xvfb_pid]).flatten());
    let own = snapshot.sessions.iter().filter(|session| session.workspace == *id);
    roots.extend(own.flat_map(|session| &session.windows).flat_map(|window| &window.panes).map(|pane| pane.pid));

    json!({
        "id": id,
        "name": record.name,
        "created_at": record.created_at,
        "folder": terminal.as_ref().map_or(&record.folder, |terminal| &terminal.path),
        "terminal": terminal.as_ref().map(|place| json!({"session": place.session, "window": place.window, "pane": place.pane})),
        "agent": agent.map(|(place, kind)| {
            let (alive, version) = agent_status(state, &place, &record);
            json!({"kind": kind, "session": place.session, "window": place.window, "pane": place.pane, "alive": alive, "version": version})
        }),
        "display": workspace.display.report(number, stale),
        "windows": windows_on(state, snapshot, id, &workspace.display),
        "memory_bytes": memory(processes, &roots),
        "control": workspace.control.report(),
    })
}

/// The old shared session while it runs.
pub async fn old_session(state: &AppState) -> Option<Value> {
    let old = &state.workspaces.old;
    let session = old.session()?;
    let snapshot = list::snapshot(&state.tmux).await.unwrap_or_default();
    Some(json!({"display": session.display, "windows": windows_on(state, &snapshot, OLD, old)}))
}
