//! GPUs and the processes on them, as `nvidia-smi` reports them.

use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const MIB: u64 = 1024 * 1024;

#[derive(Debug, Clone, PartialEq)]
pub struct Gpu {
    pub index: u32,
    pub uuid: String,
    pub name: String,
    /// 0 to 1; `None` when the card does not say.
    pub busy: Option<f64>,
    pub memory_used: u64,
    pub memory_total: u64,
    pub temperature: Option<i64>,
}

/// One process holding memory on a GPU.
#[derive(Debug, Clone, PartialEq)]
pub struct App {
    pub uuid: String,
    pub pid: u32,
    pub memory: u64,
}

/// What the program printed, or nothing if it failed or was not done by `until`.
fn run(program: &Path, query: &str, until: Instant) -> Option<String> {
    let mut child = Command::new(program)
        .args([query, "--format=csv,noheader,nounits"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    // The answer is a few lines, well within what the pipe holds, so waiting first is safe.
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < until => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                // Collected if it goes at once; one that cannot be killed is not waited for.
                for _ in 0..10 {
                    if !matches!(child.try_wait(), Ok(None)) {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
                return None;
            }
        }
    };
    let mut text = String::new();
    child.stdout.take()?.read_to_string(&mut text).ok()?;
    status.success().then_some(text)
}

pub fn parse_gpus(text: &str) -> Vec<Gpu> {
    text.lines()
        .filter_map(|line| {
            let f: Vec<&str> = line.split(',').map(str::trim).collect();
            if f.len() != 7 {
                return None;
            }
            Some(Gpu {
                index: f[0].parse().ok()?,
                uuid: f[1].to_string(),
                name: f[2].to_string(),
                busy: f[3].parse::<f64>().ok().map(|percent| percent / 100.0),
                memory_used: f[4].parse::<u64>().unwrap_or(0) * MIB,
                memory_total: f[5].parse::<u64>().unwrap_or(0) * MIB,
                temperature: f[6].parse().ok(),
            })
        })
        .collect()
}

pub fn parse_apps(text: &str) -> Vec<App> {
    text.lines()
        .filter_map(|line| {
            let f: Vec<&str> = line.split(',').map(str::trim).collect();
            if f.len() != 3 {
                return None;
            }
            Some(App { uuid: f[0].to_string(), pid: f[1].parse().ok()?, memory: f[2].parse::<u64>().unwrap_or(0) * MIB })
        })
        .collect()
}

/// The GPUs and what runs on them, or `None` when `nvidia-smi` failed or took longer
/// than `wait` for both of its answers together.
pub fn read(program: &Path, wait: Duration) -> Option<(Vec<Gpu>, Vec<App>)> {
    let until = Instant::now() + wait;
    let gpus = run(program, "--query-gpu=index,uuid,name,utilization.gpu,memory.used,memory.total,temperature.gpu", until)?;
    let apps = run(program, "--query-compute-apps=gpu_uuid,pid,used_memory", until)?;
    Some((parse_gpus(&gpus), parse_apps(&apps)))
}
