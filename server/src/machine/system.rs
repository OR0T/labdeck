//! CPU, load and memory from `/proc`, and free space from the file systems.

use std::path::{Path, PathBuf};

use serde::Serialize;

/// Counters from the first lines of `/proc/stat`, in clock ticks since boot.
#[derive(Debug, Clone, Copy, Default)]
pub struct CpuTicks {
    pub busy: u64,
    pub total: u64,
    pub cores: u32,
    /// When the machine booted, in seconds since the Unix epoch.
    pub boot: i64,
}

pub fn cpu_ticks(proc_dir: &Path) -> CpuTicks {
    let text = std::fs::read_to_string(proc_dir.join("stat")).unwrap_or_default();
    let mut found = CpuTicks::default();
    for line in text.lines() {
        let mut words = line.split_whitespace();
        match words.next() {
            Some("cpu") => {
                let values: Vec<u64> = words.map(|w| w.parse().unwrap_or(0)).collect();
                found.total = values.iter().take(8).sum();
                // Idle and waiting for a disk are the fourth and fifth numbers.
                let idle = values.get(3).copied().unwrap_or(0) + values.get(4).copied().unwrap_or(0);
                found.busy = found.total.saturating_sub(idle);
            }
            Some("btime") => found.boot = words.next().and_then(|w| w.parse().ok()).unwrap_or(0),
            Some(name) if name.starts_with("cpu") => found.cores += 1,
            _ => {}
        }
    }
    found
}

pub fn load(proc_dir: &Path) -> [f64; 3] {
    let text = std::fs::read_to_string(proc_dir.join("loadavg")).unwrap_or_default();
    let mut words = text.split_whitespace().map(|w| w.parse().unwrap_or(0.0));
    [words.next().unwrap_or(0.0), words.next().unwrap_or(0.0), words.next().unwrap_or(0.0)]
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Memory {
    pub total: u64,
    pub available: u64,
    /// Zero on a machine without swap.
    pub swap_total: u64,
    pub swap_free: u64,
}

pub fn memory(proc_dir: &Path) -> Memory {
    let text = std::fs::read_to_string(proc_dir.join("meminfo")).unwrap_or_default();
    let kb = |name: &str| {
        text.lines()
            .find_map(|line| line.strip_prefix(name)?.strip_prefix(':')?.split_whitespace().next()?.parse::<u64>().ok())
            .unwrap_or(0)
    };
    Memory { total: kb("MemTotal") * 1024, available: kb("MemAvailable") * 1024, swap_total: kb("SwapTotal") * 1024, swap_free: kb("SwapFree") * 1024 }
}

#[derive(Debug, Clone, Serialize)]
pub struct Disk {
    pub path: PathBuf,
    pub total: u64,
    pub available: u64,
    /// `major:minor` of the device the file system is on.
    #[serde(skip)]
    pub device: String,
    /// `None` until two readings can be compared, and for a file system on no disk of this machine.
    pub io: Option<super::io::Activity>,
}

/// Free space where each of `paths` lives. Paths on a file system already listed, and
/// paths that do not exist, are left out.
pub fn disks(paths: &[PathBuf]) -> Vec<Disk> {
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::MetadataExt;
    let mut seen = Vec::new();
    let mut found = Vec::new();
    for path in paths {
        let Ok(meta) = std::fs::metadata(path) else { continue };
        if seen.contains(&meta.dev()) {
            continue;
        }
        let Ok(name) = std::ffi::CString::new(path.as_os_str().as_bytes()) else { continue };
        let mut stats: libc::statvfs = unsafe { std::mem::zeroed() };
        // SAFETY: `name` is a valid C string and `stats` is a writable statvfs.
        if unsafe { libc::statvfs(name.as_ptr(), &mut stats) } != 0 {
            continue;
        }
        seen.push(meta.dev());
        let block = stats.f_frsize;
        found.push(Disk { path: path.clone(), total: stats.f_blocks * block, available: stats.f_bavail * block, device: format!("{}:{}", libc::major(meta.dev()), libc::minor(meta.dev())), io: None });
    }
    found
}
