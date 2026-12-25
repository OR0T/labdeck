//! The door outside: a quick tunnel of `cloudflared`, run for as long as the owner wants one.
//!
//! `cloudflared tunnel --url` asks Cloudflare for a name of its own under `trycloudflare.com`
//! and carries requests for it to this server's port. The name is new every time, so it is
//! read from what the program prints and holds only while that program runs.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::io::{AsyncBufReadExt, BufReader};

/// How long the program may take to be given its name.
const WAIT: Duration = Duration::from_secs(30);
const UNDER: &str = ".trycloudflare.com";

#[derive(Clone, Copy, PartialEq)]
enum Phase {
    Off,
    Starting,
    On,
    Failed,
}

#[derive(Default)]
pub struct Outside(Mutex<Inner>);

struct Inner {
    phase: Phase,
    name: Option<String>,
    /// The process group of the tunnel that runs.
    group: Option<i32>,
    /// Counts the tunnels started, so one that ended says nothing about the next.
    run: u64,
    /// Where the address is noted while the door is open, for `labdeck status`.
    note: Option<PathBuf>,
}

impl Default for Inner {
    fn default() -> Self {
        Inner { phase: Phase::Off, name: None, group: None, run: 0, note: None }
    }
}

/// Where the owner's wish for the door is kept: set when it is opened from the page, taken away
/// when it is closed there. A tunnel that ends, or a server that stops, leaves it as it is, so
/// the next server opens the door again.
const WANTED: &str = "outside_wanted";

/// Whether the owner left the door open.
pub fn wanted(store: &crate::store::Store) -> crate::store::Result<bool> {
    Ok(store.meta(WANTED)?.is_some())
}

pub fn want(store: &crate::store::Store, on: bool) -> crate::store::Result<()> {
    if on {
        store.set_meta(WANTED, "1")
    } else {
        store.delete_meta(WANTED)
    }
}

/// The file the open door's address is noted in.
pub fn note(state_dir: &Path) -> PathBuf {
    state_dir.join("outside-address")
}

impl Inner {
    fn forget(&self) {
        if let Some(note) = &self.note {
            let _ = std::fs::remove_file(note);
        }
    }
}

/// The tunnel's name in a line `cloudflared` printed, if it tells one.
pub(crate) fn name_in(line: &str) -> Option<&str> {
    line.split("https://").skip(1).find_map(|rest| {
        let end = rest.find(|c: char| !(c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '.')).unwrap_or(rest.len());
        let name = &rest[..end];
        (name.len() > UNDER.len() && name.ends_with(UNDER)).then_some(name)
    })
}

impl Outside {
    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// The name requests from outside come under, while the tunnel is up.
    pub fn name(&self) -> Option<String> {
        self.lock().name.clone()
    }

    /// `off`, `starting`, `on` or `failed`, and the address while it is on.
    pub fn report(&self) -> (&'static str, Option<String>) {
        let inner = self.lock();
        let phase = match inner.phase {
            Phase::Off => "off",
            Phase::Starting => "starting",
            Phase::On => "on",
            Phase::Failed => "failed",
        };
        (phase, inner.name.as_ref().map(|name| format!("https://{name}")))
    }

    /// Starts the tunnel unless one runs. False when the program could not be started.
    pub fn open(self: &Arc<Self>, program: &Path, port: u16, state_dir: &Path) -> bool {
        let mut inner = self.lock();
        inner.note = Some(note(state_dir));
        if matches!(inner.phase, Phase::Starting | Phase::On) {
            return true;
        }
        let mut command = tokio::process::Command::new(program);
        command
            .args(["tunnel", "--no-autoupdate", "--url", &format!("http://127.0.0.1:{port}")])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .process_group(0)
            .kill_on_drop(true);
        // The door must not stay open when the server is gone, however it went.
        unsafe {
            command.pre_exec(|| {
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
                Ok(())
            });
        }
        let Ok(mut child) = command.spawn() else {
            inner.phase = Phase::Failed;
            return false;
        };
        inner.run += 1;
        inner.phase = Phase::Starting;
        inner.name = None;
        inner.group = child.id().map(|pid| pid as i32);
        let (run, this) = (inner.run, self.clone());
        drop(inner);
        tracing::info!("tunnel started");

        tokio::spawn(async move {
            let mut lines = BufReader::new(child.stderr.take().expect("piped")).lines();
            let named = tokio::time::timeout(WAIT, async {
                while let Ok(Some(line)) = lines.next_line().await {
                    if let Some(name) = name_in(&line) {
                        return Some(name.to_string());
                    }
                }
                None
            })
            .await
            .ok()
            .flatten();
            if let Some(name) = named {
                this.named(run, name);
                // What it prints from here on is read and dropped, so it never waits on us.
                while let Ok(Some(_)) = lines.next_line().await {}
            } else {
                let _ = child.start_kill();
            }
            let _ = child.wait().await;
            this.ended(run);
        });
        true
    }

    fn named(&self, run: u64, name: String) {
        let mut inner = self.lock();
        if inner.run == run && inner.phase == Phase::Starting {
            if let Some(note) = &inner.note {
                let _ = std::fs::write(note, format!("https://{name}\n"));
            }
            inner.phase = Phase::On;
            inner.name = Some(name);
        }
    }

    fn ended(&self, run: u64) {
        let mut inner = self.lock();
        if inner.run == run {
            inner.phase = Phase::Failed;
            inner.name = None;
            inner.group = None;
            inner.forget();
            tracing::warn!("tunnel ended by itself");
        }
    }

    /// Closes the door at once; the program is told to end.
    pub fn close(&self) {
        let mut inner = self.lock();
        inner.run += 1;
        inner.phase = Phase::Off;
        inner.name = None;
        inner.forget();
        if let Some(group) = inner.group.take() {
            unsafe { libc::kill(-group, libc::SIGTERM) };
            tracing::info!("tunnel stopped");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{name_in, want, wanted};
    use crate::store::Store;

    #[test]
    fn the_wish_for_the_door_outlasts_the_server() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!wanted(&Store::open(dir.path()).unwrap()).unwrap());
        want(&Store::open(dir.path()).unwrap(), true).unwrap();
        assert!(wanted(&Store::open(dir.path()).unwrap()).unwrap());
        // Asked twice it is the same wish.
        want(&Store::open(dir.path()).unwrap(), true).unwrap();
        want(&Store::open(dir.path()).unwrap(), false).unwrap();
        assert!(!wanted(&Store::open(dir.path()).unwrap()).unwrap());
        want(&Store::open(dir.path()).unwrap(), false).unwrap();
        assert!(!wanted(&Store::open(dir.path()).unwrap()).unwrap());
    }

    #[test]
    fn the_name_is_read_from_the_banner_and_from_nothing_else() {
        assert_eq!(name_in("2027-01-01T00:00:00Z INF |  https://some-odd-words-here.trycloudflare.com   |"), Some("some-odd-words-here.trycloudflare.com"));
        assert_eq!(name_in("INF Thank you for trying Cloudflare Tunnel. See https://www.cloudflare.com/website-terms/"), None);
        assert_eq!(name_in("see https://developers.cloudflare.com/x then https://ab-cd.trycloudflare.com."), None);
        assert_eq!(name_in("https://.trycloudflare.com"), None);
        assert_eq!(name_in("https://evil.example/?https://x.trycloudflare.com.evil.example"), None);
    }
}
