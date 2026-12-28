//! Keeping the server running: a parent process that restarts `serve`, the log
//! file it writes, and the `stop` and `status` commands that go with it.

use std::ffi::OsString;
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use tokio::io::{AsyncBufReadExt, BufReader};

const LOG_LIMIT: u64 = 10 * 1024 * 1024;
/// A run shorter than this counts as a failed start.
const QUICK: Duration = Duration::from_secs(5);
const MAX_QUICK_FAILURES: u32 = 5;
const RESTART_PAUSE: Duration = Duration::from_millis(300);

/// A log file that is renamed to `<name>.1` when it reaches 10 MB, so at most two exist.
pub struct RotatingLog {
    path: PathBuf,
    file: File,
    size: u64,
}

impl RotatingLog {
    pub fn open(path: &Path) -> std::io::Result<RotatingLog> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let file = OpenOptions::new().create(true).append(true).open(path)?;
        let size = file.metadata()?.len();
        Ok(RotatingLog { path: path.to_path_buf(), file, size })
    }

    pub fn line(&mut self, text: &[u8]) -> std::io::Result<()> {
        let length = text.len() as u64 + 1;
        if self.size > 0 && self.size + length > LOG_LIMIT {
            let mut old = self.path.clone().into_os_string();
            old.push(".1");
            std::fs::rename(&self.path, old)?;
            self.file = OpenOptions::new().create(true).append(true).open(&self.path)?;
            self.size = 0;
        }
        self.file.write_all(text)?;
        self.file.write_all(b"\n")?;
        self.size += length;
        Ok(())
    }
}

/// `2026-11-25T06:12:40Z`, without pulling in a date library for one line.
fn timestamp() -> String {
    let seconds = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0) as i64;
    let (days, rest) = (seconds.div_euclid(86400), seconds.rem_euclid(86400));
    // Days since 1970-01-01 to a calendar date (Howard Hinnant's civil_from_days).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z", rest / 3600, rest % 3600 / 60, rest % 60)
}

type SharedLog = Arc<Mutex<RotatingLog>>;

fn note(log: &SharedLog, text: &str) {
    let line = format!("{} supervise: {text}", timestamp());
    let _ = log.lock().unwrap_or_else(|p| p.into_inner()).line(line.as_bytes());
}

fn read_pid(path: &Path) -> Option<i32> {
    std::fs::read_to_string(path).ok()?.trim().parse().ok().filter(|pid| *pid > 1)
}

/// True if the process exists and is not a zombie waiting to be reaped.
fn alive(pid: i32) -> bool {
    match std::fs::read_to_string(format!("/proc/{pid}/stat")) {
        Ok(stat) => !stat.rsplit(')').next().unwrap_or("").trim_start().starts_with('Z'),
        Err(_) => false,
    }
}

/// True if `pid` is a labdeck process started with this subcommand. A pid file can
/// outlive its process and the number can be reused, so nothing is signalled on its word alone.
fn is_labdeck(pid: i32, role: &str) -> bool {
    let Ok(raw) = std::fs::read(format!("/proc/{pid}/cmdline")) else { return false };
    let mut args = raw.split(|b| *b == 0);
    let program = args.next().map(|a| String::from_utf8_lossy(a).into_owned()).unwrap_or_default();
    let named = Path::new(&program).file_name().is_some_and(|name| name == "labdeck");
    named && args.next() == Some(role.as_bytes()) && alive(pid)
}

fn signal(pid: i32, signal: libc::c_int) {
    // SAFETY: kill only takes two integers; a wrong pid is an error return, not undefined behaviour.
    unsafe { libc::kill(pid, signal) };
}

fn wait_gone(pid: i32, within: Duration) -> bool {
    let until = Instant::now() + within;
    while alive(pid) {
        if Instant::now() >= until {
            return false;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    true
}

/// Ends the supervisor and the server of this state directory. Returns false if neither was running.
pub fn stop(state_dir: &Path) -> bool {
    let supervise = state_dir.join("supervise.pid");
    let serve = state_dir.join("serve.pid");
    let mut stopped = false;
    if let Some(pid) = read_pid(&supervise).filter(|pid| is_labdeck(*pid, "supervise")) {
        signal(pid, libc::SIGTERM);
        wait_gone(pid, Duration::from_secs(10));
        stopped = true;
    }
    // Normally the supervisor has already ended it; this covers a supervisor that was killed outright.
    if let Some(pid) = read_pid(&serve).filter(|pid| is_labdeck(*pid, "serve")) {
        signal(pid, libc::SIGTERM);
        if !wait_gone(pid, Duration::from_secs(5)) {
            signal(pid, libc::SIGKILL);
            wait_gone(pid, Duration::from_secs(2));
        }
        stopped = true;
    }
    let _ = std::fs::remove_file(supervise);
    let _ = std::fs::remove_file(serve);
    stopped
}

/// Asks whatever listens on the port who it is. Some(pid) only if it is the server of this state directory.
pub fn status(state_dir: &Path, port: u16) -> Option<Option<i32>> {
    let mine = std::fs::read_to_string(state_dir.join("instance-id")).ok()?;
    let address = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    let mut stream = std::net::TcpStream::connect_timeout(&address, Duration::from_secs(2)).ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
    write!(stream, "GET /api/health HTTP/1.1\r\nhost: localhost:{port}\r\nconnection: close\r\n\r\n").ok()?;
    let mut reply = String::new();
    let _ = stream.take(8192).read_to_string(&mut reply);
    let body = reply.split("\r\n\r\n").nth(1)?;
    let value: serde_json::Value = serde_json::from_str(body.trim()).ok()?;
    if value["app"] != "labdeck" || value["instance"].as_str() != Some(mine.trim()) {
        return None;
    }
    Some(read_pid(&state_dir.join("serve.pid")))
}

/// Runs `labdeck serve <args>` and starts it again whenever it ends, until told to stop.
pub fn run(serve_args: Vec<OsString>, state_dir: &Path, port: u16, log_path: &Path, update: bool) -> Result<(), String> {
    crate::config::prepare_state_dir(state_dir).map_err(|e| format!("cannot prepare {}: {e}", state_dir.display()))?;
    let pid_file = state_dir.join("supervise.pid");
    let serve_file = state_dir.join("serve.pid");
    let me = std::process::id() as i32;
    if let Some(other) = read_pid(&pid_file).filter(|pid| *pid != me && is_labdeck(*pid, "supervise")) {
        return Err(format!("already running (pid {other}); use `labdeck stop` first"));
    }
    let log = RotatingLog::open(log_path).map_err(|e| format!("cannot open the log file {}: {e}", log_path.display()))?;
    let log: SharedLog = Arc::new(Mutex::new(log));
    std::fs::write(&pid_file, me.to_string()).map_err(|e| format!("cannot write {}: {e}", pid_file.display()))?;
    let program = std::env::current_exe().map_err(|e| e.to_string())?;

    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| e.to_string())?;
    let result = runtime.block_on(async {
        use tokio::signal::unix::{signal as on, SignalKind};
        let mut term = on(SignalKind::terminate()).map_err(|e| e.to_string())?;
        let mut int = on(SignalKind::interrupt()).map_err(|e| e.to_string())?;
        let mut taken = watch_releases(update, &program, state_dir, &log);
        let mut quick = 0;
        // The release that has just been put in place and has not answered yet. This process, still
        // the old program, watches over it, so it does not depend on the new one working.
        let mut trial: Option<String> = None;
        loop {
            let mut command = tokio::process::Command::new(&program);
            command.arg("serve").args(&serve_args).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::piped());
            // SAFETY: prctl is async-signal-safe. It asks the kernel to end the server if this
            // process dies, so a killed supervisor never leaves an orphan holding the port.
            unsafe {
                command.pre_exec(|| {
                    libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
                    Ok(())
                });
            }
            let started = Instant::now();
            let mut child = match command.spawn() {
                Ok(child) => child,
                Err(e) => {
                    let why = format!("cannot start {}: {e}", program.display());
                    if let Some(version) = trial.take() {
                        put_back(&program, state_dir, &version, &why, &log);
                        continue;
                    }
                    break Err(why);
                }
            };
            let pid = child.id().map(|id| id as i32).unwrap_or(0);
            let _ = std::fs::write(&serve_file, pid.to_string());
            note(&log, &format!("started serve (pid {pid})"));

            let stderr = child.stderr.take().expect("stderr is piped");
            let sink = log.clone();
            let copy = tokio::spawn(async move {
                let mut lines = BufReader::new(stderr).split(b'\n');
                while let Ok(Some(line)) = lines.next_segment().await {
                    let _ = sink.lock().unwrap_or_else(|p| p.into_inner()).line(&line);
                }
            });

            let status = tokio::select! {
                status = child.wait() => status,
                _ = term.recv() => break stop_child(&mut child, pid, &log).await.map(|()| false),
                _ = int.recv() => break stop_child(&mut child, pid, &log).await.map(|()| false),
                Some(version) = taken.recv(), if trial.is_none() => {
                    note(&log, &format!("took release {version}; starting it"));
                    let _ = stop_child(&mut child, pid, &log).await;
                    trial = Some(version);
                    quick = 0;
                    continue;
                }
                works = answers(state_dir, port, started), if trial.is_some() => {
                    let version = trial.take().unwrap_or_default();
                    let stopped = stop_child(&mut child, pid, &log).await;
                    if works {
                        note(&log, &format!("release {version} works; handing over to it"));
                        crate::update::keep(&program, state_dir);
                        break stopped.map(|()| true);
                    }
                    let why = format!("it did not answer within {} seconds", crate::update::within().as_secs());
                    put_back(&program, state_dir, &version, &why, &log);
                    continue;
                }
            };
            // Wait for the last lines, which say why it ended.
            let _ = copy.await;
            let how = status.map(|s| s.to_string()).unwrap_or_else(|e| e.to_string());
            if let Some(version) = trial.take() {
                put_back(&program, state_dir, &version, &format!("it ended ({how})"), &log);
                continue;
            }
            quick = if started.elapsed() < QUICK { quick + 1 } else { 0 };
            if quick >= MAX_QUICK_FAILURES {
                note(&log, &format!("serve ended ({how}) {MAX_QUICK_FAILURES} times right after starting; giving up"));
                break Err(format!("the server keeps failing to start; see {}", log_path.display()));
            }
            note(&log, &format!("serve ended ({how}); restarting"));
            tokio::time::sleep(RESTART_PAUSE).await;
        }
    });
    let _ = std::fs::remove_file(&serve_file);
    if let Ok(true) = result {
        // The new program takes over this process, and with it the pid file.
        use std::os::unix::process::CommandExt;
        let failed = std::process::Command::new(&program).args(std::env::args_os().skip(1)).exec();
        let _ = std::fs::remove_file(pid_file);
        return Err(format!("cannot start the new release: {failed}"));
    }
    let _ = std::fs::remove_file(pid_file);
    result.map(|_| ())
}

/// Whether the server started at `started` answers in time and is still there once a start no
/// longer counts as a quick failure.
async fn answers(state_dir: &Path, port: u16, started: Instant) -> bool {
    let within = crate::update::within();
    loop {
        let dir = state_dir.to_path_buf();
        let up = tokio::task::spawn_blocking(move || status(&dir, port).is_some()).await.unwrap_or(false);
        if up && started.elapsed() >= QUICK {
            return true;
        }
        if !up && started.elapsed() >= within {
            return false;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
}

fn put_back(program: &Path, state_dir: &Path, version: &str, why: &str, log: &SharedLog) {
    match crate::update::put_back(program, state_dir, version) {
        Ok(()) => note(log, &format!("release {version} does not work here: {why}; the previous version is back")),
        Err(e) => note(log, &format!("release {version} does not work here: {why}; {e}")),
    }
}

/// Looks for new releases now and then, and tells the version once one is put in place of the
/// program. Nothing is ever told when updating is off or ruled out here.
fn watch_releases(update: bool, program: &Path, state_dir: &Path, log: &SharedLog) -> tokio::sync::mpsc::Receiver<String> {
    let (tell, told) = tokio::sync::mpsc::channel(1);
    if !update {
        return told;
    }
    if let Some(why) = crate::update::ruled_out(program) {
        note(log, &format!("not taking new releases: {why}"));
        return told;
    }
    let (program, state_dir, log) = (program.to_path_buf(), state_dir.to_path_buf(), log.clone());
    tokio::spawn(async move {
        tokio::time::sleep(crate::update::first()).await;
        // One that was told and left this program running did not come up, noted on disk or not.
        let mut told: Option<String> = None;
        loop {
            let (at, refused) = (program.clone(), told.clone().or_else(|| crate::update::refused(&state_dir)));
            let looked = tokio::task::spawn_blocking(move || crate::update::take(&at, env!("CARGO_PKG_VERSION"), refused.as_deref(), &crate::update::source())).await;
            match looked {
                Ok(Ok(Some(version))) => {
                    // A release that is put back leaves this program running, which looks on.
                    if tell.send(version.clone()).await.is_err() {
                        return;
                    }
                    told = Some(version);
                }
                Ok(Ok(None)) => {}
                Ok(Err(why)) => note(&log, &format!("could not take a new release: {why}")),
                Err(_) => {}
            }
            tokio::time::sleep(crate::update::EVERY).await;
        }
    });
    told
}

async fn stop_child(child: &mut tokio::process::Child, pid: i32, log: &SharedLog) -> Result<(), String> {
    note(log, "stopping");
    // SIGTERM lets the server undo the pane zooms it made.
    signal(pid, libc::SIGTERM);
    if tokio::time::timeout(Duration::from_secs(5), child.wait()).await.is_err() {
        let _ = child.kill().await;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn timestamp_has_the_expected_shape() {
        let text = super::timestamp();
        assert_eq!(text.len(), 20, "{text}");
        assert!(text.starts_with("20") && text.ends_with('Z') && text.as_bytes()[10] == b'T', "{text}");
    }
}
