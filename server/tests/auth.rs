mod common;
use common::{client, spawn_app, TestApp, PASSWORD};
use reqwest::header::{HOST, SET_COOKIE};
use serde_json::{json, Value};

async fn status(app: &TestApp, c: &reqwest::Client, path: &str) -> u16 {
    c.get(app.url(path)).send().await.unwrap().status().as_u16()
}

async fn post(app: &TestApp, c: &reqwest::Client, path: &str, body: Value) -> reqwest::Response {
    c.post(app.url(path)).json(&body).send().await.unwrap()
}

#[tokio::test]
async fn state_reports_unconfigured_then_configured() {
    let app = spawn_app().await;
    let before: Value = app.client.get(app.url("/api/auth/state")).send().await.unwrap().json().await.unwrap();
    assert_eq!(before, json!({"configured": false, "authed": false}));
    let c = app.login().await;
    let anonymous: Value = app.client.get(app.url("/api/auth/state")).send().await.unwrap().json().await.unwrap();
    assert_eq!(anonymous, json!({"configured": true, "authed": false}));
    let signed_in: Value = c.get(app.url("/api/auth/state")).send().await.unwrap().json().await.unwrap();
    assert_eq!(signed_in["authed"], json!(true));
    // The server's name is shown on the home screen, and only to someone signed in.
    assert!(!signed_in["host"].as_str().unwrap().trim().is_empty());
}

#[tokio::test]
async fn setup_needs_a_valid_code() {
    let app = spawn_app().await;
    let code = app.setup_code();
    let wrong = post(&app, &client(), "/api/auth/setup", json!({"code": "AAAAAAAAAAAA", "password": PASSWORD, "remember": true})).await;
    assert_eq!(wrong.status(), 401);
    let right = post(&app, &client(), "/api/auth/setup", json!({"code": code, "password": PASSWORD, "remember": true})).await;
    assert_eq!(right.status(), 204);
    assert!(right.headers().get(SET_COOKIE).is_some());
    let reused = post(&app, &client(), "/api/auth/setup", json!({"code": code, "password": PASSWORD, "remember": true})).await;
    assert_eq!(reused.status(), 401);
}

#[tokio::test]
async fn setup_code_is_accepted_with_dashes_and_lowercase() {
    let app = spawn_app().await;
    let code = app.setup_code().to_lowercase();
    let typed = format!(" {}-{}-{} ", &code[0..4], &code[4..8], &code[8..12]);
    let response = post(&app, &client(), "/api/auth/setup", json!({"code": typed, "password": PASSWORD, "remember": true})).await;
    assert_eq!(response.status(), 204);
}

#[tokio::test]
async fn setup_code_expires_after_ten_minutes() {
    let app = spawn_app().await;
    let code = app.setup_code();
    app.clock.advance(11 * 60);
    let response = post(&app, &client(), "/api/auth/setup", json!({"code": code, "password": PASSWORD, "remember": true})).await;
    assert_eq!(response.status(), 401);
}

#[tokio::test]
async fn password_shorter_than_ten_is_rejected() {
    let app = spawn_app().await;
    let code = app.setup_code();
    let short = post(&app, &client(), "/api/auth/setup", json!({"code": code, "password": "아홉글자9자까지", "remember": true})).await;
    assert_eq!(short.status(), 400);
    // A rejected password must not use up the code.
    let ok = post(&app, &client(), "/api/auth/setup", json!({"code": code, "password": PASSWORD, "remember": true})).await;
    assert_eq!(ok.status(), 204);
}

#[tokio::test]
async fn login_sets_httponly_samesite_strict_cookie() {
    let app = spawn_app().await;
    app.login().await;
    let remembered = post(&app, &client(), "/api/auth/login", json!({"password": PASSWORD, "remember": true})).await;
    let cookie = remembered.headers()[SET_COOKIE].to_str().unwrap().to_string();
    assert!(cookie.starts_with("labdeck_session="));
    assert!(cookie.contains("HttpOnly") && cookie.contains("SameSite=Strict") && cookie.contains("Path=/"));
    assert!(!cookie.contains("Secure"));
    assert!(cookie.contains("Max-Age=31536000"));
    let session = post(&app, &client(), "/api/auth/login", json!({"password": PASSWORD, "remember": false})).await;
    assert!(!session.headers()[SET_COOKIE].to_str().unwrap().contains("Max-Age"));
}

#[tokio::test]
async fn protected_route_needs_cookie() {
    let app = spawn_app().await;
    assert_eq!(status(&app, &app.client, "/api/auth/devices").await, 401);
    let c = app.login().await;
    assert_eq!(status(&app, &c, "/api/auth/devices").await, 200);
}

#[tokio::test]
async fn session_without_remember_ends_after_twelve_idle_hours() {
    let app = spawn_app().await;
    app.login().await;
    let c = app.login_again().await;
    app.clock.advance(11 * 3600);
    assert_eq!(status(&app, &c, "/api/auth/devices").await, 200);
    app.clock.advance(13 * 3600);
    assert_eq!(status(&app, &c, "/api/auth/devices").await, 401);
}

#[tokio::test]
async fn ninth_failed_login_in_a_minute_is_429() {
    let app = spawn_app().await;
    app.login().await;
    for _ in 0..10 {
        app.login_again().await; // successes are not counted
    }
    for n in 0..8 {
        let r = post(&app, &client(), "/api/auth/login", json!({"password": "wrong password", "remember": false})).await;
        assert_eq!(r.status(), 401, "attempt {n}");
    }
    let ninth = post(&app, &client(), "/api/auth/login", json!({"password": "wrong password", "remember": false})).await;
    assert_eq!(ninth.status(), 429);
    app.clock.advance(61);
    app.login_again().await;
}

#[tokio::test]
async fn parallel_wrong_logins_cannot_outrun_the_limit() {
    let app = spawn_app().await;
    app.login().await;
    let attempts = (0..20).map(|n| {
        let request = app.client.post(app.url("/api/auth/login")).json(&json!({"password": format!("wrong-guess-{n}")}));
        async move { request.send().await.unwrap().status().as_u16() }
    });
    let answers = futures_util::future::join_all(attempts).await;
    let checked = answers.iter().filter(|s| **s == 401).count();
    assert_eq!(checked, 8, "{answers:?}");
    assert_eq!(answers.iter().filter(|s| **s == 429).count(), 12, "{answers:?}");
}

#[tokio::test]
async fn changing_password_logs_out_other_devices() {
    let app = spawn_app().await;
    let first = app.login().await;
    let second = app.login_again().await;
    let wrong = post(&app, &first, "/api/auth/password", json!({"current": "not the password", "new": "another long one"})).await;
    assert_eq!(wrong.status(), 401);
    let short = post(&app, &first, "/api/auth/password", json!({"current": PASSWORD, "new": "short"})).await;
    assert_eq!(short.status(), 400);
    let ok = post(&app, &first, "/api/auth/password", json!({"current": PASSWORD, "new": "another long one"})).await;
    assert_eq!(ok.status(), 204);
    assert_eq!(status(&app, &first, "/api/auth/devices").await, 200);
    assert_eq!(status(&app, &second, "/api/auth/devices").await, 401);
    let old = post(&app, &client(), "/api/auth/login", json!({"password": PASSWORD, "remember": false})).await;
    assert_eq!(old.status(), 401);
}

#[tokio::test]
async fn setup_code_reset_logs_out_everyone() {
    let app = spawn_app().await;
    let old = app.login().await;
    let code = app.setup_code();
    let reset = post(&app, &client(), "/api/auth/setup", json!({"code": code, "password": "brand new password", "remember": false})).await;
    assert_eq!(reset.status(), 204);
    assert_eq!(status(&app, &old, "/api/auth/devices").await, 401);
}

#[tokio::test]
async fn devices_can_be_listed_and_revoked() {
    let app = spawn_app().await;
    let first = app.login().await;
    let second = app.login_again().await;
    let list: Vec<Value> = first.get(app.url("/api/auth/devices")).send().await.unwrap().json().await.unwrap();
    assert_eq!(list.len(), 2);
    assert_eq!(list.iter().filter(|d| d["current"] == true).count(), 1);
    let other = list.iter().find(|d| d["current"] == false).unwrap()["id"].as_i64().unwrap();
    let r = first.delete(app.url(&format!("/api/auth/devices/{other}"))).send().await.unwrap();
    assert_eq!(r.status(), 204);
    assert_eq!(status(&app, &second, "/api/auth/devices").await, 401);
    assert_eq!(status(&app, &first, "/api/auth/devices").await, 200);
    let r = first.delete(app.url("/api/auth/devices/all")).send().await.unwrap();
    assert_eq!(r.status(), 204);
    assert_eq!(status(&app, &first, "/api/auth/devices").await, 401);
}

#[tokio::test]
async fn device_label_names_the_device_and_browser() {
    let app = spawn_app().await;
    app.login().await;
    let ua = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Mobile/15E148 Safari/604.1";
    let c = reqwest::Client::builder().cookie_store(true).user_agent(ua).build().unwrap();
    let signed = post(&app, &c, "/api/auth/login", json!({"password": PASSWORD, "remember": false})).await;
    let key = signed.headers()[common::KEY_HEADER].clone();
    let list: Vec<Value> = c.get(app.url("/api/auth/devices")).header(common::KEY_HEADER, key).send().await.unwrap().json().await.unwrap();
    let mine = list.iter().find(|d| d["current"] == true).unwrap();
    assert_eq!(mine["label"], "iPhone · Safari");
}

#[tokio::test]
async fn logout_ends_the_session() {
    let app = spawn_app().await;
    let c = app.login().await;
    assert_eq!(post(&app, &c, "/api/auth/logout", json!({})).await.status(), 204);
    assert_eq!(status(&app, &c, "/api/auth/devices").await, 401);
}

#[tokio::test]
async fn token_is_stored_hashed() {
    let app = spawn_app().await;
    app.login().await;
    let r = post(&app, &client(), "/api/auth/login", json!({"password": PASSWORD, "remember": true})).await;
    let cookie = r.headers()[SET_COOKIE].to_str().unwrap().to_string();
    let token = cookie.trim_start_matches("labdeck_session=").split(';').next().unwrap().to_string();
    assert!(token.len() >= 40);
    for entry in std::fs::read_dir(app.state_dir.path()).unwrap() {
        let bytes = std::fs::read(entry.unwrap().path()).unwrap();
        let text = String::from_utf8_lossy(&bytes);
        assert!(!text.contains(&token));
        assert!(!text.contains(PASSWORD));
    }
}

#[tokio::test]
async fn foreign_host_is_rejected_even_with_cookie() {
    let app = spawn_app().await;
    let c = app.login().await;
    let r = c.get(app.url("/api/auth/devices")).header(HOST, format!("evil.example:{}", app.port)).send().await.unwrap();
    assert_eq!(r.status(), 403);
}

#[tokio::test]
async fn setup_code_command_prints_a_code_the_server_accepts() {
    let app = spawn_app().await;
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_labdeck"))
        .args(["setup-code", "--state-dir"])
        .arg(app.state_dir.path())
        .output()
        .unwrap();
    assert!(output.status.success());
    let text = String::from_utf8_lossy(&output.stdout).to_string();
    let code = text.lines().next().unwrap().trim_start_matches("Setup code: ").to_string();
    let response = post(&app, &client(), "/api/auth/setup", json!({"code": code, "password": PASSWORD, "remember": true})).await;
    assert_eq!(response.status(), 204);
}

async fn rename(app: &TestApp, c: &reqwest::Client, label: &str) -> reqwest::Response {
    c.put(app.url("/api/auth/devices/current")).json(&json!({"label": label})).send().await.unwrap()
}

async fn labels(app: &TestApp, c: &reqwest::Client) -> Vec<(String, bool)> {
    let list: Value = c.get(app.url("/api/auth/devices")).send().await.unwrap().json().await.unwrap();
    list.as_array().unwrap().iter().map(|d| (d["label"].as_str().unwrap().to_string(), d["current"].as_bool().unwrap())).collect()
}

#[tokio::test]
async fn a_device_names_itself_and_an_empty_name_brings_back_the_guessed_one() {
    let app = spawn_app().await;
    let other = app.login().await;
    let c = app.login_again().await;
    let guessed = labels(&app, &c).await.into_iter().find(|(_, current)| *current).unwrap().0;

    assert_eq!(rename(&app, &c, "  연구실 iPad  ").await.status(), 204);
    let after = labels(&app, &c).await;
    assert!(after.contains(&("연구실 iPad".to_string(), true)));
    // Only the device that asked is renamed.
    assert!(after.contains(&(guessed.clone(), false)));
    assert!(labels(&app, &other).await.contains(&("연구실 iPad".to_string(), false)));

    assert_eq!(rename(&app, &c, "   ").await.status(), 204);
    assert!(labels(&app, &c).await.contains(&(guessed, true)));
}

#[tokio::test]
async fn a_device_name_is_at_most_forty_characters_and_needs_sign_in() {
    let app = spawn_app().await;
    let c = app.login().await;
    assert_eq!(rename(&app, &c, &"가".repeat(40)).await.status(), 204);
    assert_eq!(rename(&app, &c, &"가".repeat(41)).await.status(), 400);
    assert_eq!(rename(&app, &c, "줄\n바꿈").await.status(), 400);
    assert_eq!(rename(&app, &app.client, "누구").await.status(), 401);
}
