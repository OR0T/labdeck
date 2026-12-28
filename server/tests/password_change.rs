//! In a file of its own: password checks wait for one another across a whole program, and the
//! other sign-in tests would move the moments this one aims at.

mod common;
use common::{client, spawn_app, PASSWORD};
use serde_json::{json, Value};

#[tokio::test(flavor = "multi_thread")]
async fn a_sign_in_with_the_old_password_does_not_outlast_its_change() {
    let app = spawn_app().await;
    let mine = app.login().await;
    let started = std::time::Instant::now();
    app.login_again().await;
    let one_check = started.elapsed();
    let mut passwords = [PASSWORD, "another long one"];
    // Sent while the change is under way, at one moment after another: while the new password is
    // being hashed the old one is still stored, and is checked after the change.
    for step in 0..10 {
        let [old, new] = passwords;
        let late = async {
            tokio::time::sleep(one_check.mul_f32(0.3 + 0.2 * step as f32)).await;
            client().post(app.url("/api/auth/login")).json(&json!({"password": old, "remember": true})).send().await.unwrap()
        };
        let change = mine.post(app.url("/api/auth/password")).json(&json!({"current": old, "new": new})).send();
        assert_eq!(tokio::join!(change, late).0.unwrap().status(), 204);
        let devices: Value = mine.get(app.url("/api/auth/devices")).send().await.unwrap().json().await.unwrap();
        assert_eq!(devices.as_array().unwrap().len(), 1, "sign-in {step} is left: {devices}");
        passwords.reverse();
        app.clock.advance(61);
    }
}
