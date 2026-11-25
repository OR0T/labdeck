//! Every process on the machine, from `/proc/<pid>`.

use std::path::Path;

#[derive(Debug, Clone)]
pub struct Process {
    pub pid: u32,
    pub comm: String,
    pub group: u32,
    pub session: u32,
    /// The process group in the foreground of this process's terminal.
    pub foreground: i64,
    /// CPU time used so far, in clock ticks.
    pub ticks: u64,
    /// When it started, in clock ticks since boot. With the pid it names one process.
    pub start: u64,
    pub pages: u64,
    pub uid: u32,
}

/// `None` for anything that is not a whole process entry, such as one that ended while
/// it was being read.
fn read_one(dir: &Path, pid: u32) -> Option<Process> {
    let stat = std::fs::read_to_string(dir.join("stat")).ok()?;
    // The command name is in parentheses and may itself contain spaces and parentheses.
    let open = stat.find('(')?;
    let close = stat.rfind(')')?;
    let f: Vec<&str> = stat.get(close + 1..)?.split_whitespace().collect();
    if f.len() < 22 {
        return None;
    }
    let status = std::fs::read_to_string(dir.join("status")).ok()?;
    let uid = status.lines().find_map(|line| line.strip_prefix("Uid:")?.split_whitespace().next()?.parse().ok())?;
    Some(Process {
        pid,
        comm: stat.get(open + 1..close)?.to_string(),
        group: f[2].parse().ok()?,
        session: f[3].parse().ok()?,
        foreground: f[5].parse().ok()?,
        ticks: f[11].parse::<u64>().ok()? + f[12].parse::<u64>().ok()?,
        start: f[19].parse().ok()?,
        pages: f[21].parse().ok()?,
        uid,
    })
}

pub fn read(proc_dir: &Path) -> Vec<Process> {
    let Ok(entries) = std::fs::read_dir(proc_dir) else { return Vec::new() };
    entries
        .flatten()
        .filter_map(|entry| {
            let pid: u32 = entry.file_name().to_str()?.parse().ok()?;
            read_one(&entry.path(), pid)
        })
        .collect()
}

/// The start time of the process with this pid, if there is one.
pub fn start_of(proc_dir: &Path, pid: u32) -> Option<u64> {
    let stat = std::fs::read_to_string(proc_dir.join(pid.to_string()).join("stat")).ok()?;
    stat.get(stat.rfind(')')? + 1..)?.split_whitespace().nth(19)?.parse().ok()
}

/// The command line as typed, cut to `limit` characters.
pub fn command_line(proc_dir: &Path, pid: u32, limit: usize) -> Option<String> {
    let raw = std::fs::read(proc_dir.join(pid.to_string()).join("cmdline")).ok()?;
    let text = String::from_utf8_lossy(&raw);
    let line = text.split('\0').filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" ");
    (!line.is_empty()).then(|| line.chars().take(limit).collect())
}

/// The login name of a user, or the number when there is none.
pub fn user_name(uid: u32) -> String {
    let mut record: libc::passwd = unsafe { std::mem::zeroed() };
    let mut buffer = vec![0 as libc::c_char; 4096];
    let mut found: *mut libc::passwd = std::ptr::null_mut();
    // SAFETY: every pointer is to memory owned here and valid for the call; the name is
    // copied out before `buffer` is dropped.
    unsafe {
        if libc::getpwuid_r(uid, &mut record, buffer.as_mut_ptr(), buffer.len(), &mut found) == 0 && !found.is_null() {
            return std::ffi::CStr::from_ptr(record.pw_name).to_string_lossy().into_owned();
        }
    }
    uid.to_string()
}
