//! Private Xpra sessions: one for each workspace (`workspaces`), each on a display of its own.
//!
//! Security model:
//! - Xpra listens only on a Unix domain socket (`0600`) inside a folder of the session's own (`0700`).
//! - No TCP, WebSocket, SSH, or mDNS listeners are opened by xpra.
//! - Xvfb runs with `-nolisten tcp` and a per-session `0600` Xauthority file holding a random
//!   128-bit MIT-MAGIC-COOKIE-1 (never `-ac`, never passed on a command line or logged).
//! - OpenGL and hardware video encoders are disabled so the shared GPU is never opened.
//!
//! What runs is written down in `session.json`: the numbers of the processes with the moment each
//! started, so that a number given to another process since is never taken for the session's.

pub mod probe;
pub mod windows;

use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::config::Config;
pub use probe::XpraAvailability;

/// How many display numbers labdeck may use, from the first on (`Config::xpra_displays`).
const DISPLAY_RANGE: u32 = 50;
/// How long a session may take to start. It is 2 to 3 seconds on a busy machine.
const START_TIMEOUT: Duration = Duration::from_secs(30);
/// How long a session told to end may take before it is made to.
const END_TIMEOUT: Duration = Duration::from_secs(6);

/// Python code that puts right how xpra answers a program that asks for a size; see the file.
const ANSWERS: &str = include_str!("sitecustomize.py");

/// `session.json`: a session that was started, whether or not it still runs.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Session {
    /// `:250`
    pub display: String,
    pub pid: u32,
    /// When the process started, in the kernel's ticks since boot. None in a file of before
    /// workspaces, whose processes are known by their command lines.
    #[serde(default)]
    pub start_ticks: Option<u64>,
    pub xvfb_pid: Option<u32>,
    #[serde(default)]
    pub xvfb_ticks: Option<u64>,
    pub socket: PathBuf,
    pub xauthority: PathBuf,
    pub started_at: i64,
}

impl Session {
    /// The session last started in the folder.
    pub fn read(dir: &Path) -> Option<Session> {
        serde_json::from_str(&std::fs::read_to_string(dir.join("session.json")).ok()?).ok()
    }

    /// The session last started in the folder, with its X server also when labdeck ended before it
    /// had noted that.
    pub fn last(dir: &Path) -> Option<Session> {
        let mut session = Session::read(dir)?;
        if !session.screen_runs() {
            session.find_screen(dir);
        }
        Some(session)
    }

    fn write(&self, dir: &Path) -> Result<(), String> {
        let json = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        write_private_file(&dir.join("session.json"), &json).map_err(|e| format!("세션 상태를 저장하지 못했습니다: {e}"))
    }

    pub fn number(&self) -> Option<u32> {
        self.display.strip_prefix(':')?.parse().ok()
    }

    /// Whether its xpra still runs.
    pub fn runs(&self) -> bool {
        still(self.pid, self.start_ticks, &self.socket)
    }

    /// Whether its X server still runs, which keeps its programs when xpra is gone.
    fn screen_runs(&self) -> bool {
        self.xvfb_pid.is_some_and(|pid| still(pid, self.xvfb_ticks, &self.xauthority))
    }

    pub fn answers(&self) -> bool {
        self.runs() && socket_connectable(&self.socket)
    }

    /// Notes which process its X server is, once it is there.
    fn find_screen(&mut self, dir: &Path) {
        let Some(number) = self.number() else { return };
        let noted = [dir.join(format!("sessions/{number}/xvfb.pid")), PathBuf::from(format!("/tmp/.X{number}-lock"))];
        let pid = noted.iter().filter_map(|file| std::fs::read_to_string(file).ok()?.trim().parse().ok()).find(|pid| named(*pid, &self.xauthority));
        if pid.is_some() {
            self.xvfb_pid = pid;
            self.xvfb_ticks = pid.and_then(start_ticks);
        }
    }

    /// Waits until it answers, and has the X server noted then. False when it does not come up.
    pub async fn ready(&mut self, dir: &Path) -> bool {
        let began = Instant::now();
        while began.elapsed() < START_TIMEOUT && self.runs() {
            if socket_connectable(&self.socket) {
                let _ = std::fs::set_permissions(&self.socket, std::fs::Permissions::from_mode(0o600));
                self.find_screen(dir);
                return self.write(dir).is_ok();
            }
            tokio::time::sleep(Duration::from_millis(150)).await;
        }
        false
    }

    /// Ends the session and everything on its display. False when a process of it would not end.
    pub async fn stop(self, dir: &Path) -> bool {
        // xpra ends its X server and what it started itself.
        const ASKED_FIRST: &[libc::c_int] = &[libc::SIGTERM, libc::SIGKILL];
        end(self.pid, self.start_ticks, &self.socket, ASKED_FIRST).await;
        if let Some(pid) = self.xvfb_pid {
            end(pid, self.xvfb_ticks, &self.xauthority, ASKED_FIRST).await;
        }
        if self.runs() || self.screen_runs() {
            return false;
        }
        for file in ["session.json", "launched.json"] {
            let _ = std::fs::remove_file(dir.join(file));
        }
        let _ = std::fs::remove_file(&self.socket);
        let _ = std::fs::remove_file(&self.xauthority);
        tracing::info!(display = %self.display, pid = self.pid, "stopped private xpra session");
        true
    }
}

#[derive(Default)]
pub struct Xpra {
    /// Cached availability probe.
    availability: Mutex<Option<XpraAvailability>>,
}

/// Directory holding all private xpra runtime state (`0700`).
pub fn runtime_dir(config: &Config) -> PathBuf {
    config.state_dir.join("xpra")
}

pub(crate) fn ensure_private_dir(dir: &Path) -> std::io::Result<()> {
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    Ok(())
}

pub(crate) fn write_private_file(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp");
    let mut file = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&tmp)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

/// Whether a process has this number, whoever's it is. One that only waits to be collected counts
/// as gone.
fn exists(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    // SAFETY: kill with signal 0 only checks existence and permission.
    let there = unsafe { libc::kill(pid as libc::pid_t, 0) } == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM);
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
    there && stat.rfind(')').and_then(|close| stat[close + 1..].split_whitespace().next()) != Some("Z")
}

/// Whether the path is on the process's command line.
fn named(pid: u32, path: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let line = std::fs::read(format!("/proc/{pid}/cmdline")).unwrap_or_default();
    memchr::memmem::find(&line, path.as_os_str().as_bytes()).is_some()
}

/// Whether the process is still the one that was written down: it started at the same moment, or,
/// where that was not written down, it was started with this path of the session.
fn still(pid: u32, ticks: Option<u64>, path: &Path) -> bool {
    exists(pid) && if ticks.is_some() { start_ticks(pid) == ticks } else { named(pid, path) }
}

/// Ends a process that was written down, and nothing else that has its number since.
async fn end(pid: u32, ticks: Option<u64>, path: &Path, signals: &[libc::c_int]) {
    for signal in signals {
        if !still(pid, ticks, path) {
            return;
        }
        // SAFETY: the process was just seen to be the session's own.
        unsafe { libc::kill(pid as libc::pid_t, *signal) };
        let told = Instant::now();
        while told.elapsed() < END_TIMEOUT && still(pid, ticks, path) {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
}

/// The start time the kernel keeps for a process (field 22 of its stat).
pub fn start_ticks(pid: u32) -> Option<u64> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    stat.get(stat.rfind(')')? + 1..)?.split_whitespace().nth(19)?.parse().ok()
}

/// Whether something listens on the socket. A plain connect would wait for as long as an xpra that
/// hangs has no room for one more, and whoever asks with it.
fn socket_connectable(sock: &Path) -> bool {
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::os::unix::ffi::OsStrExt;
    let mut address: libc::sockaddr_un = unsafe { std::mem::zeroed() };
    address.sun_family = libc::AF_UNIX as libc::sa_family_t;
    let path = sock.as_os_str().as_bytes();
    if path.len() >= address.sun_path.len() {
        return false;
    }
    for (to, from) in address.sun_path.iter_mut().zip(path) {
        *to = *from as libc::c_char;
    }
    let fd = unsafe { libc::socket(libc::AF_UNIX, libc::SOCK_STREAM | libc::SOCK_NONBLOCK | libc::SOCK_CLOEXEC, 0) };
    if fd < 0 {
        return false;
    }
    let fd = unsafe { OwnedFd::from_raw_fd(fd) };
    let size = std::mem::size_of::<libc::sockaddr_un>() as libc::socklen_t;
    let connected = unsafe { libc::connect(fd.as_raw_fd(), (&raw const address).cast(), size) };
    connected == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EAGAIN)
}

/// Whether something holds the display number, so that no X server of ours could start there. What
/// a killed one of ours left behind does not hold it.
fn held(number: u32) -> bool {
    let (lock, socket) = (format!("/tmp/.X{number}-lock"), format!("/tmp/.X11-unix/X{number}"));
    if std::fs::read_to_string(&lock).is_ok_and(|pid| pid.trim().parse().is_ok_and(exists)) {
        return true;
    }
    // SAFETY: getuid has no preconditions.
    let me = unsafe { libc::getuid() };
    let theirs = |path: &str| std::fs::symlink_metadata(path).is_ok_and(|file| file.uid() != me);
    theirs(&lock) || theirs(&socket) || socket_connectable(Path::new(&socket))
}

/// The first display number that is not held and not one of `taken`.
pub fn free_number(config: &Config, taken: impl Fn(u32) -> bool) -> Option<u32> {
    (config.xpra_displays..config.xpra_displays + DISPLAY_RANGE).find(|number| !taken(*number) && !held(*number))
}

/// Whether the session of this folder can be started again at its number: nothing else has it now.
pub fn can_have(dir: &Path, number: u32) -> bool {
    !held(number) || Session::last(dir).is_some_and(|last| last.number() == Some(number) && (last.runs() || last.screen_runs()))
}

/// Generate a fresh `0600` Xauthority file with a random 128-bit MIT-MAGIC-COOKIE-1.
fn create_xauthority(path: &Path, display: &str) -> Result<(), String> {
    if path.exists() {
        let _ = std::fs::remove_file(path);
    }
    {
        let _file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(path)
            .map_err(|e| format!("xauthority 파일을 만들지 못했습니다: {e}"))?;
    }
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
        .map_err(|e| format!("xauthority 권한을 설정하지 못했습니다: {e}"))?;
    if std::env::var("LABDECK_XPRA_NO_XAUTH").ok().as_deref() == Some("1") {
        return Ok(());
    }
    let cookie = hex::encode(rand::random::<[u8; 16]>());
    // Feed the add command over stdin so the cookie never appears on a command line.
    let mut child = std::process::Command::new("xauth")
        .args(["-f"])
        .arg(path)
        .arg("-q")
        .arg("source")
        .arg("-")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("xauth를 실행하지 못했습니다: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        let line = format!("add {display} . {cookie}\n");
        let _ = stdin.write_all(line.as_bytes());
    }
    let output = child.wait_with_output().map_err(|e| format!("xauth 오류: {e}"))?;
    if !output.status.success() {
        let err = String::from_utf8_lossy(&output.stderr);
        return Err(format!("xauth 쿠키를 기록하지 못했습니다: {}", err.trim()));
    }
    let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    Ok(())
}

/// Puts `ANSWERS` into the folder and gives the PYTHONPATH with which xpra reads it.
fn python_path(dir: &Path) -> std::io::Result<std::ffi::OsString> {
    let python = dir.join("python");
    ensure_private_dir(&python)?;
    std::fs::write(python.join("sitecustomize.py"), ANSWERS)?;
    let mut path = python.into_os_string();
    if let Some(given) = std::env::var_os("PYTHONPATH").filter(|given| !given.is_empty()) {
        path.push(":");
        path.push(given);
    }
    Ok(path)
}

/// Build the exact hardened xpra argument list.
pub fn build_xpra_args(
    major: u32,
    display: &str,
    sock: &Path,
    base_dir: &Path,
    html_dir: &Path,
    xauthority: &Path,
) -> Vec<String> {
    let sessions_dir = base_dir.join("sessions");
    let logs_dir = base_dir.join("logs");
    let xvfb_cmd = format!(
        "/usr/bin/Xvfb +extension Composite -screen 0 3840x2160x24+32 -nolisten tcp -noreset -auth {}",
        xauthority.display()
    );
    let mut args = vec![
        "start".into(),
        display.into(),
        "--daemon=no".into(),
        format!("--bind={}", sock.display()),
        format!("--socket-dir={}", base_dir.display()),
        format!("--sessions-dir={}", sessions_dir.display()),
        format!("--log-dir={}", logs_dir.display()),
        "--socket-permissions=600".into(),
        format!("--html={}", html_dir.display()),
        "--opengl=no".into(),
        "--video-encoders=none".into(),
        "--csc-modules=none".into(),
        "--encodings=webp,png,rgb,jpeg".into(),
        "--min-quality=80".into(),
        "--auto-refresh-delay=0.15".into(),
        "--mdns=no".into(),
        "--file-transfer=no".into(),
        "--printing=no".into(),
        "--open-url=no".into(),
        "--start-new-commands=no".into(),
        "--pulseaudio=no".into(),
        "--speaker=disabled".into(),
        "--microphone=disabled".into(),
        "--webcam=no".into(),
        "--notifications=no".into(),
        "--system-tray=no".into(),
        "--bell=no".into(),
        "--sharing=no".into(),
        "--exit-with-client=no".into(),
        "--exit-with-children=no".into(),
        "--exit-with-windows=no".into(),
        "--resize-display=yes".into(),
        "--clipboard=yes".into(),
        "--clipboard-direction=both".into(),
        format!("--xvfb={xvfb_cmd}"),
    ];
    if major >= 6 {
        args.push("--dbus=no".into());
        args.push("--audio=no".into());
        args.push("--source=".into());
    } else {
        args.push("--dbus-launch=".into());
        args.push("--dbus-proxy=no".into());
        args.push("--dbus-control=no".into());
    }
    args
}

impl Xpra {
    /// Check xpra availability and cache the result.
    pub fn availability(&self, config: &Config) -> XpraAvailability {
        self.availability.lock().unwrap_or_else(|p| p.into_inner()).get_or_insert_with(|| probe::probe(config)).clone()
    }

    /// Starts a session in `dir` at a display number that is free, or again at the one it had. When
    /// only its xpra is gone, the X server is taken over with the programs that are still on it.
    pub async fn start(&self, config: &Config, dir: &Path, number: u32, now: i64) -> Result<Session, String> {
        let avail = self.availability(config);
        let (Some(bin), Some(html_dir), true) = (avail.path, avail.html_dir, avail.available) else {
            return Err(avail.reason.unwrap_or_else(|| "xpra를 사용할 수 없습니다.".into()));
        };
        for dir in [dir, &dir.join("sessions"), &dir.join("logs")] {
            ensure_private_dir(dir).map_err(|e| format!("xpra 폴더를 만들지 못했습니다: {e}"))?;
        }
        let last = Session::last(dir);
        if let Some(last) = last.as_ref().filter(|last| last.runs()) {
            // It runs and does not answer. Told to end, it would end its programs too.
            end(last.pid, last.start_ticks, &last.socket, &[libc::SIGKILL]).await;
        }
        let kept = last.as_ref().filter(|last| last.number() == Some(number) && last.screen_runs());

        let display = format!(":{number}");
        let (socket, xauthority) = (dir.join("xpra.sock"), dir.join("xauthority"));
        let _ = std::fs::remove_file(&socket);
        if kept.is_none() {
            create_xauthority(&xauthority, &display)?;
        }
        let log_path = dir.join("logs/server.log");
        let log = std::fs::OpenOptions::new().create(true).append(true).mode(0o600).open(&log_path);
        let log = log.and_then(|log| Ok((log.try_clone()?, log))).map_err(|e| format!("xpra 로그 파일을 열지 못했습니다: {e}"))?;

        let mut args = build_xpra_args(avail.major.unwrap_or(6), &display, &socket, dir, Path::new(&html_dir), &xauthority);
        if kept.is_some() {
            args.push("--use-display=yes".into());
        }
        let mut cmd = std::process::Command::new(&bin);
        cmd.args(&args)
            .env_remove("DISPLAY")
            .env_remove("LD_LIBRARY_PATH")
            .env("XAUTHORITY", &xauthority)
            .env("PYTHONPATH", python_path(dir).map_err(|e| format!("xpra 폴더를 만들지 못했습니다: {e}"))?)
            .env("HOME", &config.account)
            .env("NVIDIA_VISIBLE_DEVICES", "void")
            .env("CUDA_VISIBLE_DEVICES", "")
            .env("__GLX_VENDOR_LIBRARY_NAME", "mesa")
            .env("LIBGL_ALWAYS_SOFTWARE", "1")
            .stdin(Stdio::null())
            .stdout(Stdio::from(log.0))
            .stderr(Stdio::from(log.1));
        // Detached session so xpra survives labdeck restart or update.
        // SAFETY: setsid is async-signal-safe and takes no arguments.
        unsafe {
            cmd.pre_exec(|| {
                libc::setsid();
                Ok(())
            });
        }
        let mut child = cmd.spawn().map_err(|e| format!("xpra를 시작하지 못했습니다: {e}"))?;
        let pid = child.id();
        let mut session = Session {
            display,
            pid,
            start_ticks: start_ticks(pid),
            xvfb_pid: kept.and_then(|kept| kept.xvfb_pid),
            xvfb_ticks: kept.and_then(|kept| kept.xvfb_ticks),
            socket,
            xauthority,
            started_at: now,
        };
        // Collected whenever it ends while labdeck runs.
        std::thread::spawn(move || {
            let _ = child.wait();
        });
        // Written down before it is ready: a labdeck that ends meanwhile finds it again.
        let written = session.write(dir);
        if written.is_ok() && session.ready(dir).await {
            tracing::info!(display = %session.display, pid = session.pid, "started private xpra session");
            return Ok(session);
        }
        let ended = !session.runs();
        // An X server that was there before stays, with its programs, for the next try.
        if kept.is_some() {
            end(pid, session.start_ticks, &session.socket, &[libc::SIGKILL]).await;
        } else {
            session.find_screen(dir);
            session.stop(dir).await;
        }
        if let Some(last) = &last {
            let _ = last.write(dir);
        }
        written?;
        Err(if ended { format!("xpra가 시작 도중 종료되었습니다. 로그: {}", log_path.display()) } else { "xpra 세션이 시간 안에 준비되지 않았습니다.".into() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_number_taken_over_by_another_process_is_not_the_sessions_and_is_not_ended() {
        let mut other = std::process::Command::new("sleep").arg("60").spawn().unwrap();
        let pid = other.id();
        let ticks = start_ticks(pid);
        let session = |start_ticks| Session {
            display: ":999".into(),
            pid,
            start_ticks,
            xvfb_pid: Some(pid),
            xvfb_ticks: start_ticks,
            socket: "/nowhere/xpra.sock".into(),
            xauthority: "/nowhere/xauthority".into(),
            started_at: 0,
        };
        let dir = tempfile::tempdir().unwrap();
        // It started at another moment; or, in an old file, it is no process of the session's.
        for ticks in [ticks.map(|t| t - 1), None] {
            assert!(!session(ticks).runs());
            assert!(session(ticks).stop(dir.path()).await);
            assert!(other.try_wait().unwrap().is_none(), "the other process still runs");
        }
        assert!(session(ticks).runs());
        // Killed, it is gone at once, also while nobody has collected it.
        other.kill().unwrap();
        std::thread::sleep(Duration::from_millis(100));
        assert!(!session(ticks).runs());
        other.wait().unwrap();
    }

    #[test]
    fn a_number_somebody_holds_is_passed_over_and_one_left_behind_is_not() {
        // Numbers no X server has: the lock files are made here.
        let lock = |n: u32| PathBuf::from(format!("/tmp/.X{n}-lock"));
        let base = 40_000 + std::process::id() % 10_000;
        std::fs::write(lock(base), format!("{:>10}\n", std::process::id())).unwrap();
        std::fs::write(lock(base + 1), "1\n").unwrap();
        let mut gone = std::process::Command::new("true").spawn().unwrap();
        gone.wait().unwrap();
        std::fs::write(lock(base + 3), format!("{}\n", gone.id())).unwrap();
        let mut config = crate::config::build(Default::default(), &Default::default(), Path::new("/nowhere"));
        config.xpra_displays = base;
        let found = free_number(&config, |n| n == base + 2);
        for n in [base, base + 1, base + 3] {
            let _ = std::fs::remove_file(lock(n));
        }
        // Held by this process, by one of root's, by another workspace; the next one's holder is gone.
        assert_eq!(found, Some(base + 3));
    }

    #[test]
    fn hardened_args_disable_unsafe_and_gpu_features() {
        let args = build_xpra_args(
            6,
            ":250",
            Path::new("/tmp/s/xpra.sock"),
            Path::new("/tmp/s"),
            Path::new("/usr/share/xpra/www"),
            Path::new("/tmp/s/xauthority"),
        );
        for required in [
            "--opengl=no",
            "--video-encoders=none",
            "--csc-modules=none",
            "--mdns=no",
            "--file-transfer=no",
            "--printing=no",
            "--open-url=no",
            "--start-new-commands=no",
            "--audio=no",
            "--pulseaudio=no",
            "--speaker=disabled",
            "--microphone=disabled",
            "--webcam=no",
            "--dbus=no",
            "--sharing=no",
            "--socket-permissions=600",
        ] {
            assert!(args.iter().any(|a| a == required), "missing {required}");
        }
        assert!(!args.iter().any(|a| a.starts_with("--bind-tcp") || a.starts_with("--bind-ws") || a.starts_with("--bind-ssh")));
        assert!(args.iter().any(|a| a.contains("-nolisten tcp") && a.contains("-auth /tmp/s/xauthority") && !a.contains("-ac")));
    }
}
