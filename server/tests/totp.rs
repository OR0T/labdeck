//! The six-digit code of an authenticator app, asked for when signing in from outside.

mod common;

use common::{client, spawn_app_with, TestApp, PASSWORD};
use reqwest::header::HOST;
use serde_json::{json, Value};

const NAME: &str = "deck.example.com";

async fn outside() -> (TestApp, reqwest::Client) {
    let app = spawn_app_with(|config| config.public_host = Some(NAME.into())).await;
    let me = app.login().await;
    (app, me)
}

/// The code the app would show now, a number of half minutes away.
fn code(app: &TestApp, key: &str, steps: i64) -> String {
    use labdeck::auth::Clock;
    let secret = hex::decode(app.state.store.meta(key).unwrap().unwrap()).unwrap();
    labdeck::auth::totp_code(&secret, app.clock.now() / 30 + steps)
}

async fn enrol(app: &TestApp, me: &reqwest::Client) {
    assert_eq!(me.post(app.url("/api/auth/totp/start")).send().await.unwrap().status(), 200);
    let confirm = me.post(app.url("/api/auth/totp/confirm")).json(&json!({"code": code(app, "totp_pending", 0)})).send().await.unwrap();
    assert_eq!(confirm.status(), 204);
}

fn sign_in(app: &TestApp, host: &str, body: Value) -> reqwest::RequestBuilder {
    client().post(app.url("/api/auth/login")).header(HOST, host).json(&body)
}

async fn error(response: reqwest::Response) -> (u16, String) {
    let status = response.status().as_u16();
    (status, response.json::<Value>().await.unwrap()["error"].as_str().unwrap_or_default().to_string())
}

#[test]
fn the_code_is_the_one_every_authenticator_app_computes() {
    // RFC 6238, appendix B: the SHA-1 rows, cut to six digits.
    let secret = b"12345678901234567890";
    assert_eq!(labdeck::auth::totp_code(secret, 59 / 30), "287082");
    assert_eq!(labdeck::auth::totp_code(secret, 1111111109 / 30), "081804");
    assert_eq!(labdeck::auth::totp_code(secret, 20000000000 / 30), "353130");
}

#[tokio::test]
async fn an_app_is_added_by_proving_it_shows_the_right_code() {
    let (app, me) = outside().await;
    assert_eq!(app.client.post(app.url("/api/auth/totp/start")).send().await.unwrap().status(), 401);
    let state: Value = me.get(app.url("/api/auth/state")).send().await.unwrap().json().await.unwrap();
    assert_eq!(state["totp"], false);

    let started: Value = me.post(app.url("/api/auth/totp/start")).send().await.unwrap().json().await.unwrap();
    let secret = started["secret"].as_str().unwrap();
    assert!(secret.len() == 32 && secret.bytes().all(|b| b.is_ascii_uppercase() || (b'2'..=b'7').contains(&b)), "{secret}");
    assert_eq!(started["uri"], format!("otpauth://totp/labdeck?secret={secret}&issuer=labdeck"));
    assert!(started["svg"].as_str().unwrap().starts_with("<?xml") || started["svg"].as_str().unwrap().starts_with("<svg"));

    // Nothing counts until the app has shown it holds the key.
    let wrong = me.post(app.url("/api/auth/totp/confirm")).json(&json!({"code": "000000"})).send().await.unwrap();
    assert_eq!(error(wrong).await, (401, "bad_code".into()));
    let state: Value = me.get(app.url("/api/auth/state")).send().await.unwrap().json().await.unwrap();
    assert_eq!(state["totp"], false);
    // A clock half a minute off is still right; spaces as apps print them are ignored.
    let late = format!("{} ", code(&app, "totp_pending", -1));
    assert_eq!(me.post(app.url("/api/auth/totp/confirm")).json(&json!({"code": late})).send().await.unwrap().status(), 204);
    let state: Value = me.get(app.url("/api/auth/state")).send().await.unwrap().json().await.unwrap();
    assert_eq!(state["totp"], true);
    // The key itself is never told again.
    assert!(!serde_json::to_string(&state).unwrap().contains(secret));
}

#[tokio::test]
async fn outside_nobody_signs_in_before_an_app_is_added() {
    let (app, _me) = outside().await;
    let state: Value = app.client.get(app.url("/api/auth/state")).header(HOST, NAME).send().await.unwrap().json().await.unwrap();
    assert_eq!(state, json!({"configured": true, "authed": false, "code": "unset"}));
    let refused = sign_in(&app, NAME, json!({"password": PASSWORD, "remember": true})).send().await.unwrap();
    assert_eq!(error(refused).await, (403, "code_not_set".into()));
    // On the machine itself the password is enough, and nothing about a code is said.
    let local: Value = app.client.get(app.url("/api/auth/state")).send().await.unwrap().json().await.unwrap();
    assert_eq!(local, json!({"configured": true, "authed": false}));
    assert_eq!(sign_in(&app, &format!("localhost:{}", app.port), json!({"password": PASSWORD})).send().await.unwrap().status(), 204);
}

#[tokio::test]
async fn outside_the_password_and_the_code_are_both_asked_for() {
    let (app, me) = outside().await;
    enrol(&app, &me).await;
    let state: Value = app.client.get(app.url("/api/auth/state")).header(HOST, NAME).send().await.unwrap().json().await.unwrap();
    assert_eq!(state["code"], "asked");

    // The code that added the app is spent; the clock goes on.
    app.clock.advance(60);
    let now = code(&app, "totp_secret", 0);
    let with = |password: &str, code: &str| sign_in(&app, NAME, json!({"password": password, "code": code, "remember": true})).send();
    // Which of the two was wrong is not said.
    assert_eq!(error(sign_in(&app, NAME, json!({"password": PASSWORD})).send().await.unwrap()).await, (401, "bad_sign_in".into()));
    assert_eq!(error(with(PASSWORD, "000000").await.unwrap()).await, (401, "bad_sign_in".into()));
    assert_eq!(error(with("wrong-password", &now).await.unwrap()).await, (401, "bad_sign_in".into()));
    // A code seen over a shoulder and used with a wrong password is spent all the same.
    assert_eq!(with(PASSWORD, &now).await.unwrap().status(), 401);
    app.clock.advance(30);
    let next = code(&app, "totp_secret", 0);
    assert_eq!(with(PASSWORD, &next).await.unwrap().status(), 204);
    assert_eq!(with(PASSWORD, &next).await.unwrap().status(), 401);

    // On the machine itself nothing changed.
    assert_eq!(sign_in(&app, &format!("localhost:{}", app.port), json!({"password": PASSWORD})).send().await.unwrap().status(), 204);
}

#[tokio::test]
async fn the_app_is_taken_off_with_the_password_or_a_setup_code() {
    let (app, me) = outside().await;
    enrol(&app, &me).await;
    let off = |password: &str| me.post(app.url("/api/auth/totp/off")).json(&json!({"password": password})).send();
    assert_eq!(off("wrong-password").await.unwrap().status(), 401);
    assert_eq!(off(PASSWORD).await.unwrap().status(), 204);
    let state: Value = me.get(app.url("/api/auth/state")).send().await.unwrap().json().await.unwrap();
    assert_eq!(state["totp"], false);

    // A lost phone: a setup code from the server's own terminal starts over.
    enrol(&app, &me).await;
    let again = app.login().await;
    let state: Value = again.get(app.url("/api/auth/state")).send().await.unwrap().json().await.unwrap();
    assert_eq!(state["totp"], false);
}
