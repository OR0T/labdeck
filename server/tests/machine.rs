mod common;
use std::path::{Path, PathBuf};
use std::time::Duration;

use common::tmux::TestTmux;
use common::{spawn_app_with, TestApp};
use labdeck::auth::Clock;
use labdeck::config::Config;
use serde_json::{json, Value};

const MIB: u64 = 1024 * 1024;

fn put(dir: &Path, name: &str, text: &str) {
    let path = dir.join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// A made-up /proc/stat for a machine with two cores, booted at 1700000000.
fn cpu(proc_dir: &Path, user: u64, system: u64, idle: u64) {
    let text = format!("cpu  {user} 0 {system} {idle} 0 0 0 0 0 0\ncpu0 1 0 1 1 0 0 0 0 0 0\ncpu1 1 0 1 1 0 0 0 0 0 0\nintr 5\nbtime 1700000000\n");
    put(proc_dir, "stat", &text);
}

struct Process<'a> {
    pid: u32,
    comm: &'a str,
    group: u32,
    session: u32,
    foreground: u32,
    ticks: u64,
    start: u64,
    pages: u64,
    uid: u32,
    command: &'a [&'a str],
}

fn process(proc_dir: &Path, p: &Process<'_>) {
    let Process { pid, comm, group, session, foreground, ticks, start, pages, uid, .. } = *p;
    let stat = format!("{pid} ({comm}) S 1 {group} {session} 34816 {foreground} 0 0 0 0 0 {ticks} 0 0 0 20 0 1 0 {start} 1000000 {pages} 0 0\n");
    put(proc_dir, &format!("{pid}/stat"), &stat);
    put(proc_dir, &format!("{pid}/status"), &format!("Name:\t{comm}\nUid:\t{uid}\t{uid}\t{uid}\t{uid}\nGid:\t1\t1\t1\t1\n"));
    put(proc_dir, &format!("{pid}/cmdline"), &p.command.iter().map(|part| format!("{part}\0")).collect::<String>());
}

fn me() -> u32 {
    unsafe { libc::getuid() }
}

fn plain(pid: u32, uid: u32, ticks: u64, pages: u64) -> Process<'static> {
    Process { pid, comm: "work", group: pid, session: pid, foreground: 0, ticks, start: 100, pages, uid, command: &["work"] }
}

/// A stand-in for nvidia-smi that prints the files next to it.
fn smi(dir: &Path, gpus: &str, apps: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    put(dir, "gpus", gpus);
    put(dir, "apps", apps);
    let script = dir.join("nvidia-smi");
    std::fs::write(&script, "#!/bin/sh\ncase \"$1\" in --query-gpu=*) cat \"$(dirname \"$0\")/gpus\";; *) cat \"$(dirname \"$0\")/apps\";; esac\n").unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    script
}

async fn app_with(adjust: impl FnOnce(&mut Config)) -> (TestApp, reqwest::Client) {
    let app = spawn_app_with(|config| {
        config.sample_gap = Duration::from_millis(10);
        config.nvidia_smi = None;
        adjust(config);
    })
    .await;
    let client = app.login().await;
    (app, client)
}

async fn machine(app: &TestApp, client: &reqwest::Client) -> Value {
    let response = client.get(app.url("/api/machine")).send().await.unwrap();
    assert_eq!(response.status(), 200);
    response.json().await.unwrap()
}

/// Two samples with 600 ticks of machine time between them.
async fn second_sample(app: &TestApp, client: &reqwest::Client) -> Value {
    cpu(app.proc_dir.path(), 100, 100, 800);
    machine(app, client).await;
    cpu(app.proc_dir.path(), 400, 200, 1000);
    app.clock.advance(5);
    machine(app, client).await
}

fn close(value: &Value, expected: f64) -> bool {
    value.as_f64().is_some_and(|v| (v - expected).abs() < 0.001)
}

#[tokio::test]
async fn machine_needs_sign_in() {
    let (app, _) = app_with(|_| {}).await;
    assert_eq!(app.client.get(app.url("/api/machine")).send().await.unwrap().status(), 401);
    let alive = app.client.post(app.url("/api/machine/alive")).json(&json!({"jobs": []})).send().await.unwrap();
    assert!(alive.status() == 401 || alive.status() == 403, "{}", alive.status());
}

#[tokio::test]
async fn cpu_busy_is_the_share_of_non_idle_time_between_two_samples() {
    let (app, client) = app_with(|_| {}).await;
    cpu(app.proc_dir.path(), 100, 100, 800);
    let first = machine(&app, &client).await;
    assert_eq!(first["cpu"]["cores"], 2);
    assert_eq!(first["cpu"]["busy"], Value::Null, "nothing moved between the two readings");

    cpu(app.proc_dir.path(), 400, 200, 1000);
    // Asked again at once, the answer is the one just given.
    assert_eq!(machine(&app, &client).await["cpu"]["busy"], Value::Null);
    app.clock.advance(5);
    let second = machine(&app, &client).await;
    assert!(close(&second["cpu"]["busy"], 400.0 / 600.0), "{}", second["cpu"]);
    assert_eq!(second["at"], app.clock.now());
}

#[tokio::test]
async fn memory_and_load_come_from_proc() {
    let (app, client) = app_with(|_| {}).await;
    cpu(app.proc_dir.path(), 1, 1, 1);
    put(app.proc_dir.path(), "meminfo", "MemTotal:        1000 kB\nMemFree:           1 kB\nMemAvailable:     400 kB\nSwapCached:        7 kB\nSwapTotal:        200 kB\nSwapFree:          50 kB\n");
    put(app.proc_dir.path(), "loadavg", "1.50 2.25 3.00 1/200 4242\n");
    let sample = machine(&app, &client).await;
    assert_eq!(sample["memory"], json!({"total": 1_024_000, "available": 409_600, "swap_total": 204_800, "swap_free": 51_200}));
    assert_eq!(sample["cpu"]["load"], json!([1.5, 2.25, 3.0]));
}

#[tokio::test]
async fn disks_report_each_file_system_once() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("sub")).unwrap();
    let disks = vec![dir.path().to_path_buf(), dir.path().join("sub"), dir.path().join("missing")];
    let (app, client) = app_with(|config| config.disks = disks).await;
    let sample = machine(&app, &client).await;
    let found = sample["disks"].as_array().unwrap();
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0]["path"], dir.path().to_str().unwrap());
    assert!(found[0]["total"].as_u64().unwrap() > 0);
    assert!(found[0]["available"].as_u64().unwrap() <= found[0]["total"].as_u64().unwrap());
}

/// What the system tells of the disk `dir` is on, and of what a process of the user has done.
fn disk_counters(proc_dir: &Path, dir: &Path, up: f64, sectors: [u64; 2], busy: u64) {
    use std::os::unix::fs::MetadataExt;
    let dev = std::fs::metadata(dir).unwrap().dev();
    put(proc_dir, "uptime", &format!("{up:.2} 1.00\n"));
    put(proc_dir, "diskstats", &format!("{:4} {:7} disk 5 0 {} 1 6 0 {} 2 0 {busy} 3 0 0 0 0\n", libc::major(dev), libc::minor(dev), sectors[0], sectors[1]));
}

fn process_io(proc_dir: &Path, pid: u32, read: u64, write: u64, cancelled: u64) {
    put(proc_dir, &format!("{pid}/io"), &format!("rchar: 1\nwchar: 2\nsyscr: 3\nsyscw: 4\nread_bytes: {read}\nwrite_bytes: {write}\ncancelled_write_bytes: {cancelled}\n"));
}

#[tokio::test]
async fn reads_and_writes_are_told_per_disk_user_and_job() {
    let dir = tempfile::tempdir().unwrap();
    let disks = vec![dir.path().to_path_buf()];
    let (app, client) = app_with(|config| config.disks = disks).await;
    let told = app.state_dir.path().join("user-io.tsv");
    let proc_dir = app.proc_dir.path();
    let gib_pages = (1u64 << 30) / unsafe { libc::sysconf(libc::_SC_PAGESIZE) } as u64;
    process(proc_dir, &plain(700, me(), 0, gib_pages + 1));
    process(proc_dir, &plain(900, me() + 1, 0, 10));
    process_io(proc_dir, 700, 1000, 5000, 1000);
    disk_counters(proc_dir, dir.path(), 100.0, [1000, 2000], 500);
    put(proc_dir, "pressure/io", "some avg10=12.50 avg60=1.00 avg300=0.10 total=5\nfull avg10=3.00 avg60=1.00 avg300=0.10 total=4\n");
    cpu(proc_dir, 100, 100, 800);
    let first = machine(&app, &client).await;
    assert_eq!(first["disks"][0]["io"], Value::Null, "no time passed between the two readings");
    assert_eq!(first["io_users"], json!([]));
    assert!(close(&first["io_stall"], 0.125));

    process_io(proc_dir, 700, 3000, 9000, 2000);
    disk_counters(proc_dir, dir.path(), 102.0, [1400, 2100], 1500);
    app.clock.advance(5);
    let sample = machine(&app, &client).await;
    assert_eq!(sample["disks"][0]["io"], json!({"read": 400 * 512 / 2, "write": 100 * 512 / 2, "busy": 0.5}));
    assert!(sample["disks"][0].get("device").is_none());
    // Nobody tells of the others here: the system lets each see only their own.
    let mine = json!({"read": 1000, "write": 1500});
    assert_eq!(sample["io_users"].as_array().unwrap().len(), 1);
    assert_eq!(sample["io_users"][0]["mine"], true);
    assert_eq!([&sample["io_users"][0]["read"], &sample["io_users"][0]["write"]], [&mine["read"], &mine["write"]]);
    let job = sample["jobs"].as_array().unwrap().iter().find(|j| j["pid"] == 700).unwrap();
    assert_eq!(job["io"], mine);

    // A monitor's numbers are for everyone; who does nothing is left out, but never me.
    let own = sample["io_users"][0]["name"].as_str().unwrap().to_string();
    let scan = |at: i64| format!("# cache\n# scanned_at_unix={at}\nidle\t0\t0\n{own}\t0\t0\nkim\t10\t500\nlee\t4000.7\t0\nbroken\tx\n");
    std::fs::write(&told, scan(app.clock.now())).unwrap();
    app.clock.advance(5);
    let sample = machine(&app, &client).await;
    assert_eq!(
        sample["io_users"],
        json!([{"name": "lee", "mine": false, "read": 4000, "write": 0}, {"name": "kim", "mine": false, "read": 10, "write": 500}, {"name": own, "mine": true, "read": 0, "write": 0}])
    );
    // One that has stopped is not believed.
    std::fs::write(&told, scan(app.clock.now() - 3600)).unwrap();
    app.clock.advance(5);
    let sample = machine(&app, &client).await;
    assert!(sample["io_users"].as_array().unwrap().iter().all(|user| user["mine"] == true));
}

#[tokio::test]
async fn gpus_come_from_nvidia_smi_and_odd_values_are_left_empty() {
    let dir = tempfile::tempdir().unwrap();
    let script = smi(
        dir.path(),
        "0, GPU-aaa, NVIDIA GeForce RTX 2080 Ti, 37, 1024, 11264, 61\n1, GPU-bbb, NVIDIA GeForce RTX 4060, [N/A], 2, 8188, [Not Supported]\nnot a row\n",
        "",
    );
    let (app, client) = app_with(|config| config.nvidia_smi = Some(script)).await;
    let sample = machine(&app, &client).await;
    assert_eq!(
        sample["gpus"],
        json!([
            {"index": 0, "name": "NVIDIA GeForce RTX 2080 Ti", "busy": 0.37, "memory_used": 1024 * MIB, "memory_total": 11264 * MIB, "temperature": 61, "users": []},
            {"index": 1, "name": "NVIDIA GeForce RTX 4060", "busy": null, "memory_used": 2 * MIB, "memory_total": 8188 * MIB, "temperature": null, "users": []},
        ])
    );
}

#[tokio::test]
async fn a_missing_or_stuck_nvidia_smi_leaves_gpus_out() {
    let (app, client) = app_with(|_| {}).await;
    assert_eq!(machine(&app, &client).await["gpus"], json!([]));

    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let stuck = dir.path().join("nvidia-smi");
    std::fs::write(&stuck, "#!/bin/sh\nsleep 30\n").unwrap();
    std::fs::set_permissions(&stuck, std::fs::Permissions::from_mode(0o755)).unwrap();
    let (app, client) = app_with(|config| {
        config.nvidia_smi = Some(stuck);
        config.gpu_wait = Duration::from_millis(300);
    })
    .await;
    let started = std::time::Instant::now();
    assert_eq!(machine(&app, &client).await["gpus"], json!([]));
    assert!(started.elapsed() < Duration::from_secs(5), "{:?}", started.elapsed());
}

#[tokio::test]
async fn users_are_totalled_and_mine_is_always_listed() {
    let dir = tempfile::tempdir().unwrap();
    let script = smi(dir.path(), "0, GPU-aaa, Test GPU, 90, 3000, 8000, 70\n", "GPU-aaa, 200, 2048\nGPU-aaa, 208, 512\nGPU-aaa, 999999, 7\n");
    let (app, client) = app_with(|config| config.nvidia_smi = Some(script)).await;
    let proc_dir = app.proc_dir.path();
    let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) } as u64;
    // Nine other users, each busier than me.
    for n in 0..9u32 {
        process(proc_dir, &plain(200 + n, 4242 + n, 0, 10));
    }
    process(proc_dir, &plain(300, 4242, 0, 20));
    process(proc_dir, &plain(100, me(), 0, 1000));
    cpu(proc_dir, 100, 100, 800);
    machine(&app, &client).await;
    for n in 0..9u32 {
        process(proc_dir, &plain(200 + n, 4242 + n, 300, 10));
    }
    process(proc_dir, &plain(300, 4242, 300, 20));
    process(proc_dir, &plain(100, me(), 150, 1000));
    cpu(proc_dir, 400, 200, 1000);
    app.clock.advance(5);
    let sample = machine(&app, &client).await;

    let users = sample["users"].as_array().unwrap();
    assert_eq!(users.len(), 9, "eight, and me: {users:?}");
    // 600 ticks passed on two cores, so 300 ticks are one core.
    assert_eq!(users[0], json!({"name": "4242", "mine": false, "cpu": 2.0, "memory": 30 * page, "gpu_memory": 2048 * MIB}));
    let mine: Vec<&Value> = users.iter().filter(|u| u["mine"] == true).collect();
    assert_eq!(mine.len(), 1);
    assert!(close(&mine[0]["cpu"], 0.5), "{}", mine[0]);
    assert_eq!(mine[0]["memory"], 1000 * page);
    assert_eq!(mine[0]["gpu_memory"], 0);
    assert_eq!(users.last().unwrap()["mine"], true);

    let on_gpu = sample["gpus"][0]["users"].as_array().unwrap();
    assert_eq!(on_gpu[0], json!({"name": "4242", "mine": false, "memory": 2048 * MIB}));
    assert_eq!(on_gpu[1], json!({"name": "4250", "mine": false, "memory": 512 * MIB}));
    assert_eq!(on_gpu.len(), 2, "a process that is gone is not counted: {on_gpu:?}");
}

#[tokio::test]
async fn commands_in_panes_and_heavy_ones_outside_are_jobs() {
    let tmux = TestTmux::start();
    let socket = tmux.socket.clone();
    let dir = tempfile::tempdir().unwrap();
    let script = smi(dir.path(), "0, GPU-aaa, Test GPU, 90, 3000, 8000, 70\n", "GPU-aaa, 501, 1024\n");
    let (app, client) = app_with(|config| {
        config.tmux_socket = Some(socket);
        config.nvidia_smi = Some(script);
    })
    .await;
    let shell: u32 = tmux.run(&["display-message", "-p", "-t", "base:0.0", "#{pane_pid}"]).parse().unwrap();
    let ids = tmux.run(&["display-message", "-p", "-t", "base:0.0", "#{window_id} #{pane_id}"]);
    let (window, pane) = ids.split_once(' ').unwrap();
    let proc_dir = app.proc_dir.path();
    let mine = me();
    let gib_pages = (1u64 << 30) / unsafe { libc::sysconf(libc::_SC_PAGESIZE) } as u64;
    let rows = |ticks: u64| {
        vec![
            Process { pid: shell, comm: "sh", group: shell, session: shell, foreground: 500, ticks: 0, start: 50, pages: 5, uid: mine, command: &["sh"] },
            // The command name may hold spaces and parentheses.
            Process { pid: 500, comm: "my (odd) prog", group: 500, session: shell, foreground: 500, ticks, start: 200, pages: 100, uid: mine, command: &["python", "train.py", "--lr", "0.1"] },
            Process { pid: 501, comm: "worker", group: 500, session: shell, foreground: 500, ticks, start: 210, pages: 50, uid: mine, command: &["worker"] },
            Process { pid: 600, comm: "sleep", group: 600, session: shell, foreground: 500, ticks: 0, start: 300, pages: 1, uid: mine, command: &["sleep", "1000"] },
            Process { pid: 700, comm: "big", group: 700, session: 700, foreground: 0, ticks: 0, start: 400, pages: gib_pages + 1, uid: mine, command: &["big"] },
            Process { pid: 800, comm: "small", group: 800, session: 800, foreground: 0, ticks: 0, start: 400, pages: 10, uid: mine, command: &["small"] },
            Process { pid: 900, comm: "theirs", group: 900, session: 900, foreground: 0, ticks, start: 400, pages: gib_pages + 1, uid: mine + 1, command: &["secret", "--token"] },
        ]
    };
    for row in rows(0) {
        process(proc_dir, &row);
    }
    cpu(proc_dir, 100, 100, 800);
    machine(&app, &client).await;
    for row in rows(150) {
        process(proc_dir, &row);
    }
    cpu(proc_dir, 400, 200, 1000);
    app.clock.advance(5);
    let sample = machine(&app, &client).await;

    let jobs = sample["jobs"].as_array().unwrap();
    let pids: Vec<u64> = jobs.iter().map(|j| j["pid"].as_u64().unwrap()).collect();
    assert_eq!(pids, [500, 700, 600], "GPU users first, then by CPU and memory: {jobs:?}");
    let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) } as u64;
    let in_pane = json!({"session": "base", "window": window, "pane": pane});
    assert_eq!(
        jobs[0],
        json!({"id": format!("500:{shell}"), "pid": 500, "started": 1_700_000_002, "command": "python train.py --lr 0.1", "cpu": 1.0, "memory": 150 * page,
               "gpu_memory": 1024 * MIB, "io": null, "processes": 2, "foreground": true, "pane": in_pane})
    );
    assert_eq!(jobs[1]["pane"], Value::Null);
    assert_eq!(jobs[1]["command"], "big");
    assert_eq!(jobs[2]["foreground"], false);
    assert_eq!(jobs[2]["pane"], in_pane);
    assert!(!sample.to_string().contains("secret"), "another user's command line is never read");

    let ask = |app: &TestApp| {
        let asked = json!({"jobs": [format!("500:{shell}"), "500:999", "77:1", "bad", ""]});
        let request = client.post(app.url("/api/machine/alive")).json(&asked);
        async move { request.send().await.unwrap().json::<Value>().await.unwrap() }
    };
    assert_eq!(ask(&app).await, json!({"alive": [true, false, false, false, false]}), "a reused group id is in another session");

    // The command that started the job ends; its worker carries on, and it is still the same job.
    std::fs::remove_dir_all(proc_dir.join("500")).unwrap();
    assert_eq!(ask(&app).await["alive"][0], true);
    app.clock.advance(5);
    let later = machine(&app, &client).await;
    let job = later["jobs"].as_array().unwrap().iter().find(|j| j["id"] == format!("500:{shell}")).expect("the job keeps its id").clone();
    assert_eq!(job["pid"], 501);
    assert_eq!(job["processes"], 1);
    // A worker that has ended but was not yet collected by its parent does not count.
    put(proc_dir, "501/stat", &format!("501 (worker) Z 1 500 {shell} 34816 500 0 0 0 0 0 0 0 0 0 20 0 1 0 210 0 0 0 0\n"));
    assert_eq!(ask(&app).await["alive"][0], false);
}

#[tokio::test]
async fn a_process_that_vanishes_or_is_half_written_is_skipped() {
    let (app, client) = app_with(|_| {}).await;
    let proc_dir = app.proc_dir.path();
    process(proc_dir, &plain(100, me(), 0, 10));
    put(proc_dir, "101/stat", "101 (gone");
    put(proc_dir, "102/status", "Uid:\t1\n");
    std::fs::create_dir_all(proc_dir.join("103")).unwrap();
    put(proc_dir, "self/stat", "not a process");
    let sample = second_sample(&app, &client).await;
    assert_eq!(sample["users"].as_array().unwrap().len(), 1, "{}", sample["users"]);
}

#[tokio::test]
async fn a_script_run_as_the_pane_itself_is_a_job() {
    let tmux = TestTmux::start();
    let socket = tmux.socket.clone();
    let (app, client) = app_with(|config| config.tmux_socket = Some(socket)).await;
    let pane: u32 = tmux.run(&["display-message", "-p", "-t", "base:0.0", "#{pane_pid}"]).parse().unwrap();
    let proc_dir = app.proc_dir.path();
    // `tmux new-window 'bash train.sh'`: the shell is the pane, and what it runs stays in its group.
    process(proc_dir, &Process { pid: pane, comm: "bash", group: pane, session: pane, foreground: pane, ticks: 0, start: 50, pages: 5, uid: me(), command: &["bash", "train.sh"] });
    process(proc_dir, &Process { pid: 510, comm: "python", group: pane, session: pane, foreground: pane, ticks: 0, start: 60, pages: 50, uid: me(), command: &["python", "train.py"] });
    let sample = second_sample(&app, &client).await;
    let jobs = sample["jobs"].as_array().unwrap();
    assert_eq!(jobs.len(), 1, "{jobs:?}");
    assert_eq!(jobs[0]["command"], "bash train.sh");
    assert_eq!(jobs[0]["processes"], 2);
    assert_eq!(jobs[0]["foreground"], true);
    assert_eq!(jobs[0]["pane"]["session"], "base");

    // The shell alone, waiting at its prompt, is not a job.
    std::fs::remove_dir_all(proc_dir.join("510")).unwrap();
    app.clock.advance(5);
    assert_eq!(machine(&app, &client).await["jobs"], json!([]));
}

#[tokio::test]
async fn a_stuck_nvidia_smi_is_left_alone_for_a_while() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let stuck = dir.path().join("nvidia-smi");
    // The first question is answered; the second never is.
    std::fs::write(&stuck, "#!/bin/sh\ncase \"$1\" in --query-gpu=*) echo '0, GPU-aaa, Test GPU, 1, 1, 2, 30';; *) sleep 30;; esac\n").unwrap();
    std::fs::set_permissions(&stuck, std::fs::Permissions::from_mode(0o755)).unwrap();
    let (app, client) = app_with(|config| {
        config.nvidia_smi = Some(stuck);
        config.gpu_wait = Duration::from_millis(400);
    })
    .await;
    let started = std::time::Instant::now();
    assert_eq!(machine(&app, &client).await["gpus"], json!([]));
    assert!(started.elapsed() < Duration::from_millis(900), "both questions share one wait: {:?}", started.elapsed());

    app.clock.advance(5);
    let started = std::time::Instant::now();
    assert_eq!(machine(&app, &client).await["gpus"], json!([]));
    assert!(started.elapsed() < Duration::from_millis(300), "not asked again so soon: {:?}", started.elapsed());

    // After a minute it gets another chance.
    app.clock.advance(61);
    let started = std::time::Instant::now();
    machine(&app, &client).await;
    assert!(started.elapsed() >= Duration::from_millis(400), "{:?}", started.elapsed());
}

#[tokio::test]
async fn a_sample_is_measured_anew_every_second() {
    let (app, client) = app_with(|_| {}).await;
    cpu(app.proc_dir.path(), 100, 100, 800);
    machine(&app, &client).await;
    cpu(app.proc_dir.path(), 400, 200, 1000);
    assert_eq!(machine(&app, &client).await["cpu"]["busy"], Value::Null, "the same second gives the same sample");
    app.clock.advance(1);
    assert!(close(&machine(&app, &client).await["cpu"]["busy"], 400.0 / 600.0));
}

/// Accounts as `getent passwd` tells them: "name uid home" each.
fn getent(dir: &Path, accounts: &[(&str, u32, &Path)]) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let lines: String = accounts.iter().map(|(name, uid, home)| format!("{name}:x:{uid}:100:Some One:{}:/bin/sh\n", home.display())).collect();
    put(dir, "accounts", &lines);
    let script = dir.join("getent");
    std::fs::write(&script, "#!/bin/sh\ncat \"$(dirname \"$0\")/accounts\"\n").unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    script
}

async fn homes(app: &TestApp, client: &reqwest::Client) -> Value {
    for _ in 0..200 {
        let found: Value = client.get(app.url("/api/machine/homes")).send().await.unwrap().json().await.unwrap();
        if found["running"] == false {
            return found;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("the homes were not added up");
}

#[tokio::test]
async fn homes_are_added_up_as_du_does_and_kept_for_a_day() {
    let dir = tempfile::tempdir().unwrap();
    let (small, large) = (dir.path().join("small"), dir.path().join("large"));
    put(&small, "a", "x");
    put(&large, "deep/er/b", &"x".repeat(3 << 20));
    // Two names of one file, and a link to somewhere else, are not counted twice.
    std::fs::hard_link(large.join("deep/er/b"), large.join("again")).unwrap();
    std::os::unix::fs::symlink(&small, large.join("link")).unwrap();
    let script = getent(dir.path(), &[("small", 1001, &small), ("large", me(), &large), ("daemon", 2, &small), ("same", 1003, &small), ("gone", 1004, &dir.path().join("none")), ("root", 1005, Path::new("/"))]);
    let (app, client) = app_with(|config| config.getent = Some(script)).await;
    assert_eq!(app.client.get(app.url("/api/machine/homes")).send().await.unwrap().status(), 401);

    let first = homes(&app, &client).await;
    let found = first["homes"].as_array().unwrap();
    let names: Vec<&str> = found.iter().map(|home| home["name"].as_str().unwrap()).collect();
    assert_eq!(names, if me() >= 1000 { vec!["large", "small"] } else { vec!["small"] }, "{found:?}");
    for home in found {
        let du = std::process::Command::new("du").args(["-sxB1", home["path"].as_str().unwrap()]).output().unwrap();
        let bytes: u64 = String::from_utf8_lossy(&du.stdout).split_whitespace().next().unwrap().parse().unwrap();
        assert_eq!(home["bytes"].as_u64().unwrap(), bytes, "{home}");
        assert!(home["disk"].as_u64().unwrap() > 0);
    }

    // Within the day it is given again as it was; a day later, or when asked, it is counted anew.
    put(&small, "more", &"x".repeat(1 << 20));
    app.clock.advance(3600);
    assert_eq!(homes(&app, &client).await["homes"], first["homes"]);
    let asked = client.post(app.url("/api/machine/homes")).send().await.unwrap();
    assert_eq!(asked.status(), 200, "{}", asked.text().await.unwrap());
    let anew = homes(&app, &client).await;
    assert_eq!(anew["at"], app.clock.now());
    assert_ne!(anew["homes"], first["homes"]);
    std::fs::remove_file(small.join("more")).unwrap();
    app.clock.advance(24 * 3600);
    homes(&app, &client).await;
    assert_eq!(homes(&app, &client).await["homes"], first["homes"]);

    // The accounts cannot be listed for a while: what was known stays.
    std::fs::remove_file(dir.path().join("accounts")).unwrap();
    client.post(app.url("/api/machine/homes")).send().await.unwrap();
    assert_eq!(homes(&app, &client).await["homes"], first["homes"]);
}

#[tokio::test]
async fn a_folder_that_may_not_be_looked_into_is_told_of() {
    use std::os::unix::fs::PermissionsExt;
    if me() == 0 {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    put(&home, "secret/file", "x");
    std::fs::set_permissions(home.join("secret"), std::fs::Permissions::from_mode(0o000)).unwrap();
    let script = getent(dir.path(), &[("kim", 1001, &home)]);
    let (app, client) = app_with(|config| config.getent = Some(script)).await;
    let found = homes(&app, &client).await;
    assert_eq!(found["homes"][0]["closed"], 1, "{found}");
    std::fs::set_permissions(home.join("secret"), std::fs::Permissions::from_mode(0o700)).unwrap();
}

#[tokio::test]
async fn without_getent_no_home_is_added_up() {
    let (app, client) = app_with(|_| {}).await;
    let found = homes(&app, &client).await;
    assert_eq!((&found["homes"], &found["at"], &found["running"]), (&json!([]), &json!(0), &json!(false)));
}
