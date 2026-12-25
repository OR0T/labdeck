//! How much every account's home takes up. Adding one up looks at every file in it, which takes
//! minutes to hours on a full disk, so it is done once a day at most, only when the server screen
//! is looked at, in threads that give way to everybody else's work. What was found is kept.

use std::collections::HashSet;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};

use crate::app::AppState;
use crate::config::Config;

/// What was found this long ago is found anew, in seconds.
const OLD: i64 = 24 * 60 * 60;
/// Homes added up at a time.
const THREADS: usize = 4;
/// Accounts of people start here; below are the system's own.
const FIRST_UID: u32 = 1000;
const NOBODY: u32 = 65534;
const FILE: &str = "homes.json";

/// One account's home.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Home {
    pub name: String,
    pub path: PathBuf,
    pub uid: u32,
    /// Bytes on the disk the home is on, as `du -x` counts them.
    pub bytes: u64,
    /// Folders that may not be looked into, which are not counted.
    pub closed: u64,
    /// Folders where another disk begins, which are not counted.
    pub elsewhere: u64,
    /// The size of the disk the home is on.
    pub disk: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Found {
    /// When it was finished; 0 before the first time.
    pub at: i64,
    pub homes: Vec<Home>,
}

#[derive(Default)]
struct Kept {
    /// Read from the file once.
    found: Option<Found>,
    running: bool,
}

#[derive(Default)]
pub struct Homes {
    kept: Mutex<Kept>,
    /// Those added up so far in the count that runs.
    sofar: Mutex<Vec<Home>>,
    done: AtomicUsize,
    count: AtomicUsize,
}

#[derive(Serialize)]
pub struct Shown {
    #[serde(flatten)]
    found: Found,
    /// Being added up now: so many homes of so many are done.
    running: bool,
    done: usize,
    count: usize,
    me: u32,
}

impl Homes {
    /// What is known, and a new count on its way when it is old or `anew`.
    pub fn shown(self: &Arc<Self>, state: &AppState, anew: bool) -> Shown {
        let config = state.config.clone();
        let mut kept = self.kept.lock().unwrap_or_else(|e| e.into_inner());
        let mut found = kept.found.get_or_insert_with(|| read(&config.state_dir)).clone();
        let old = state.clock.now() - found.at >= OLD;
        if !kept.running && (anew || old) && config.getent.is_some() {
            self.done.store(0, Ordering::Relaxed);
            self.count.store(0, Ordering::Relaxed);
            self.sofar.lock().unwrap_or_else(|e| e.into_inner()).clear();
            let (homes, clock) = (self.clone(), state.clock.clone());
            let started = std::thread::Builder::new().name("homes".into()).spawn(move || {
                let found = homes.count(&config).map(|homes| Found { at: clock.now(), homes });
                let mut kept = homes.kept.lock().unwrap_or_else(|e| e.into_inner());
                kept.running = false;
                // Where the accounts could not be listed, what was known stays, and it is not tried
                // again until asked or old.
                let Some(found) = found.filter(|found| !found.homes.is_empty()) else {
                    let known = kept.found.get_or_insert_default();
                    known.at = clock.now();
                    return;
                };
                if let Err(error) = write(&config.state_dir, &found) {
                    tracing::warn!("cannot keep the sizes of the homes: {error}");
                }
                kept.found = Some(found);
            });
            kept.running = started.is_ok();
        }
        // The first time there is nothing older to show, and it can take hours.
        if kept.running && found.homes.is_empty() {
            found.homes = largest_first(self.sofar.lock().unwrap_or_else(|e| e.into_inner()).clone());
        }
        Shown {
            found,
            running: kept.running,
            done: self.done.load(Ordering::Relaxed),
            count: self.count.load(Ordering::Relaxed),
            me: unsafe { libc::getuid() },
        }
    }

    fn count(&self, config: &Config) -> Option<Vec<Home>> {
        let accounts = accounts(config.getent.as_deref()?)?;
        self.count.store(accounts.len(), Ordering::Relaxed);
        let next = AtomicUsize::new(0);
        std::thread::scope(|threads| {
            for _ in 0..THREADS.min(accounts.len()) {
                threads.spawn(|| {
                    give_way();
                    while let Some((name, uid, path)) = accounts.get(next.fetch_add(1, Ordering::Relaxed)) {
                        if let Some(home) = add_up(name, *uid, path) {
                            self.sofar.lock().unwrap_or_else(|e| e.into_inner()).push(home);
                        }
                        self.done.fetch_add(1, Ordering::Relaxed);
                    }
                });
            }
        });
        Some(largest_first(std::mem::take(&mut *self.sofar.lock().unwrap_or_else(|e| e.into_inner()))))
    }
}

fn largest_first(mut homes: Vec<Home>) -> Vec<Home> {
    homes.sort_by(|a, b| b.bytes.cmp(&a.bytes).then(a.name.cmp(&b.name)));
    homes
}

fn read(state_dir: &Path) -> Found {
    std::fs::read(state_dir.join(FILE)).ok().and_then(|text| serde_json::from_slice(&text).ok()).unwrap_or_default()
}

fn write(state_dir: &Path, found: &Found) -> std::io::Result<()> {
    let (file, partial) = (state_dir.join(FILE), state_dir.join("homes.json.partial"));
    std::fs::write(&partial, serde_json::to_vec(found)?)?;
    std::fs::rename(partial, file)
}

/// The people's accounts and their homes, each folder once, from `getent passwd`.
fn accounts(getent: &Path) -> Option<Vec<(String, u32, PathBuf)>> {
    let told = std::process::Command::new(getent).arg("passwd").stdin(std::process::Stdio::null()).output().ok()?;
    let mut seen = HashSet::new();
    let found = String::from_utf8_lossy(&told.stdout)
        .lines()
        .filter_map(|line| {
            let fields: Vec<&str> = line.split(':').collect();
            let uid: u32 = fields.get(2)?.parse().ok()?;
            let home = std::fs::canonicalize(fields.get(5)?).ok()?;
            let theirs = uid >= FIRST_UID && uid != NOBODY && home.is_dir() && home != Path::new("/");
            (theirs && seen.insert(home.clone())).then(|| (fields[0].to_string(), uid, home))
        })
        .collect();
    Some(found)
}

/// Everybody else's work goes first, on the processors and at the disk.
fn give_way() {
    #[cfg(target_os = "linux")]
    // SAFETY: both calls take plain numbers; 0 is this thread, 3 << 13 the idle class of the disk.
    unsafe {
        libc::setpriority(libc::PRIO_PROCESS, 0, 19);
        libc::syscall(libc::SYS_ioprio_set, 1, 0, 3 << 13);
    }
}

fn add_up(name: &str, uid: u32, path: &Path) -> Option<Home> {
    let top = std::fs::symlink_metadata(path).ok()?;
    let disk = super::system::disks(&[path.to_path_buf()]).first().map_or(0, |disk| disk.total);
    let mut home = Home { name: name.into(), path: path.into(), uid, bytes: top.blocks() * 512, closed: 0, elsewhere: 0, disk };
    // A file with several names is counted once.
    let mut linked = HashSet::new();
    let mut folders = vec![path.to_path_buf()];
    while let Some(folder) = folders.pop() {
        let entries = match std::fs::read_dir(&folder) {
            Ok(entries) => entries,
            // One that is gone by now takes up nothing.
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(_) => {
                home.closed += 1;
                continue;
            }
        };
        for entry in entries.flatten() {
            // Of a link, the link itself.
            let Ok(meta) = entry.metadata() else { continue };
            if meta.dev() != top.dev() {
                home.elsewhere += 1;
                continue;
            }
            if meta.is_dir() {
                folders.push(entry.path());
            } else if meta.nlink() > 1 && !linked.insert(meta.ino()) {
                continue;
            }
            home.bytes += meta.blocks() * 512;
        }
    }
    Some(home)
}
