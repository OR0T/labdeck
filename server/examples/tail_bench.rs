//! Times reading the last 50 items of a transcript.
//!
//! usage: cargo run --release --example tail_bench -- FILE [RUNS]

use std::path::PathBuf;
use std::time::Instant;

fn peak_rss_kb() -> u64 {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    status
        .lines()
        .find_map(|l| l.strip_prefix("VmHWM:"))
        .and_then(|v| v.trim().trim_end_matches("kB").trim().parse().ok())
        .unwrap_or(0)
}

fn main() {
    let mut args = std::env::args().skip(1);
    let path = PathBuf::from(args.next().expect("FILE"));
    let runs: usize = args.next().and_then(|n| n.parse().ok()).unwrap_or(50);
    let size = std::fs::metadata(&path).expect("readable file").len();
    let before = peak_rss_kb();
    let mut times = Vec::with_capacity(runs);
    let mut items = 0;
    for _ in 0..runs {
        let started = Instant::now();
        let page = labdeck::claude::transcript::read_tail(&path, None, 50).expect("read");
        times.push(started.elapsed());
        items = page.items.len();
    }
    times.sort();
    println!("file: {:.0} MB, items per read: {items}, runs: {runs}", size as f64 / 1048576.0);
    println!("first-sorted min {:?}, median {:?}, p95 {:?}, max {:?}", times[0], times[runs / 2], times[runs * 95 / 100], times[runs - 1]);
    println!("peak memory grew by {:.1} MB", (peak_rss_kb().saturating_sub(before)) as f64 / 1024.0);
}
