//! Outside, a tool has a tunnel of its own.
//!
//! The door outside carries one name, the app's. A tool is reached under a relay name of its
//! own so that its pages are another origin than the app, and outside there is no such name.
//! So a second quick tunnel is started for the tool when it is opened from outside: it hands
//! every request to labdeck's own port with the tool's relay name as Host, and the relay does
//! the rest. The tunnel's name is the pass there, as the relay name is on the machine itself.
//! It ends when it is not used, when its device is signed out and when the door closes.

use std::collections::HashMap;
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

struct Door {
    name: Option<String>,
    /// The process group of the tunnel.
    group: i32,
    run: u64,
    used: Instant,
}

#[derive(Default)]
pub struct Doors {
    open: Mutex<HashMap<(i64, u16), Door>>,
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
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<(i64, u16), Door>> {
        self.open.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// The origin pages of this device's tool have outside, while its tunnel is up. Asking
    /// counts as use.
    pub fn origin(&self, device: i64, port: u16) -> Option<String> {
        let mut open = self.lock();
        let door = open.get_mut(&(device, port))?;
        door.used = Instant::now();
        door.name.as_ref().map(|name| format!("https://{name}"))
    }

    /// The tunnel of this device's tool, started if there is none. `host` is the relay name
    /// it hands on.
    pub fn open(state: &AppState, program: &Path, device: i64, port: u16, host: &str) -> Opened {
        let doors = &state.doors;
        let mut open = doors.lock();
        if let Some(door) = open.get_mut(&(device, port)) {
            door.used = Instant::now();
            return door.name.as_ref().map_or(Opened::Starting, |name| Opened::On(format!("https://{name}")));
        }
        if open.len() >= MOST {
            return Opened::No;
        }
        let mut command = tokio::process::Command::new(program);
        command
            .args(["tunnel", "--no-autoupdate", "--url", &format!("http://127.0.0.1:{}", state.config.port), "--http-host-header", host])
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
        let Ok(mut child) = command.spawn() else { return Opened::No };
        let Some(group) = child.id().map(|pid| pid as i32) else { return Opened::No };
        let run = {
            let mut runs = doors.runs.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            *runs += 1;
            *runs
        };
        open.insert((device, port), Door { name: None, group, run, used: Instant::now() });
        drop(open);
        tracing::info!("tool tunnel started");

        let state = state.clone();
        tokio::spawn(async move {
            let key = (device, port);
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

    /// Ends every tool's tunnel at once: the door outside was closed.
    pub fn close_all(&self) {
        for (_, door) in self.lock().drain() {
            unsafe { libc::kill(-door.group, libc::SIGTERM) };
        }
    }
}
