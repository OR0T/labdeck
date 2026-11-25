mod common;
use common::spawn_app;
use serde_json::{json, Value};

async fn list(app: &common::TestApp, c: &reqwest::Client) -> Vec<Value> {
    let response = c.get(app.url("/api/commands")).send().await.unwrap();
    assert_eq!(response.status(), 200);
    response.json().await.unwrap()
}

async fn add(app: &common::TestApp, c: &reqwest::Client, text: &str) -> reqwest::Response {
    c.post(app.url("/api/commands")).json(&json!({"text": text})).send().await.unwrap()
}

#[tokio::test]
async fn saved_commands_crud() {
    let app = spawn_app().await;
    let c = app.login().await;
    assert!(list(&app, &c).await.is_empty());

    let made = add(&app, &c, "nvidia-smi").await;
    assert_eq!(made.status(), 201);
    let id = made.json::<Value>().await.unwrap()["id"].as_i64().unwrap();
    assert_eq!(list(&app, &c).await, vec![json!({"id": id, "text": "nvidia-smi"})]);

    assert_eq!(c.delete(app.url(&format!("/api/commands/{id}"))).send().await.unwrap().status(), 204);
    assert!(list(&app, &c).await.is_empty());
    assert_eq!(c.delete(app.url(&format!("/api/commands/{id}"))).send().await.unwrap().status(), 404);
    assert_eq!(c.delete(app.url("/api/commands/abc")).send().await.unwrap().status(), 400);
}

#[tokio::test]
async fn commands_need_a_login() {
    let app = spawn_app().await;
    let _ = app.login().await;
    assert_eq!(app.client.get(app.url("/api/commands")).send().await.unwrap().status(), 401);
    assert_eq!(add(&app, &app.client, "ls").await.status(), 401);
}

#[tokio::test]
async fn text_is_limited_to_500_chars() {
    let app = spawn_app().await;
    let c = app.login().await;
    // Counted in characters, so 500 Hangul syllables fit.
    assert_eq!(add(&app, &c, &"가".repeat(500)).await.status(), 201);
    let long = add(&app, &c, &"a".repeat(501)).await;
    assert_eq!(long.status(), 400);
    assert_eq!(long.json::<Value>().await.unwrap()["error"], "bad_command");
    assert_eq!(add(&app, &c, "   ").await.status(), 400);
    assert_eq!(add(&app, &c, "echo a\nrm b").await.status(), 400, "a saved command is one line");
    assert_eq!(list(&app, &c).await.len(), 1);
}

#[tokio::test]
async fn list_is_ordered_by_creation() {
    let app = spawn_app().await;
    let c = app.login().await;
    for text in ["zeta", "alpha", "mid"] {
        assert_eq!(add(&app, &c, text).await.status(), 201);
    }
    let texts: Vec<String> = list(&app, &c).await.iter().map(|v| v["text"].as_str().unwrap().to_string()).collect();
    assert_eq!(texts, ["zeta", "alpha", "mid"]);
}

#[tokio::test]
async fn text_keeps_its_inner_spacing_but_not_the_edges() {
    let app = spawn_app().await;
    let c = app.login().await;
    assert_eq!(add(&app, &c, "  watch -n 1  nvidia-smi  ").await.status(), 201);
    assert_eq!(list(&app, &c).await[0]["text"], "watch -n 1  nvidia-smi");
}
