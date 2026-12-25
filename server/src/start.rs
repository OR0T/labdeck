//! Starting a tool's program when it is wanted and not running: every tool with a `[start]` when
//! labdeck starts and whenever it stops (keep.rs), the reader from the Papers screen, review tools
//! such as datadeck from the Pages screen.

use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::tools::Start;

/// When each program was last started, so a second press while it comes up starts no
/// second one.
static STARTED: std::sync::Mutex<std::collections::BTreeMap<PathBuf, std::time::Instant>> = std::sync::Mutex::new(std::collections::BTreeMap::new());
const START_WAIT: Duration = Duration::from_secs(20);
/// How many of the processes started here for each program still run: the tool itself, or a
/// launcher that has not yet handed over to it.
static LIVE: std::sync::Mutex<std::collections::BTreeMap<PathBuf, usize>> = std::sync::Mutex::new(std::collections::BTreeMap::new());

/// The program to run; a leading `~/` is the account's home folder.
pub fn command(start: &Start, account: &Path) -> PathBuf {
    match start.command.strip_prefix("~/") {
        Some(rest) => account.join(rest),
        None => PathBuf::from(&start.command),
    }
}

/// Whether the program was started so lately that it may still be coming up.
pub fn lately(command: &Path) -> bool {
    let last = STARTED.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    last.get(command).is_some_and(|at| at.elapsed() < START_WAIT)
}

/// Whether a process started here for the program still runs, whatever name it runs under.
pub fn live(command: &Path) -> bool {
    LIVE.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).get(command).is_some_and(|count| *count > 0)
}

/// Forgets that the program was started lately: it is not coming up any more.
pub fn forget(command: &Path) {
    STARTED.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).remove(command);
}

/// Starts the program on its own, so it goes on when labdeck restarts. One started lately is
/// not started again, and counts as started.
pub fn run(start: &Start, command: &Path) -> bool {
    use std::os::unix::process::CommandExt;
    use std::process::Stdio;
    let mut last = STARTED.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if last.get(command).is_some_and(|at| at.elapsed() < START_WAIT) {
        return true;
    }
    let mut program = std::process::Command::new(command);
    // datadeck keeps its token where labdeck reads it, under the account's home, unless the
    // description itself says otherwise.
    program.env_remove("DATADECK_HOME");
    program.args(&start.args).envs(&start.env).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    if let Some(folder) = command.parent() {
        program.current_dir(folder);
    }
    // SAFETY: setsid is async-signal-safe and takes no arguments.
    unsafe {
        program.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    let Ok(mut child) = program.spawn() else { return false };
    last.insert(command.to_path_buf(), std::time::Instant::now());
    *LIVE.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).entry(command.to_path_buf()).or_default() += 1;
    let started = command.to_path_buf();
    // Waited for, so it leaves no dead process behind when it ends.
    std::thread::spawn(move || {
        let _ = child.wait();
        if let Some(count) = LIVE.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).get_mut(&started) {
            *count = count.saturating_sub(1);
        }
    });
    true
}
