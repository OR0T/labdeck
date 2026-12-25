//! The cloud pods, as the lab's monitor last scanned them.

mod common;

use common::spawn_app_with;
use serde_json::{json, Value};

fn pod(name: &str, at: f64) -> Value {
    json!({
        "pod": name, "connected": true, "err": null, "scanned_at": at,
        "frame": {
            "pod": name, "t": at, "dt": 1.0, "cpu_used": 18.9, "cpu_quota": 120.0,
            "mem_used": 300_i64 << 30, "mem_cache": 30_i64 << 30, "mem_max": 800_i64 << 30, "pss_ready": true,
            "gpus": [
                {"i": 0, "util": 100, "used": 140_i64 << 30, "total": 150_i64 << 30, "temp": 57, "tmax": 85, "owners": [["kim", 4242, 1000], ["lee", 4243, 2000], ["kim", 4244, 5]]},
                {"i": 1, "util": 0, "used": 0, "total": 150_i64 << 30, "temp": 30, "tmax": 85, "owners": []},
            ],
            "users": {
                "?": {"cpu": 0.1, "mem": 1000, "nproc": 3, "gpu_mem": 0, "gpus": [], "gpu_sm": {}, "eda": [], "top": "secret-command --flag"},
                "kim": {"cpu": 12.5, "mem": 2_i64 << 30, "nproc": 9, "gpu_mem": 100_i64 << 30, "gpus": [0], "gpu_sm": {}, "eda": [], "top": "python train.py"},
                "lee": {"cpu": 30.0, "mem": 1_i64 << 30, "nproc": 2, "gpu_mem": 0, "gpus": [], "gpu_sm": {}, "eda": [], "top": "make"},
                "idle": {"cpu": 0.0, "mem": 0, "nproc": 0, "gpu_mem": 0, "gpus": [], "gpu_sm": {}, "eda": [], "top": ""},
            },
            "cpu_temp": [[43.0, 91.0]],
        },
        "hist": {"cpu": [1.0, 2.0], "gpu": [3.0], "mem": [4.0]},
    })
}

#[tokio::test]
async fn pods_are_told_as_the_monitor_left_them() {
    let app = spawn_app_with(|_| {}).await;
    let client = app.login().await;
    let ask = || async { client.get(app.url("/api/pods")).send().await.unwrap().json::<Value>().await.unwrap() };
    assert_eq!(app.client.get(app.url("/api/pods")).send().await.unwrap().status(), 401);
    // No monitor on this machine: nothing to tell, and no error.
    assert_eq!(ask().await, json!({"name": "ncloud", "pods": []}));

    let dir = app.state_dir.path().join("pods");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("pod2.json"), pod("pod-2-0", 2000.5).to_string()).unwrap();
    std::fs::write(dir.join("pod1.json"), pod("pod-1-0", 1000.9).to_string()).unwrap();
    std::fs::write(dir.join("pod3.json"), "{ cut short").unwrap();
    std::fs::write(dir.join("local.json"), pod("not-a-pod", 1.0).to_string()).unwrap();
    std::fs::write(dir.join("pod4.json"), json!({"pod": "pod-4-0", "connected": false, "err": "timeout to 10.0.0.1", "frame": null, "scanned_at": 3000.0}).to_string()).unwrap();

    let told = ask().await;
    let pods = told["pods"].as_array().unwrap();
    assert_eq!(pods.iter().map(|pod| pod["name"].as_str().unwrap()).collect::<Vec<_>>(), ["pod-1-0", "pod-2-0", "pod-4-0"]);
    assert_eq!(
        pods[0],
        json!({
            "name": "pod-1-0", "connected": true, "at": 1000,
            "cpu": {"used": 18.9, "total": 120.0},
            "memory": {"used": 300_i64 << 30, "total": 800_i64 << 30},
            "gpus": [
                {"index": 0, "busy": 100, "used": 140_i64 << 30, "total": 150_i64 << 30, "temp": 57, "owners": ["kim", "lee"]},
                {"index": 1, "busy": 0, "used": 0, "total": 150_i64 << 30, "temp": 30, "owners": []},
            ],
            // Whoever uses something, the heaviest on the GPUs first, then on the processors.
            "users": [
                {"name": "kim", "cpu": 12.5, "memory": 2_i64 << 30, "gpu_memory": 100_i64 << 30, "gpus": 1},
                {"name": "lee", "cpu": 30.0, "memory": 1_i64 << 30, "gpu_memory": 0, "gpus": 0},
                {"name": "?", "cpu": 0.1, "memory": 1000, "gpu_memory": 0, "gpus": 0},
            ],
        })
    );
    // A pod that could not be reached is still named; why is not passed on.
    assert_eq!(pods[2], json!({"name": "pod-4-0", "connected": false, "at": 3000, "cpu": null, "memory": null, "gpus": [], "users": []}));
    // What people run is not passed on.
    let text = told.to_string();
    assert!(!text.contains("train.py") && !text.contains("secret") && !text.contains("10.0.0.1"), "{text}");
}

#[tokio::test]
async fn licenses_are_told_as_the_monitor_left_them() {
    let app = spawn_app_with(|_| {}).await;
    let client = app.login().await;
    let ask = || async { client.get(app.url("/api/licenses")).send().await.unwrap().json::<Value>().await.unwrap() };
    assert_eq!(app.client.get(app.url("/api/licenses")).send().await.unwrap().status(), 401);
    // No scan yet: nothing to tell, and no error.
    assert_eq!(ask().await, json!({"at": null, "sections": []}));

    let dir = app.state_dir.path().join("pods");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("lic.json"),
        json!({
            "scanned_at": 5000.7,
            "sections": [
                {"title": "Vendor A", "server": "27000@10.0.0.9", "ok": true, "rows": [
                    {"label": "Router", "ours": 0, "issued": 10, "inuse": 4, "users": []},
                    {"label": "Placer", "ours": 3, "issued": 30, "inuse": 5, "users": [["kim", 2], ["lee", 1]]},
                ]},
                {"title": "Vendor B", "server": "27001@10.0.0.9", "ok": false, "rows": []},
                {"title": "Vendor C", "server": "27002@10.0.0.9", "ok": false, "pending": true, "rows": []},
            ],
        })
        .to_string(),
    )
    .unwrap();
    let told = ask().await;
    assert_eq!(
        told,
        json!({
            "at": 5000,
            "sections": [
                {"title": "Vendor A", "ok": true, "pending": false, "rows": [
                    {"label": "Router", "issued": 10, "inuse": 4, "ours": 0, "users": []},
                    {"label": "Placer", "issued": 30, "inuse": 5, "ours": 3, "users": [{"name": "kim", "seats": 2}, {"name": "lee", "seats": 1}]},
                ]},
                {"title": "Vendor B", "ok": false, "pending": false, "rows": []},
                {"title": "Vendor C", "ok": false, "pending": true, "rows": []},
            ],
        })
    );
    // Where the license servers are is not passed on.
    assert!(!told.to_string().contains("10.0.0.9"), "{told}");

    std::fs::write(dir.join("lic.json"), "{ cut short").unwrap();
    assert_eq!(ask().await, json!({"at": null, "sections": []}));
}
