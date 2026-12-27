//! The app's scripts and long answers go gzip-packed to a browser that takes them so.

mod common;
use std::io::Read;

use common::spawn_app;
use reqwest::header::{ACCEPT_ENCODING, CONTENT_ENCODING, CONTENT_LENGTH};

fn unpacked(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    flate2::read::GzDecoder::new(data).read_to_end(&mut out).unwrap();
    out
}

#[tokio::test]
async fn a_long_list_is_packed_only_for_one_who_takes_it() {
    let app = spawn_app().await;
    let client = app.login().await;
    let folder = app.state_dir.path().join("many");
    std::fs::create_dir(&folder).unwrap();
    for n in 0..100 {
        std::fs::write(folder.join(format!("result-{n:03}.log")), "x").unwrap();
    }
    let ask = |path: String, takes: &'static str| client.get(app.url(&path)).header(ACCEPT_ENCODING, takes).send();
    let list = format!("/api/files/list?path={}", folder.display());

    let plain = ask(list.clone(), "identity").await.unwrap();
    assert!(!plain.headers().contains_key(CONTENT_ENCODING));
    let plain = plain.bytes().await.unwrap();
    for refused in ["br", "gzip;q=0, br"] {
        assert!(!ask(list.clone(), refused).await.unwrap().headers().contains_key(CONTENT_ENCODING), "{refused}");
    }

    let packed = ask(list, "gzip, deflate, br").await.unwrap();
    assert_eq!(packed.headers()[CONTENT_ENCODING], "gzip");
    assert_eq!(packed.headers()["vary"], "accept-encoding");
    let length: usize = packed.headers()[CONTENT_LENGTH].to_str().unwrap().parse().unwrap();
    let packed = packed.bytes().await.unwrap();
    assert_eq!(length, packed.len());
    assert!(packed.len() * 4 < plain.len(), "{} of {}", packed.len(), plain.len());
    let same = |data: &[u8]| serde_json::from_slice::<serde_json::Value>(data).unwrap()["entries"].clone();
    assert_eq!(same(&unpacked(&packed)), same(&plain));

    // A short answer, and a file of the owner's whatever it holds, go as they are.
    assert!(!ask("/api/health".into(), "gzip").await.unwrap().headers().contains_key(CONTENT_ENCODING));
    let own = folder.join("own.json");
    let text = format!("[{}1]", "1,".repeat(5000));
    std::fs::write(&own, &text).unwrap();
    let file = ask(format!("/api/files/content?path={}", own.display()), "gzip").await.unwrap();
    assert_eq!(file.status(), 200);
    assert!(!file.headers().contains_key(CONTENT_ENCODING));
    assert_eq!(file.text().await.unwrap(), text);
}

#[tokio::test]
async fn the_scripts_of_the_app_are_packed() {
    let app = spawn_app().await;
    let page = app.client.get(app.url("/")).send().await.unwrap().text().await.unwrap();
    // A checkout whose web app was not built has none.
    let Some(script) = page.split('"').find(|part| part.starts_with("/assets/") && part.ends_with(".js")) else { return };
    let plain = app.client.get(app.url(script)).send().await.unwrap();
    assert!(!plain.headers().contains_key(CONTENT_ENCODING));
    let (kind, cache) = (plain.headers()["content-type"].clone(), plain.headers()["cache-control"].clone());
    let plain = plain.bytes().await.unwrap();
    // The second is answered from what was kept of the first.
    for _ in 0..2 {
        let packed = app.client.get(app.url(script)).header(ACCEPT_ENCODING, "gzip").send().await.unwrap();
        assert_eq!(packed.headers()[CONTENT_ENCODING], "gzip");
        assert_eq!((&packed.headers()["content-type"], &packed.headers()["cache-control"]), (&kind, &cache));
        assert_eq!(unpacked(&packed.bytes().await.unwrap()), plain);
    }
}
