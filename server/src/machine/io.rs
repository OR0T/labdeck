//! How much is read from and written to the disks: per file system, per user and per process.

use std::collections::HashMap;
use std::path::Path;

use serde::Serialize;

/// `/proc/diskstats` counts in these, whatever the disk's own sectors are.
const SECTOR: u64 = 512;
/// A monitor's rates older than this are not shown, in seconds.
const OLD: i64 = 30;

/// Bytes read and written: counted since some start, or in a second.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Flow {
    pub read: u64,
    pub write: u64,
}

impl Flow {
    pub fn sum(self) -> u64 {
        self.read.saturating_add(self.write)
    }
    pub fn add(&mut self, other: Flow) {
        self.read = self.read.saturating_add(other.read);
        self.write = self.write.saturating_add(other.write);
    }
    /// What was added since `before`, in each second. Counters that went back tell nothing.
    pub fn per_second(self, before: Flow, seconds: f64) -> Flow {
        let rate = |now: u64, then: u64| (now.saturating_sub(then) as f64 / seconds).round() as u64;
        Flow { read: rate(self.read, before.read), write: rate(self.write, before.write) }
    }
}

/// How long the machine has been up, in seconds: the clock the counters are compared by.
pub fn uptime(proc_dir: &Path) -> Option<f64> {
    std::fs::read_to_string(proc_dir.join("uptime")).ok()?.split_whitespace().next()?.parse().ok()
}

/// The part of the last ten seconds, 0 to 1, in which something waited for a disk; `None`
/// where the kernel does not tell.
pub fn stall(proc_dir: &Path) -> Option<f64> {
    let text = std::fs::read_to_string(proc_dir.join("pressure/io")).ok()?;
    let some = text.lines().find_map(|line| line.strip_prefix("some "))?;
    let percent: f64 = some.split_whitespace().find_map(|word| word.strip_prefix("avg10="))?.parse().ok()?;
    Some(percent / 100.0)
}

#[derive(Debug, Clone, Copy, Default)]
struct Row {
    flow: Flow,
    /// Milliseconds with something under way.
    busy: u64,
}

/// The counters of every block device, by its `major:minor`.
pub struct Devices(HashMap<String, Row>);

pub fn devices(proc_dir: &Path) -> Devices {
    let text = std::fs::read_to_string(proc_dir.join("diskstats")).unwrap_or_default();
    let row = |line: &str| {
        let f: Vec<&str> = line.split_whitespace().collect();
        let number = |at: usize| f.get(at)?.parse::<u64>().ok();
        let flow = Flow { read: number(5)? * SECTOR, write: number(9)? * SECTOR };
        Some((format!("{}:{}", f[0], f[1]), Row { flow, busy: number(12)? }))
    };
    Devices(text.lines().filter_map(row).collect())
}

/// What one file system's disk has counted so far.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Counted {
    flow: Flow,
    /// The busy time of the disk, or of each disk it is put together from.
    busy: Vec<u64>,
}

/// What a disk did in each second between two readings.
#[derive(Debug, Clone, Serialize)]
pub struct Activity {
    #[serde(flatten)]
    pub flow: Flow,
    /// 0 to 1: the part of the time something was under way. Of several disks, the busiest.
    pub busy: f64,
}

impl Counted {
    pub fn since(&self, before: &Counted, seconds: f64) -> Activity {
        let busiest = match self.busy.len() == before.busy.len() {
            true => self.busy.iter().zip(&before.busy).map(|(now, then)| now.saturating_sub(*then)).max().unwrap_or(0),
            false => 0,
        };
        Activity { flow: self.flow.per_second(before.flow, seconds), busy: (busiest as f64 / 1000.0 / seconds).min(1.0) }
    }
}

impl Devices {
    /// The counters behind a device; `None` for one that is no disk of this machine, such as a network folder.
    /// `blocks` is `/sys/dev/block`.
    pub fn counted(&self, blocks: &Path, device: &str) -> Option<Counted> {
        let mut row = *self.0.get(device)?;
        let mut device = device.to_string();
        // A partition of a software RAID counts nothing itself on some kernels: its whole does.
        if row.flow == Flow::default() && blocks.join(&device).join("partition").exists() {
            if let Some(whole) = std::fs::canonicalize(blocks.join(&device)).ok().and_then(|dir| number(dir.parent()?)) {
                row = self.0.get(&whole).copied().unwrap_or(row);
                device = whole;
            }
        }
        let mut busy = Vec::new();
        self.busy(blocks, &device, row, 0, &mut busy);
        Some(Counted { flow: row.flow, busy })
    }

    /// A software RAID keeps no busy time on some kernels; the disks under it do.
    fn busy(&self, blocks: &Path, device: &str, row: Row, depth: usize, into: &mut Vec<u64>) {
        let under = || {
            let mut found: Vec<String> = std::fs::read_dir(blocks.join(device).join("slaves")).into_iter().flatten().flatten().filter_map(|one| number(&one.path())).collect();
            found.sort();
            found
        };
        let parts = if row.busy == 0 && depth < 4 { under() } else { Vec::new() };
        if parts.is_empty() {
            into.push(row.busy);
        }
        for part in parts {
            self.busy(blocks, &part, self.0.get(&part).copied().unwrap_or_default(), depth + 1, into);
        }
    }
}

/// The `major:minor` a folder of `/sys` belongs to.
fn number(dir: &Path) -> Option<String> {
    Some(std::fs::read_to_string(dir.join("dev")).ok()?.trim().to_string())
}

/// What a process has read from and written to disks so far. The system tells it of the
/// signed-in user's own processes alone.
pub fn of_process(proc_dir: &Path, pid: u32) -> Option<Flow> {
    let text = std::fs::read_to_string(proc_dir.join(pid.to_string()).join("io")).ok()?;
    let of = |name: &str| text.lines().find_map(|line| line.strip_prefix(name)?.strip_prefix(':')?.trim().parse::<u64>().ok());
    // What was written and deleted before it reached the disk is taken off again.
    Some(Flow { read: of("read_bytes")?, write: of("write_bytes")?.saturating_sub(of("cancelled_write_bytes").unwrap_or(0)) })
}

/// Every user's bytes a second, as a monitor that may read them leaves them: lines of name, read
/// and written, under a line `# scanned_at_unix=<time>`. `None` without the file or when it is old.
pub fn of_users(file: &Path, now: i64) -> Option<Vec<(String, Flow)>> {
    let text = std::fs::read_to_string(file).ok()?;
    let at: f64 = text.lines().find_map(|line| line.strip_prefix("# scanned_at_unix="))?.trim().parse().ok()?;
    if (now - at as i64).abs() > OLD {
        return None;
    }
    let row = |line: &str| {
        let mut parts = line.split('\t');
        let name = parts.next().filter(|name| !name.is_empty() && !name.starts_with('#'))?;
        let mut rate = || parts.next()?.trim().parse::<f64>().ok().map(|rate| rate.max(0.0) as u64);
        Some((name.to_string(), Flow { read: rate()?, write: rate()? }))
    };
    Some(text.lines().filter_map(row).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(path: std::path::PathBuf, text: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    /// Two disks under a RAID with one partition, as `/sys` and `/proc/diskstats` show them on a
    /// kernel where neither the RAID nor its partition counts everything.
    #[test]
    fn a_partition_of_a_software_raid_has_the_flow_of_the_whole_and_the_busy_time_of_its_disks() {
        let dir = tempfile::tempdir().unwrap();
        let sys = dir.path().join("sys");
        for (name, device) in [("md0", "9:0"), ("md0/md0p1", "259:6"), ("sda", "8:0"), ("sdb", "8:16")] {
            put(sys.join(name).join("dev"), &format!("{device}\n"));
        }
        put(sys.join("md0/md0p1/partition"), "1\n");
        std::fs::create_dir(sys.join("md0/slaves")).unwrap();
        let blocks = dir.path().join("blocks");
        std::fs::create_dir(&blocks).unwrap();
        for (name, device) in [("md0", "9:0"), ("md0/md0p1", "259:6"), ("sda", "8:0"), ("sdb", "8:16")] {
            std::os::unix::fs::symlink(sys.join(name), blocks.join(device)).unwrap();
        }
        for disk in ["sda", "sdb"] {
            std::os::unix::fs::symlink(sys.join(disk), sys.join("md0/slaves").join(disk)).unwrap();
        }
        let read = |sectors: u64, busy: [u64; 2]| {
            let text = format!(
                "   8 0 sda 1 0 2 3 4 0 5 6 0 {} 7\n   8 16 sdb 1 0 2 3 4 0 5 6 0 {} 7\n   9 0 md0 9 0 {sectors} 0 9 0 {} 0 0 0 0\n 259 6 md0p1 0 0 0 0 0 0 0 0 0 0 0\nnot a row\n",
                busy[0],
                busy[1],
                sectors * 2
            );
            put(dir.path().join("proc/diskstats"), &text);
            devices(&dir.path().join("proc")).counted(&blocks, "259:6").unwrap()
        };
        let before = read(100, [1000, 1000]);
        let after = read(300, [1500, 2000]);
        let seen = after.since(&before, 2.0);
        assert_eq!(seen.flow, Flow { read: 100 * 512, write: 200 * 512 });
        assert_eq!(seen.busy, 0.5, "the busier of the two");
        assert!(devices(&dir.path().join("proc")).counted(&blocks, "0:42").is_none(), "no disk of this machine");
    }
}
