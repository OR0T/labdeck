//! The cloud pods the lab shares and the EDA license seats, as the lab's own monitor last
//! scanned them.
//!
//! labdeck scans nothing itself: the monitor's service writes one file per pod and one for the
//! licenses, and those are read here. Of each pod, the load, the GPUs and who uses how much are
//! passed on; what people run and why a pod could not be reached are not. Of the licenses, the
//! seats and who of the lab holds them are; where the license servers are is not.

use axum::extract::State;
use axum::routing::get;
use axum::{Json, Router};
use serde_json::{json, Value};

use crate::app::AppState;
use crate::auth::Authed;
use crate::config::Day;

/// A scan is small; a file larger than this is not one.
const MAX_FILE: u64 = 4 * 1024 * 1024;

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/pods", get(pods)).route("/api/licenses", get(licenses))
}

async fn licenses(State(state): State<AppState>, Authed(_): Authed) -> Json<Value> {
    let scan = match state.config.pods_dir.clone() {
        Some(dir) => tokio::task::spawn_blocking(move || seats(&dir.join("lic.json"))).await.ok().flatten(),
        None => None,
    };
    Json(scan.unwrap_or_else(|| json!({"at": null, "sections": []})))
}

fn seats(file: &std::path::Path) -> Option<Value> {
    if std::fs::metadata(file).ok()?.len() > MAX_FILE {
        return None;
    }
    let scan: Value = serde_json::from_slice(&std::fs::read(file).ok()?).ok()?;
    let sections: Vec<Value> = scan["sections"]
        .as_array()?
        .iter()
        .map(|section| {
            let rows: Vec<Value> = section["rows"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|row| {
                    let users: Vec<Value> = row["users"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|user| Some(json!({"name": user[0].as_str()?, "seats": user[1].as_u64().unwrap_or(1)})))
                        .collect();
                    let count = |key: &str| row[key].as_u64().unwrap_or(0);
                    json!({"label": row["label"], "issued": count("issued"), "inuse": count("inuse"), "ours": count("ours"), "users": users})
                })
                .collect();
            json!({
                "title": section["title"],
                "ok": section["ok"].as_bool().unwrap_or(false),
                "pending": section["pending"].as_bool().unwrap_or(false),
                "rows": rows,
            })
        })
        .collect();
    Some(json!({"at": scan["scanned_at"].as_f64().unwrap_or(0.0) as i64, "sections": sections}))
}

async fn pods(State(state): State<AppState>, Authed(_): Authed) -> Json<Value> {
    let mut pods = match state.config.pods_dir.clone() {
        Some(dir) => tokio::task::spawn_blocking(move || read(&dir)).await.unwrap_or_default(),
        None => Vec::new(),
    };
    // A pod given a last day in the settings is shown through that day and not after it.
    let today = local_day(state.clock.now());
    let ended = |name: Option<&str>| name.and_then(|name| state.config.pods_hide_after.get(name)).is_some_and(|last| last.as_ref().is_ok_and(|last| today > *last));
    pods.retain(|pod| !ended(pod["name"].as_str()));
    Json(json!({"name": state.config.pods_name, "pods": pods}))
}

/// The day it is at `now` (seconds since the epoch) in this machine's time zone.
fn local_day(now: i64) -> Day {
    let time = now as libc::time_t;
    // SAFETY: localtime_r only writes the tm given to it.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    unsafe { libc::localtime_r(&time, &mut tm) };
    (tm.tm_year + 1900, (tm.tm_mon + 1) as u32, tm.tm_mday as u32)
}

fn read(dir: &std::path::Path) -> Vec<Value> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut files: Vec<_> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.file_name().and_then(|name| name.to_str()).is_some_and(|name| name.starts_with("pod") && name.ends_with(".json")))
        .collect();
    files.sort();
    files.iter().filter_map(|file| pod(file)).collect()
}

fn pod(file: &std::path::Path) -> Option<Value> {
    if std::fs::metadata(file).ok()?.len() > MAX_FILE {
        return None;
    }
    let scan: Value = serde_json::from_slice(&std::fs::read(file).ok()?).ok()?;
    let name = scan["pod"].as_str()?;
    let frame = &scan["frame"];
    let at = scan["scanned_at"].as_f64().unwrap_or(0.0) as i64;
    if !frame.is_object() {
        return Some(json!({"name": name, "connected": false, "at": at, "cpu": null, "memory": null, "gpus": [], "users": []}));
    }
    let gpus: Vec<Value> = frame["gpus"]
        .as_array()
        .map(|gpus| {
            gpus.iter()
                .map(|gpu| {
                    let mut owners: Vec<&str> = Vec::new();
                    for owner in gpu["owners"].as_array().into_iter().flatten().filter_map(|owner| owner[0].as_str()) {
                        if !owners.contains(&owner) {
                            owners.push(owner);
                        }
                    }
                    json!({"index": gpu["i"], "busy": gpu["util"], "used": gpu["used"], "total": gpu["total"], "temp": gpu["temp"], "owners": owners})
                })
                .collect()
        })
        .unwrap_or_default();
    let number = |value: &Value| value.as_f64().unwrap_or(0.0);
    let mut users: Vec<(&String, &Value)> = frame["users"]
        .as_object()
        .map(|users| users.iter().filter(|(_, user)| number(&user["cpu"]) > 0.0 || number(&user["mem"]) > 0.0 || number(&user["gpu_mem"]) > 0.0).collect())
        .unwrap_or_default();
    users.sort_by(|(_, a), (_, b)| {
        (number(&b["gpu_mem"]), number(&b["cpu"])).partial_cmp(&(number(&a["gpu_mem"]), number(&a["cpu"]))).unwrap_or(std::cmp::Ordering::Equal)
    });
    let users: Vec<Value> = users
        .into_iter()
        .map(|(name, user)| json!({"name": name, "cpu": user["cpu"], "memory": user["mem"], "gpu_memory": user["gpu_mem"], "gpus": user["gpus"].as_array().map_or(0, Vec::len)}))
        .collect();
    Some(json!({
        "name": name,
        "connected": scan["connected"].as_bool().unwrap_or(false),
        "at": at,
        "cpu": {"used": frame["cpu_used"], "total": frame["cpu_quota"]},
        "memory": {"used": frame["mem_used"], "total": frame["mem_max"]},
        "gpus": gpus,
        "users": users,
    }))
}
