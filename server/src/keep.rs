//! Keeping the tools labdeck starts running: every tool with a `[start]` is started when the
//! server starts and none of it runs, and again whenever it stops, later each time it stops soon
//! after starting. A tool started here goes on when labdeck stops or restarts.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::app::AppState;
use crate::machine::processes::{self, Process};
use crate::sunlight;
use crate::tools::Tool;

/// How often the account's processes are looked at.
pub const CHECK: Duration = Duration::from_secs(2);
const FIRST: Duration = Duration::from_secs(2);
const LONGEST: Duration = Duration::from_secs(5 * 60);
/// A tool up this long has stopped failing: its next stop is answered at once again.
const STEADY: Duration = Duration::from_secs(10 * 60);
/// Once a tool waits the longest between starts, its starts and waits are told at most this often.
const QUIET: Duration = Duration::from_secs(60 * 60);
/// The longest a process name is: the kernel keeps the first 15 bytes.
const COMM: usize = 15;

/// The wait before the next start, after `starts` starts since the tool last stayed up: none
/// before the first, then 2 s, doubling up to 5 minutes.
pub fn delay(starts: u32) -> Duration {
    match starts {
        0 => Duration::ZERO,
        _ => FIRST.saturating_mul(1 << (starts - 1).min(16)).min(LONGEST),
    }
}

/// Whether one of the account's own processes runs under one of the tool's names, cut as the
/// kernel cuts them. Other accounts on the machine run programs of the same names, which do not
/// count.
pub fn runs(tool: &Tool, processes: &[Process], me: u32) -> bool {
    let names: Vec<&[u8]> = tool.commands.iter().map(|name| &name.as_bytes()[..name.len().min(COMM)]).collect();
    processes.iter().any(|process| process.uid == me && names.contains(&process.comm.as_bytes()))
}

/// What to do about a tool now.
#[derive(Debug, PartialEq)]
pub enum Next {
    /// It runs, or is not to be started yet.
    Leave,
    /// It is not running and its next start is this far off.
    Wait(Duration),
    Start,
}

/// What the keeper remembers of one tool.
#[derive(Debug, Default)]
pub struct Kept {
    /// Starts since the tool last stayed up `STEADY`.
    starts: u32,
    /// Since when it has been seen running without a break.
    up_since: Option<Instant>,
    /// When it was last started here.
    started: Option<Instant>,
    /// It has been seen running since it was last started here.
    seen: bool,
    /// The wait before its next start has been told.
    told: bool,
    /// When its failures were last told, once it waits the longest between starts.
    said: Option<Instant>,
}

impl Kept {
    /// Never a start while the tool runs; otherwise one once the wait since the last start is over.
    pub fn next(&mut self, running: bool, now: Instant) -> Next {
        if running {
            self.seen = true;
            let since = *self.up_since.get_or_insert(now);
            if now.duration_since(since) >= STEADY {
                self.starts = 0;
                self.said = None;
            }
            return Next::Leave;
        }
        self.up_since = None;
        let Some(started) = self.started else { return Next::Start };
        let wait = (started + delay(self.starts)).saturating_duration_since(now);
        if wait.is_zero() {
            Next::Start
        } else {
            Next::Wait(wait)
        }
    }

    pub fn started(&mut self, now: Instant) {
        self.starts += 1;
        self.started = Some(now);
        self.seen = false;
        self.told = false;
    }

    /// Whether a start or a wait is to be told: always until the wait is the longest, then once
    /// an hour.
    pub fn tell(&mut self, now: Instant) -> bool {
        if delay(self.starts) < LONGEST {
            return true;
        }
        if self.said.is_some_and(|said| now.duration_since(said) < QUIET) {
            return false;
        }
        self.said = Some(now);
        true
    }
}

/// The program that starts the tool, when it is installed. Where labdeck sets Sunlight up, one
/// installed for every user is started where the administrator put it, as the Papers screen does.
fn installed(tool: &Tool, state: &AppState, keeps_sunlight: bool) -> (PathBuf, Option<PathBuf>) {
    let start = tool.start.as_ref().expect("a tool that is kept has a [start]");
    let command = crate::start::command(start, &state.config.account);
    let shared = keeps_sunlight.then(|| PathBuf::from(sunlight::SYSTEM));
    let found = std::iter::once(command.clone()).chain(shared).find(|command| command.is_file());
    (command, found)
}

/// Keeps every tool with a `[start]` running, for the life of the server. Call once, inside the
/// runtime.
pub async fn tools(state: AppState) {
    let keeping: Vec<&Tool> = state.tools.iter().filter(|tool| tool.start.is_some()).collect();
    if keeping.is_empty() {
        return;
    }
    // Sunlight is left alone while labdeck installs or updates it, and allowed in labdeck's frame
    // before it starts.
    let sets_up_sunlight = crate::api::papers::sets_up_sunlight(&state).is_some();
    // `sunlight = false` leaves Sunlight entirely to the user.
    let leaves_sunlight = state.config.leaves_sunlight;
    let home = state.config.account.clone();
    // SAFETY: getuid has no preconditions.
    let me = unsafe { libc::getuid() };
    let mut memory: Vec<Kept> = keeping.iter().map(|_| Kept::default()).collect();
    let mut missing: Vec<bool> = vec![false; keeping.len()];
    loop {
        let proc_dir = state.config.proc_dir.clone();
        let mine: Vec<Process> = tokio::task::spawn_blocking(move || processes::read(&proc_dir).into_iter().filter(|process| process.uid == me).collect()).await.unwrap_or_default();
        for (index, tool) in keeping.iter().enumerate() {
            if leaves_sunlight && tool.name == "sunlight" {
                continue;
            }
            let keeps_sunlight = sets_up_sunlight && tool.name == "sunlight" && tool.send.is_some();
            // While labdeck installs or updates Sunlight, it may not be there for a moment.
            if keeps_sunlight && matches!(sunlight::phase(&home), Some(sunlight::Phase::Installing | sunlight::Phase::Updating)) {
                continue;
            }
            let (wanted, found) = installed(tool, &state, keeps_sunlight);
            let Some(command) = found else {
                if !missing[index] {
                    tracing::info!("{} is not installed ({}); not starting it", tool.name, wanted.display());
                    missing[index] = true;
                }
                continue;
            };
            missing[index] = false;
            // A process started here that has not ended counts whatever name it runs under.
            let running = runs(tool, &mine, me) || crate::start::live(&command);
            let kept = &mut memory[index];
            // Nothing of it runs, not even what was started here: it is not coming up any more.
            if !running {
                crate::start::forget(&command);
            }
            let restart = kept.seen || kept.starts > 0;
            match kept.next(running, Instant::now()) {
                Next::Leave => {}
                // Told once a wait, not at every look.
                Next::Wait(wait) if !kept.told => {
                    kept.told = true;
                    if kept.tell(Instant::now()) {
                        let quiet = if delay(kept.starts) >= LONGEST { " (from now on told at most once an hour while it keeps stopping)" } else { "" };
                        tracing::info!("{} stopped soon after starting; starting it again in {}s{quiet}", tool.name, wait.as_secs().max(1));
                    }
                }
                Next::Wait(_) => {}
                Next::Start => start(tool, &command, &home, state.config.port, keeps_sunlight, restart, kept),
            }
        }
        tokio::time::sleep(CHECK).await;
    }
}

fn start(tool: &Tool, command: &Path, home: &Path, port: u16, keeps_sunlight: bool, restart: bool, kept: &mut Kept) {
    let how = tool.start.as_ref().expect("a tool that is kept has a [start]");
    if keeps_sunlight {
        let _ = sunlight::allow_frames(home, &sunlight::origins(port));
    }
    kept.started(Instant::now());
    let started = crate::start::run(how, command);
    // The first start is always told; a tool that keeps failing, now and then.
    if (restart || !started) && !kept.tell(Instant::now()) {
        return;
    }
    if !started {
        tracing::warn!("cannot start {} ({}); trying again in {}s", tool.name, command.display(), delay(kept.starts).as_secs());
    } else if restart {
        tracing::info!("{} stopped; started it again ({})", tool.name, command.display());
    } else {
        tracing::info!("started {} ({})", tool.name, command.display());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tool() -> Tool {
        toml::from_str("name = \"datadeck\"\nkind = \"data\"\ncommands = [\"datadeck\"]\n[start]\ncommand = \"~/.local/bin/datadeck\"\n").unwrap()
    }

    fn process(comm: &str, uid: u32) -> Process {
        Process { pid: 10, parent: 1, comm: comm.to_string(), group: 10, session: 10, foreground: -1, ticks: 0, start: 0, pages: 0, uid }
    }

    #[test]
    fn the_wait_doubles_from_two_seconds_to_five_minutes() {
        let waits: Vec<u64> = (0..11).map(|starts| delay(starts).as_secs()).collect();
        assert_eq!(waits, [0, 2, 4, 8, 16, 32, 64, 128, 256, 300, 300]);
        assert_eq!(delay(u32::MAX), LONGEST);
    }

    #[test]
    fn only_the_accounts_own_process_counts_as_running() {
        let tool = tool();
        assert!(!runs(&tool, &[process("datadeck", 2000), process("sunlight", 1000)], 1000));
        assert!(runs(&tool, &[process("datadeck", 2000), process("datadeck", 1000)], 1000));
    }

    #[test]
    fn a_long_name_is_matched_as_the_kernel_cuts_it() {
        let tool: Tool = toml::from_str("name = \"long\"\nkind = \"data\"\ncommands = [\"a-name-of-twenty-ch\"]\n").unwrap();
        assert!(runs(&tool, &[process("a-name-of-twent", 1000)], 1000));
        assert!(!runs(&tool, &[process("a-name-of-twen", 1000)], 1000));
    }

    #[test]
    fn a_tool_that_keeps_failing_is_told_about_once_an_hour() {
        let at = Instant::now();
        let mut kept = Kept::default();
        for _ in 0..8 {
            kept.started(at);
            assert!(kept.tell(at));
        }
        // From the longest wait on: once, then not again for an hour.
        kept.started(at);
        assert!(kept.tell(at));
        kept.started(at);
        assert!(!kept.tell(at + Duration::from_secs(5 * 60)));
        assert!(!kept.tell(at + Duration::from_secs(59 * 60)));
        assert!(kept.tell(at + Duration::from_secs(60 * 60)));
        // Up ten minutes: the next failures are told again.
        assert_eq!(kept.next(true, at + Duration::from_secs(61 * 60)), Next::Leave);
        assert_eq!(kept.next(true, at + Duration::from_secs(71 * 60)), Next::Leave);
        kept.started(at + Duration::from_secs(72 * 60));
        assert!(kept.tell(at + Duration::from_secs(72 * 60)));
    }

    #[test]
    fn a_running_tool_is_never_started() {
        let at = Instant::now();
        let mut kept = Kept::default();
        assert_eq!(kept.next(true, at), Next::Leave);
        // Long after any wait, a tool that runs is still left alone.
        kept.started(at);
        assert_eq!(kept.next(true, at + Duration::from_secs(3600)), Next::Leave);
    }

    #[test]
    fn a_stopped_tool_is_started_at_once_then_later_each_time() {
        let at = Instant::now();
        let mut kept = Kept::default();
        assert_eq!(kept.next(false, at), Next::Start);
        kept.started(at);
        assert_eq!(kept.next(false, at + Duration::from_secs(1)), Next::Wait(Duration::from_secs(1)));
        assert_eq!(kept.next(false, at + Duration::from_secs(2)), Next::Start);
        let again = at + Duration::from_secs(2);
        kept.started(again);
        assert_eq!(kept.next(false, again + Duration::from_secs(3)), Next::Wait(Duration::from_secs(1)));
        assert_eq!(kept.next(false, again + Duration::from_secs(4)), Next::Start);
    }

    #[test]
    fn ten_minutes_up_forgets_the_failures() {
        let at = Instant::now();
        let mut kept = Kept::default();
        for _ in 0..5 {
            kept.started(at);
        }
        assert_eq!(kept.next(false, at), Next::Wait(delay(5)));
        assert_eq!(kept.next(true, at), Next::Leave);
        assert_eq!(kept.next(true, at + Duration::from_secs(9 * 60)), Next::Leave);
        assert_eq!(kept.starts, 5);
        assert_eq!(kept.next(true, at + Duration::from_secs(10 * 60)), Next::Leave);
        assert_eq!(kept.starts, 0);
        assert_eq!(kept.next(false, at + Duration::from_secs(10 * 60 + 1)), Next::Start);
    }
}
