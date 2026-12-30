//! What the machine is doing right now: CPU, memory, disks, GPUs, who uses them, and
//! the signed-in user's own jobs. Nothing is measured unless somebody asks.

pub mod gpu;
pub mod homes;
pub mod io;
pub mod processes;
pub mod system;

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use serde::Serialize;

use crate::app::AppState;
use crate::config::Config;
use io::Flow;
use processes::Process;

/// A sample this young is given again instead of measuring anew, in seconds.
const FRESH: i64 = 1;
/// Counters older than this are too old to compare against, in seconds.
const STALE: i64 = 30;
/// After `nvidia-smi` failed, it is not asked again for this long, in seconds.
const GPU_REST: i64 = 60;
/// Where the kernel tells of a device by its number, and of what it is put together from.
const BLOCKS: &str = "/sys/dev/block";
/// Where a monitor may leave every user's disk reads and writes, in the state folder.
const USER_IO: &str = "user-io.tsv";
const USERS_SHOWN: usize = 8;
const COMMAND_LIMIT: usize = 200;
const SHELLS: [&str; 7] = ["sh", "bash", "zsh", "fish", "dash", "ksh", "tcsh"];

#[derive(Debug, Clone, Default, Serialize)]
pub struct Sample {
    pub at: i64,
    pub cpu: Cpu,
    pub memory: system::Memory,
    pub disks: Vec<system::Disk>,
    pub gpus: Vec<Gpu>,
    pub users: Vec<User>,
    /// The part of the last ten seconds, 0 to 1, in which something waited for a disk.
    pub io_stall: Option<f64>,
    /// Who reads and writes, the most first; only the signed-in user where no monitor tells of the others.
    pub io_users: Vec<IoUser>,
    pub jobs: Vec<Job>,
}

/// One user's bytes a second.
#[derive(Debug, Clone, Serialize)]
pub struct IoUser {
    pub name: String,
    pub mine: bool,
    #[serde(flatten)]
    pub flow: Flow,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Cpu {
    pub cores: u32,
    /// 0 to 1; `None` until two samples can be compared.
    pub busy: Option<f64>,
    pub load: [f64; 3],
}

#[derive(Debug, Clone, Serialize)]
pub struct Gpu {
    pub index: u32,
    pub name: String,
    pub busy: Option<f64>,
    pub memory_used: u64,
    pub memory_total: u64,
    pub temperature: Option<i64>,
    pub users: Vec<GpuUser>,
}

#[derive(Debug, Clone, Serialize)]
pub struct GpuUser {
    pub name: String,
    pub mine: bool,
    pub memory: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct User {
    pub name: String,
    pub mine: bool,
    /// Cores in use.
    pub cpu: f64,
    pub memory: u64,
    pub gpu_memory: u64,
}

/// One process group of the signed-in user.
#[derive(Debug, Clone, Serialize)]
pub struct Job {
    /// Names the job across samples: its process group and terminal session.
    pub id: String,
    pub pid: u32,
    pub started: i64,
    pub command: String,
    pub cpu: f64,
    pub memory: u64,
    pub gpu_memory: u64,
    /// Bytes read from and written to disks a second; `None` until two readings can be compared.
    pub io: Option<Flow>,
    pub processes: usize,
    pub foreground: bool,
    pub pane: Option<PaneRef>,
}

/// Where a tmux pane is, and the process it runs.
#[derive(Debug, Clone, Serialize)]
pub struct PaneRef {
    #[serde(skip)]
    pub pid: u32,
    pub session: String,
    pub window: String,
    pub pane: String,
}

/// What the previous reading saw, to tell how much time was used since.
struct Counters {
    cpu: system::CpuTicks,
    /// By pid: start time and CPU ticks.
    ticks: HashMap<u32, (u64, u64)>,
    io: IoCounters,
}

struct IoCounters {
    /// Seconds since boot.
    at: Option<f64>,
    /// By the device's number.
    disks: HashMap<String, io::Counted>,
    /// The signed-in user's processes, by pid: start time and bytes.
    mine: HashMap<u32, (u64, Flow)>,
}

fn counters(config: &Config, cpu: system::CpuTicks, all: &[Process], disks: &[system::Disk]) -> Counters {
    let me = me();
    let devices = io::devices(&config.proc_dir);
    let counted = |disk: &system::Disk| Some((disk.device.clone(), devices.counted(Path::new(BLOCKS), &disk.device)?));
    let io = IoCounters {
        at: io::uptime(&config.proc_dir),
        disks: disks.iter().filter_map(counted).collect(),
        mine: all.iter().filter(|p| p.uid == me).filter_map(|p| Some((p.pid, (p.start, io::of_process(&config.proc_dir, p.pid)?)))).collect(),
    };
    Counters { cpu, ticks: all.iter().map(|p| (p.pid, (p.start, p.ticks))).collect(), io }
}

fn me() -> u32 {
    // SAFETY: getuid has no preconditions.
    unsafe { libc::getuid() }
}

#[derive(Default)]
struct Kept {
    at: i64,
    counters: Option<Counters>,
    sample: Option<Arc<Sample>>,
    /// `nvidia-smi` is left alone until then.
    gpu_rests_until: i64,
}

#[derive(Default)]
pub struct Sampler {
    kept: tokio::sync::Mutex<Kept>,
}

impl Sampler {
    pub async fn sample(&self, state: &AppState) -> Arc<Sample> {
        let mut kept = self.kept.lock().await;
        let now = state.clock.now();
        if let Some(sample) = kept.sample.as_ref().filter(|_| now - kept.at < FRESH) {
            return sample.clone();
        }
        let config = state.config.clone();
        if kept.counters.is_none() || now - kept.at > STALE {
            let from = config.clone();
            kept.counters = tokio::task::spawn_blocking(move || {
                counters(&from, system::cpu_ticks(&from.proc_dir), &processes::read(&from.proc_dir), &system::disks(&from.disks))
            })
            .await
            .ok();
            tokio::time::sleep(config.sample_gap).await;
        }
        let panes = panes(state).await;
        let before = kept.counters.take();
        let ask_gpus = now >= kept.gpu_rests_until;
        let taken = tokio::task::spawn_blocking(move || take(&config, now, before.as_ref(), &panes, ask_gpus)).await;
        let (sample, after, gpus_failed) = match taken {
            Ok((sample, after, gpus_failed)) => (Arc::new(sample), Some(after), gpus_failed),
            Err(_) => (Arc::new(Sample { at: now, ..Sample::default() }), None, false),
        };
        // Dated when it was finished, so a request that waited for it is given this one.
        let done = state.clock.now();
        let gpu_rests_until = if gpus_failed { done + GPU_REST } else { kept.gpu_rests_until };
        *kept = Kept { at: done, counters: after, sample: Some(sample.clone()), gpu_rests_until };
        sample
    }
}

async fn panes(state: &AppState) -> Vec<PaneRef> {
    let Ok(snapshot) = crate::tmux::list::snapshot(&state.tmux).await else { return Vec::new() };
    let mut found = Vec::new();
    for session in &snapshot.sessions {
        for window in &session.windows {
            for pane in &window.panes {
                found.push(PaneRef { pid: pane.pid, session: session.name.clone(), window: window.id.to_string(), pane: pane.id.to_string() });
            }
        }
    }
    found
}

fn page_size() -> u64 {
    // SAFETY: sysconf has no preconditions.
    (unsafe { libc::sysconf(libc::_SC_PAGESIZE) }).max(1) as u64
}

fn ticks_per_second() -> i64 {
    // SAFETY: sysconf has no preconditions.
    (unsafe { libc::sysconf(libc::_SC_CLK_TCK) }).max(1)
}

/// The sample, the counters to compare the next one with, and whether `nvidia-smi` failed.
fn take(config: &Config, now: i64, before: Option<&Counters>, panes: &[PaneRef], ask_gpus: bool) -> (Sample, Counters, bool) {
    let cpu = system::cpu_ticks(&config.proc_dir);
    let all = processes::read(&config.proc_dir);
    let asked = config.nvidia_smi.as_deref().filter(|_| ask_gpus).map(|program| gpu::read(program, config.gpu_wait));
    let gpus_failed = matches!(asked, Some(None));
    let (gpus, apps) = asked.flatten().unwrap_or_default();
    let me = me();
    let mut disks = system::disks(&config.disks);
    let after = counters(config, cpu, &all, &disks);

    // Machine time that passed since the last reading; a process's share of it, times
    // the number of cores, is how many cores it kept busy.
    let passed = before.map_or(0, |b| cpu.total.saturating_sub(b.cpu.total));
    let busy = before.filter(|_| passed > 0).map(|b| cpu.busy.saturating_sub(b.cpu.busy) as f64 / passed as f64);
    let cores_of = |p: &Process| -> f64 {
        let Some((start, ticks)) = before.and_then(|b| b.ticks.get(&p.pid)) else { return 0.0 };
        if *start != p.start || passed == 0 {
            return 0.0;
        }
        p.ticks.saturating_sub(*ticks) as f64 / passed as f64 * cpu.cores as f64
    };
    let by_pid: HashMap<u32, &Process> = all.iter().map(|p| (p.pid, p)).collect();
    let gpu_of = |pid: u32| -> u64 { apps.iter().filter(|a| a.pid == pid).map(|a| a.memory).sum() };
    let page = page_size();

    let mut names: HashMap<u32, String> = HashMap::new();
    let mut name = |uid: u32| names.entry(uid).or_insert_with(|| processes::user_name(uid)).clone();

    let mut totals: HashMap<u32, User> = HashMap::new();
    for p in &all {
        let user = totals.entry(p.uid).or_insert_with(|| User { name: name(p.uid), mine: p.uid == me, cpu: 0.0, memory: 0, gpu_memory: 0 });
        user.cpu += cores_of(p);
        user.memory += p.pages * page;
        user.gpu_memory += gpu_of(p.pid);
    }
    let mut users: Vec<User> = totals.into_values().collect();
    users.sort_by(|a, b| b.gpu_memory.cmp(&a.gpu_memory).then(b.cpu.total_cmp(&a.cpu)).then(b.memory.cmp(&a.memory)).then(a.name.cmp(&b.name)));
    keep_first(&mut users, |user| user.mine);

    let gpus = gpus
        .into_iter()
        .map(|g| {
            let mut on: HashMap<u32, u64> = HashMap::new();
            for app in apps.iter().filter(|a| a.uuid == g.uuid) {
                if let Some(p) = by_pid.get(&app.pid) {
                    *on.entry(p.uid).or_default() += app.memory;
                }
            }
            let mut users: Vec<GpuUser> = on.into_iter().map(|(uid, memory)| GpuUser { name: name(uid), mine: uid == me, memory }).collect();
            users.sort_by(|a, b| b.memory.cmp(&a.memory).then(a.name.cmp(&b.name)));
            Gpu { index: g.index, name: g.name, busy: g.busy, memory_used: g.memory_used, memory_total: g.memory_total, temperature: g.temperature, users }
        })
        .collect();

    // The counters of the disks and of the processes are compared over the time between them.
    let then = before.map(|b| &b.io);
    let seconds = then.and_then(|then| Some(after.io.at? - then.at?)).filter(|seconds| *seconds > 0.0);
    for disk in &mut disks {
        let both = after.io.disks.get(&disk.device).zip(then.and_then(|then| then.disks.get(&disk.device)));
        disk.io = both.zip(seconds).map(|((now, then), seconds)| now.since(then, seconds));
    }
    let io_of = |p: &Process| -> Option<Flow> {
        let seconds = seconds?;
        let ((start, now), (started, then)) = after.io.mine.get(&p.pid).zip(then?.mine.get(&p.pid))?;
        (start == started).then(|| now.per_second(*then, seconds))
    };
    let mut io_users: Vec<IoUser> = match io::of_users(&config.state_dir.join(USER_IO), now) {
        Some(told) => {
            let own = name(me);
            told.into_iter().map(|(name, flow)| IoUser { mine: name == own, name, flow }).filter(|user| user.mine || user.flow.sum() > 0).collect()
        }
        None => sum(all.iter().map(&io_of)).map(|flow| IoUser { name: name(me), mine: true, flow }).into_iter().collect(),
    };
    io_users.sort_by(|a, b| b.flow.sum().cmp(&a.flow.sum()).then(a.name.cmp(&b.name)));
    keep_first(&mut io_users, |user| user.mine);

    let jobs = jobs(config, &all, me, panes, &cores_of, &gpu_of, &io_of, cpu.boot);
    let sample = Sample {
        at: now,
        cpu: Cpu { cores: cpu.cores, busy, load: system::load(&config.proc_dir) },
        memory: system::memory(&config.proc_dir),
        disks,
        gpus,
        users,
        io_stall: io::stall(&config.proc_dir),
        io_users,
        jobs,
    };
    (sample, after, gpus_failed)
}

/// The first few, and the signed-in user after them when not among them.
fn keep_first<T>(users: &mut Vec<T>, mine: impl Fn(&T) -> bool) {
    let own = users.iter().position(mine).filter(|at| *at >= USERS_SHOWN).map(|at| users.remove(at));
    users.truncate(USERS_SHOWN);
    users.extend(own);
}

/// All together; `None` when none of them could be told.
fn sum(flows: impl Iterator<Item = Option<Flow>>) -> Option<Flow> {
    flows.flatten().reduce(|mut all, one| {
        all.add(one);
        all
    })
}

fn jobs(
    config: &Config,
    all: &[Process],
    me: u32,
    panes: &[PaneRef],
    cores_of: &dyn Fn(&Process) -> f64,
    gpu_of: &dyn Fn(u32) -> u64,
    io_of: &dyn Fn(&Process) -> Option<Flow>,
    boot: i64,
) -> Vec<Job> {
    let by_pid: HashMap<u32, &Process> = all.iter().map(|p| (p.pid, p)).collect();
    // The terminal session of each pane, with the pane's own process.
    let mut pane_of: HashMap<u32, (&PaneRef, &Process)> = HashMap::new();
    for pane in panes {
        if let Some(process) = by_pid.get(&pane.pid) {
            pane_of.entry(process.session).or_insert((pane, process));
        }
    }
    let mut groups: HashMap<u32, Vec<&Process>> = HashMap::new();
    for p in all.iter().filter(|p| p.uid == me) {
        groups.entry(p.group).or_default().push(p);
    }
    let own = std::process::id();
    let page = page_size();
    let mut found = Vec::new();
    for (group, mut members) in groups {
        members.sort_by_key(|p| p.pid);
        let leader = members.iter().find(|p| p.pid == group).copied().unwrap_or(members[0]);
        let cpu: f64 = members.iter().map(|p| cores_of(p)).sum();
        let memory: u64 = members.iter().map(|p| p.pages * page).sum();
        let gpu_memory: u64 = members.iter().map(|p| gpu_of(p.pid)).sum();
        let pane = pane_of.get(&leader.session).copied();
        let foreground = match pane {
            Some((_, shell)) => {
                // A shell alone in the pane's own group is waiting at its prompt. With company
                // it is running a script as the pane's command, and that is a job.
                if group == shell.group && members.len() == 1 && SHELLS.contains(&shell.comm.trim_start_matches('-')) {
                    continue;
                }
                shell.foreground == group as i64
            }
            None => {
                let heavy = cpu >= 0.05 || gpu_memory > 0 || memory >= 1 << 30;
                let ours = members.iter().any(|p| p.pid == own || p.comm.starts_with("tmux"));
                if !heavy || ours {
                    continue;
                }
                false
            }
        };
        found.push(Job {
            id: format!("{}:{}", group, leader.session),
            pid: leader.pid,
            started: boot + leader.start as i64 / ticks_per_second(),
            command: processes::command_line(&config.proc_dir, leader.pid, COMMAND_LIMIT).unwrap_or_else(|| leader.comm.clone()),
            cpu,
            memory,
            gpu_memory,
            io: sum(members.iter().map(|p| io_of(p))),
            processes: members.len(),
            foreground,
            pane: pane.map(|(pane, _)| pane.clone()),
        });
    }
    found.sort_by(|a, b| b.gpu_memory.cmp(&a.gpu_memory).then(b.cpu.total_cmp(&a.cpu)).then(b.memory.cmp(&a.memory)).then(a.pid.cmp(&b.pid)));
    found
}

/// Whether each job (by id, `group:session`) still has a running process. The process
/// that started a job may be gone while the rest of its group works on.
pub fn alive(config: &Config, ids: &[String]) -> Vec<bool> {
    let all = processes::read(&config.proc_dir);
    ids.iter()
        .map(|id| {
            let Some((group, session)) = id.split_once(':') else { return false };
            let (Ok(group), Ok(session)) = (group.parse::<u32>(), session.parse::<u32>()) else { return false };
            all.iter().any(|p| p.group == group && p.session == session)
        })
        .collect()
}
