//! `[pods.hide_after]`: the last day a pod is shown, in the server's own time zone. On its own
//! in this file, as one test, because it sets the process's time zone.

mod common;

use common::spawn_app_with;
use serde_json::{json, Value};

fn pod(name: &str) -> Value {
    json!({"pod": name, "connected": false, "err": null, "frame": null, "scanned_at": 1000.0})
}

/// Seconds since the epoch at a time of day in the process's time zone.
fn local(year: i32, month: i32, day: i32, hour: i32, minute: i32, second: i32) -> i64 {
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    tm.tm_year = year - 1900;
    tm.tm_mon = month - 1;
    tm.tm_mday = day;
    tm.tm_hour = hour;
    tm.tm_min = minute;
    tm.tm_sec = second;
    tm.tm_isdst = -1;
    unsafe { libc::mktime(&mut tm) as i64 }
}

#[tokio::test]
async fn a_pod_is_shown_through_its_last_day_and_not_from_the_next() {
    // New York's rules, not UTC: code that took the day in UTC would be wrong here by hours.
    // Clocks go forward on 2027-03-14 and back on 2026-11-01.
    std::env::set_var("TZ", "EST5EDT,M3.2.0,M11.1.0");
    extern "C" {
        fn tzset();
    }
    unsafe { tzset() };
    let app = spawn_app_with(|config| {
        config.pods_hide_after.insert("pod-1-0".into(), Ok((2026, 12, 31)));
        config.pods_hide_after.insert("pod-2-0".into(), Ok((2027, 3, 14)));
        config.pods_hide_after.insert("pod-3-0".into(), Ok((2026, 11, 1)));
        config.pods_hide_after.insert("pod-4-0".into(), Err("pod-4-0: \"someday\" is not a day such as 2026-12-31".into()));
    })
    .await;
    let client = app.login().await;
    let dir = app.state_dir.path().join("pods");
    std::fs::create_dir_all(&dir).unwrap();
    for n in 1..=4 {
        std::fs::write(dir.join(format!("pod{n}.json")), pod(&format!("pod-{n}-0")).to_string()).unwrap();
    }
    std::fs::write(dir.join("lic.json"), json!({"scanned_at": 5.0, "sections": [{"title": "A", "ok": true, "rows": []}]}).to_string()).unwrap();
    let licenses = || async { client.get(app.url("/api/licenses")).send().await.unwrap().json::<Value>().await.unwrap() };
    let before = licenses().await;
    let at = |when: i64| app.clock.advance(when - labdeck::auth::Clock::now(&*app.clock));
    let mut seen = Vec::new();
    for (when, shown) in [
        // The 25-hour day the clocks go back: shown to its end, gone the next morning.
        (local(2026, 11, 1, 23, 59, 59), "1 2 3 4"),
        (local(2026, 11, 2, 0, 0, 0), "1 2 4"),
        // The last day itself, from its first second to its last.
        (local(2026, 12, 31, 0, 0, 0), "1 2 4"),
        (local(2026, 12, 31, 23, 59, 59), "1 2 4"),
        (local(2027, 1, 1, 0, 0, 0), "2 4"),
        // The 23-hour day the clocks go forward.
        (local(2027, 3, 14, 23, 59, 59), "2 4"),
        (local(2027, 3, 15, 0, 0, 0), "4"),
    ] {
        at(when);
        let told = client.get(app.url("/api/pods")).send().await.unwrap().json::<Value>().await.unwrap();
        let names: Vec<String> = told["pods"].as_array().unwrap().iter().map(|pod| pod["name"].as_str().unwrap()[4..5].to_string()).collect();
        seen.push((when, names.join(" "), shown));
    }
    for (when, names, shown) in &seen {
        assert_eq!(names, shown, "at {when}: {seen:?}");
    }
    // A day that could not be read hides nothing, and nothing else changes.
    assert_eq!(licenses().await, before);
}
