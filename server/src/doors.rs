//! Outside, a tool has a tunnel of its own.
//!
//! The door outside carries one name, the app's. A tool is reached under a relay name of its
//! own so that its pages are another origin than the app, and outside there is no such name.
//! So a second quick tunnel is started for the tool when it is opened from outside: it hands
//! every request to labdeck's own port with the tool's relay name as Host, and the relay does
//! the rest. The tunnel's name is the pass there, as the relay name is on the machine itself.
//! It ends when it is not used, when its device is signed out and when the door closes.

use std::collections::HashMap;
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::process::Stdio;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use tokio::io::{AsyncBufReadExt, BufReader};

use crate::app::AppState;

/// How long the program may take to be given its name.
const WAIT: Duration = Duration::from_secs(30);
/// The name is printed before the tunnel carries anything; this line says that it does. A
/// program that never says so is taken at its word after a while.
const CARRIES: &str = "Registered tunnel connection";
const CARRIES_WAIT: Duration = Duration::from_secs(10);
/// A tunnel nothing came through for this long is closed.
const IDLE: Duration = Duration::from_secs(30 * 60);
const CHECK: Duration = Duration::from_secs(20);
/// Tunnels at once, over all devices.
const MOST: usize = 4;

/// What is behind a device's tunnel.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Behind {
    /// The tool on this port.
    Port(u16),
    /// The display of this workspace.
    Screen(String),
}

struct Door {
    name: Option<String>,
    /// The process group of the tunnel.
    group: i32,
    run: u64,
    used: Instant,
    /// The tool was only listed so far, never opened: its place goes to one that is.
    ahead: bool,
}

#[derive(Default)]
pub struct Doors {
    open: Mutex<HashMap<(i64, Behind), Door>>,
    runs: Mutex<u64>,
}

pub enum Opened {
    Starting,
    On(String),
    /// Too many are open, or the program could not be started.
    No,
}

/// The first look for the name, and the pause between looks.
const LOOK_AFTER: Duration = Duration::from_secs(4);
const LOOK_EVERY: Duration = Duration::from_secs(3);

/// Waits until the tunnel's name can be found, at most `most`.
///
/// The name is published some seconds after the tunnel is up. A browser that asks before
/// that is told there is no such name, and its resolver keeps that answer for a minute: the
/// frame stays empty. So nothing is told to the browser until this machine finds the name.
/// Should our own resolver have kept a "no" from a look that came too early, the longest
/// wait is itself longer than such an answer is kept anywhere.
async fn published(name: &str, most: Duration) {
    let looking = async {
        tokio::time::sleep(LOOK_AFTER).await;
        while tokio::net::lookup_host((name, 443)).await.map_or(true, |mut found| found.next().is_none()) {
            tokio::time::sleep(LOOK_EVERY).await;
        }
    };
    let _ = tokio::time::timeout(most, looking).await;
}

impl Doors {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<(i64, Behind), Door>> {
        self.open.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// The origin pages of this device's tool have outside, while its tunnel is up. Asking
    /// counts as use.
    pub fn origin(&self, device: i64, behind: &Behind) -> Option<String> {
        let mut open = self.lock();
        let door = open.get_mut(&(device, behind.clone()))?;
        door.used = Instant::now();
        door.name.as_ref().map(|name| format!("https://{name}"))
    }

    /// The tunnel of this device's tool, started if there is none. `host` is the relay name
    /// it hands on, and `ahead` says that the tool is only listed.
    pub fn open(state: &AppState, program: &Path, device: i64, behind: Behind, host: &str, ahead: bool) -> Opened {
        let doors = &state.doors;
        let key = (device, behind);
        let mut open = doors.lock();
        if let Some(door) = open.get_mut(&key) {
            door.used = Instant::now();
            door.ahead &= ahead;
            return door.name.as_ref().map_or(Opened::Starting, |name| Opened::On(format!("https://{name}")));
        }
        if open.len() >= MOST {
            let spare = open.iter().filter(|(_, door)| door.ahead && !ahead).min_by_key(|(_, door)| door.used).map(|(key, _)| key.clone());
            let Some(door) = spare.and_then(|key| open.remove(&key)) else { return Opened::No };
            // Its keeper finds it ended.
            unsafe { libc::kill(-door.group, libc::SIGTERM) };
        }
        let run = {
            let mut runs = doors.runs.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            *runs += 1;
            *runs
        };
        // The relay name holds the pass, and every account can read a program's command line:
        // the program is told it in a file only the user can read.
        let settings = state.config.state_dir.join(format!("door-{}-{run}.yml", std::process::id()));
        let text = format!("url: \"http://127.0.0.1:{}\"\nhttp-host-header: \"{host}\"\nno-autoupdate: true\n", state.config.port);
        let written = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&settings).and_then(|mut file| file.write_all(text.as_bytes()));
        if written.is_err() {
            let _ = std::fs::remove_file(&settings);
            return Opened::No;
        }
        let mut command = tokio::process::Command::new(program);
        command
            .arg("tunnel")
            .arg("--config")
            .arg(&settings)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .process_group(0)
            .kill_on_drop(true);
        // It must not outlive the server, however that went.
        unsafe {
            command.pre_exec(|| {
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
                Ok(())
            });
        }
        let spawned = command.spawn();
        let Some((mut child, group)) = spawned.ok().and_then(|child| child.id().map(|pid| (child, pid as i32))) else {
            let _ = std::fs::remove_file(&settings);
            return Opened::No;
        };
        open.insert(key.clone(), Door { name: None, group, run, used: Instant::now(), ahead });
        drop(open);
        tracing::info!("tool tunnel started");

        let state = state.clone();
        tokio::spawn(async move {
            let mut lines = BufReader::new(child.stderr.take().expect("piped")).lines();
            let named = tokio::time::timeout(WAIT, async {
                while let Ok(Some(line)) = lines.next_line().await {
                    if let Some(name) = crate::outside::name_in(&line) {
                        return Some(name.to_string());
                    }
                }
                None
            })
            .await
            .ok()
            .flatten();
            // It has read its settings by the time it is given a name, or it never will be.
            let _ = std::fs::remove_file(&settings);
            if let Some(name) = named {
                let _ = tokio::time::timeout(CARRIES_WAIT, async {
                    while let Ok(Some(line)) = lines.next_line().await {
                        if line.contains(CARRIES) {
                            break;
                        }
                    }
                })
                .await;
                published(&name, state.config.door_wait).await;
                if let Some(door) = state.doors.lock().get_mut(&key).filter(|door| door.run == run) {
                    door.name = Some(name);
                }
                // What it prints from here on is read and dropped, so it never waits on us.
                let quiet = async { while let Ok(Some(_)) = lines.next_line().await {} };
                tokio::pin!(quiet);
                let mut check = tokio::time::interval(CHECK);
                loop {
                    tokio::select! {
                        _ = &mut quiet => break,
                        _ = check.tick() => {}
                    }
                    let wanted = state.doors.lock().get(&key).is_some_and(|door| door.run == run && door.used.elapsed() < IDLE);
                    if !wanted || !crate::auth::device_signed_in(&state, device) || !state.reached_from_outside() {
                        break;
                    }
                }
            }
            let _ = child.start_kill();
            let _ = child.wait().await;
            let mut open = state.doors.lock();
            if open.get(&key).is_some_and(|door| door.run == run) {
                open.remove(&key);
                tracing::info!("tool tunnel ended");
            }
        });
        Opened::Starting
    }

    /// Ends every device's tunnel to what is gone. Its keeper finds it ended.
    pub fn close(&self, behind: &Behind) {
        for (_, door) in self.lock().extract_if(|(_, of), _| of == behind) {
            unsafe { libc::kill(-door.group, libc::SIGTERM) };
        }
    }

    /// Ends every tool's tunnel at once: the door outside was closed.
    pub fn close_all(&self) {
        for (_, door) in self.lock().drain() {
            unsafe { libc::kill(-door.group, libc::SIGTERM) };
        }
    }
}
