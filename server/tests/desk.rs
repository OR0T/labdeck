//! The windows of the desktop are kept for the account, so another device opens the same ones.

mod common;

use common::spawn_app_with;
use serde_json::{json, Value};

#[tokio::test]
async fn the_desk_is_kept_for_whoever_is_signed_in() {
    let app = spawn_app_with(|_| {}).await;
    let client = app.login().await;
    assert_eq!(app.client.get(app.url("/api/desk")).send().await.unwrap().status(), 401);
    assert_eq!(app.client.put(app.url("/api/desk")).json(&json!({"desk": {}})).send().await.unwrap().status(), 401);

    let none: Value = client.get(app.url("/api/desk")).send().await.unwrap().json().await.unwrap();
    assert_eq!(none, json!({"desk": null}));

    let desk = json!({"windows": [{"id": 1, "path": "/files", "x": 10, "y": 20, "w": 600, "h": 400, "min": false, "full": false}], "next": 2});
    let saved = client.put(app.url("/api/desk")).json(&json!({"desk": desk})).send().await.unwrap();
    assert_eq!(saved.status(), 204);
    // Another device of the same account reads what the first one left.
    let other = app.login().await;
    let read: Value = other.get(app.url("/api/desk")).send().await.unwrap().json().await.unwrap();
    assert_eq!(read["desk"], desk);
}

#[tokio::test]
async fn a_desk_that_is_no_list_of_windows_or_is_huge_is_refused() {
    let app = spawn_app_with(|_| {}).await;
    let client = app.login().await;
    for bad in [json!({"desk": "text"}), json!({"desk": {"windows": "many"}}), json!({})] {
        assert_eq!(client.put(app.url("/api/desk")).json(&bad).send().await.unwrap().status(), 400, "{bad}");
    }
    let many: Vec<Value> = (0..200).map(|id| json!({"id": id, "path": "x".repeat(600)})).collect();
    let huge = json!({"desk": {"windows": many, "next": 201}});
    assert_eq!(client.put(app.url("/api/desk")).json(&huge).send().await.unwrap().status(), 400);
    let read: Value = client.get(app.url("/api/desk")).send().await.unwrap().json().await.unwrap();
    assert_eq!(read["desk"], Value::Null);
}
