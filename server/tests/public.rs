//! The name the server has outside, behind a tunnel that ends on this machine.

mod common;

use common::{client, spawn_app_with, TestApp, PASSWORD};
use reqwest::header::{HOST, ORIGIN, SET_COOKIE};
use serde_json::json;

const NAME: &str = "deck.example.com";

async fn outside() -> TestApp {
    spawn_app_with(|config| config.public_host = Some(NAME.into())).await
}

const KEY: &[u8] = b"a key for the tests!";

/// An authenticator app is on the account; `tests/totp.rs` is about adding one.
async fn owner(app: &TestApp) {
    app.login().await;
    app.state.store.set_meta("totp_secret", &hex::encode(KEY)).unwrap();
}

/// Signs in with the code the app shows now.
fn sign_in(app: &TestApp, host: &str, password: &str) -> reqwest::RequestBuilder {
    use labdeck::auth::Clock;
    let code = labdeck::auth::totp_code(KEY, app.clock.now() / 30);
    client().post(app.url("/api/auth/login")).header(HOST, host).json(&json!({"password": password, "code": code, "remember": true}))
}

#[tokio::test]
async fn the_outside_name_is_answered_only_where_it_is_set() {
    let app = outside().await;
    let health = |host: String| app.client.get(app.url("/api/health")).header(HOST, host).send();
    assert_eq!(health(NAME.into()).await.unwrap().status(), 200);
    // The tunnel hands the name on as it was asked for: without a port, and no other name.
    assert_eq!(health(format!("{NAME}:{}", app.port)).await.unwrap().status(), 403);
    assert_eq!(health(format!("evil.{NAME}")).await.unwrap().status(), 403);
    assert_eq!(health(format!("localhost:{}", app.port)).await.unwrap().status(), 200);

    let plain = spawn_app_with(|_| {}).await;
    assert_eq!(plain.client.get(plain.url("/api/health")).header(HOST, NAME).send().await.unwrap().status(), 403);
}

#[tokio::test]
async fn outside_the_page_is_its_own_origin_over_https() {
    let app = outside().await;
    let post = |origin: String| client().post(app.url("/api/auth/logout")).header(HOST, NAME).header(ORIGIN, origin).send();
    assert_eq!(post(format!("https://{NAME}")).await.unwrap().status(), 204);
    assert_eq!(post(format!("http://{NAME}")).await.unwrap().status(), 403);
    assert_eq!(post("https://evil.example".into()).await.unwrap().status(), 403);
    // A page of the outside name has no say under the local one, nor the other way round.
    let local = client().post(app.url("/api/auth/logout")).header(ORIGIN, format!("https://{NAME}")).send().await.unwrap();
    assert_eq!(local.status(), 403);
    assert_eq!(post(format!("http://localhost:{}", app.port)).await.unwrap().status(), 403);

    let page = app.client.get(app.url("/")).header(HOST, NAME).send().await.unwrap();
    let policy = page.headers()["content-security-policy"].to_str().unwrap();
    assert!(policy.contains(&format!("connect-src 'self' wss://{NAME}")), "{policy}");
    assert_eq!(page.headers()["strict-transport-security"], "max-age=31536000");
    let local = app.client.get(app.url("/")).send().await.unwrap();
    assert!(!local.headers().contains_key("strict-transport-security"));
}

#[tokio::test]
async fn a_cookie_given_outside_travels_over_https_only() {
    let app = outside().await;
    owner(&app).await;
    let response = sign_in(&app, NAME, PASSWORD).send().await.unwrap();
    assert_eq!(response.status(), 204);
    let cookie = response.headers()[SET_COOKIE].to_str().unwrap().to_string();
    assert!(cookie.contains("; Secure"), "{cookie}");
    // The same device session works under the name it was given for.
    let session = common::Session::from(&response);
    let me = session.on(app.client.get(app.url("/api/auth/state"))).header(HOST, NAME).send().await.unwrap();
    assert_eq!(me.json::<serde_json::Value>().await.unwrap()["authed"], true);
    // Outside too the cookie alone is nothing.
    let cookie_only = app.client.get(app.url("/api/auth/state")).header(HOST, NAME).header("cookie", &session.cookie).send().await.unwrap();
    assert_eq!(cookie_only.json::<serde_json::Value>().await.unwrap()["authed"], false);

    let local = sign_in(&app, &format!("localhost:{}", app.port), PASSWORD).send().await.unwrap();
    assert!(!local.headers()[SET_COOKIE].to_str().unwrap().contains("Secure"));
}

#[tokio::test]
async fn guessing_from_outside_is_slow_and_does_not_lock_the_owner_out() {
    let app = outside().await;
    owner(&app).await;
    let local = format!("localhost:{}", app.port);
    // Five wrong guesses a minute from outside, then none.
    for _ in 0..5 {
        assert_eq!(sign_in(&app, NAME, "wrong-password").send().await.unwrap().status(), 401);
    }
    assert_eq!(sign_in(&app, NAME, "wrong-password").send().await.unwrap().status(), 429);
    assert_eq!(sign_in(&app, NAME, PASSWORD).send().await.unwrap().status(), 429);
    // On the machine itself the owner still signs in.
    assert_eq!(sign_in(&app, &local, PASSWORD).send().await.unwrap().status(), 204);

    // Twenty wrong guesses an hour, however they are spread.
    for _ in 0..3 {
        app.clock.advance(61);
        for _ in 0..5 {
            assert_eq!(sign_in(&app, NAME, "wrong-password").send().await.unwrap().status(), 401);
        }
    }
    app.clock.advance(61);
    assert_eq!(sign_in(&app, NAME, PASSWORD).send().await.unwrap().status(), 429);
    assert_eq!(sign_in(&app, &local, PASSWORD).send().await.unwrap().status(), 204);
    app.clock.advance(3600);
    assert_eq!(sign_in(&app, NAME, PASSWORD).send().await.unwrap().status(), 204);
}
