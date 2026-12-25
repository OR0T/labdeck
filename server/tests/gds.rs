mod common;

use std::path::Path;

use common::{spawn_app_with, TestApp};
use gdsview::write::{Turn, Writer};
use serde_json::Value;

fn encode(path: &Path) -> String {
    path.to_str().unwrap().bytes().map(|b| format!("%{b:02X}")).collect()
}

fn layout(cell_name: &str) -> Vec<u8> {
    let mut w = Writer::new(1e-9);
    w.cell(cell_name);
    w.rect(4, 0, 0, 0, 100, 100);
    w.text(4, 0, [50, 50], "Z");
    w.end_cell();
    w.cell("TOP");
    w.aref(cell_name, 10, 10, [[0, 0], [2000, 0], [0, 2000]], Turn::default());
    w.end_cell();
    w.finish()
}

async fn app() -> (TestApp, tempfile::TempDir, reqwest::Client) {
    let home = tempfile::tempdir().unwrap();
    let home_path = std::fs::canonicalize(home.path()).unwrap();
    let app = spawn_app_with(|c| c.home = home_path).await;
    let client = app.login().await;
    (app, home, client)
}

/// The header and the numbers of a view.
fn unpack(bytes: &[u8]) -> (Value, Vec<f32>) {
    let length = u32::from_le_bytes(bytes[..4].try_into().unwrap()) as usize;
    let header = serde_json::from_slice(&bytes[4..4 + length]).unwrap();
    let data = bytes[4 + length..].chunks_exact(4).map(|c| f32::from_le_bytes(c.try_into().unwrap())).collect();
    (header, data)
}

#[tokio::test]
async fn a_layout_is_described_and_a_window_of_it_drawn() {
    let (app, home, client) = app().await;
    let file = home.path().join("chip.gds");
    std::fs::write(&file, layout("INV")).unwrap();
    std::fs::write(
        home.path().join("chip.lyp"),
        "<layer-properties><properties><name>poly</name><fill-color>#123456</fill-color><source>4/0@1</source></properties></layer-properties>",
    )
    .unwrap();

    let info = app.url(&format!("/api/files/gds/info?path={}", encode(&file)));
    assert_eq!(app.client.get(&info).send().await.unwrap().status(), 401);
    let found: Value = client.get(&info).send().await.unwrap().json().await.unwrap();
    assert_eq!(found["cells"].as_array().unwrap().len(), 2);
    assert_eq!(found["cells"][found["main"].as_u64().unwrap() as usize]["name"], "TOP");
    assert_eq!(found["layers"][0]["name"], "poly");
    assert_eq!(found["layers"][0]["fill"], "#123456");
    assert_eq!(found["layers"][0]["pattern"].as_array().unwrap().len(), 32);
    assert_eq!(found["lyp"], true);
    assert!((found["metres_per_dbu"].as_f64().unwrap() - 1e-9).abs() < 1e-20);

    let stamp = found["stamp"].as_str().unwrap();
    let view = format!(
        "/api/files/gds/view?path={}&stamp={stamp}&cell={}&x0=0&y0=0&x1=399&y1=199&scale=1&depth=8",
        encode(&file),
        found["main"],
    );
    assert_eq!(app.client.get(app.url(&view)).send().await.unwrap().status(), 401);
    let answer = client.get(app.url(&view)).send().await.unwrap();
    assert_eq!(answer.status(), 200);
    let (header, data) = unpack(&answer.bytes().await.unwrap());
    let group = &header["groups"][0];
    assert_eq!(group["instances"][1], 2 * 6);
    assert_eq!(group["layers"][0]["rects"][1], 4);
    let rects = group["layers"][0]["rects"][0].as_u64().unwrap() as usize;
    assert_eq!(&data[rects..rects + 4], &[0.0, 0.0, 100.0, 100.0]);

    let hidden: Vec<u8> = client.get(app.url(&format!("{view}&hidden=0"))).send().await.unwrap().bytes().await.unwrap().to_vec();
    assert_eq!(unpack(&hidden).0["groups"].as_array().unwrap().len(), 0);
    for bad in ["&cell=99", "&scale=-1", "&x1=nan", "&hidden=x"] {
        let url = bad.strip_prefix('&').unwrap().split('=').next().unwrap();
        let url = view.split('&').filter(|part| !part.starts_with(&format!("{url}="))).collect::<Vec<_>>().join("&") + bad;
        let status = client.get(app.url(&url)).send().await.unwrap().status();
        assert!(status == 400 || status == 404, "{bad} {status}");
    }
}

#[tokio::test]
async fn a_changed_file_is_read_again() {
    let (app, home, client) = app().await;
    let file = home.path().join("a.gds");
    std::fs::write(&file, layout("OLD")).unwrap();
    let info = app.url(&format!("/api/files/gds/info?path={}", encode(&file)));
    let before: Value = client.get(&info).send().await.unwrap().json().await.unwrap();
    std::fs::write(&file, layout("NEWER")).unwrap();
    let view = app.url(&format!(
        "/api/files/gds/view?path={}&stamp={}&cell=0&x0=0&y0=0&x1=9&y1=9&scale=1&depth=8",
        encode(&file),
        before["stamp"].as_str().unwrap()
    ));
    assert_eq!(client.get(&view).send().await.unwrap().status(), 409);
    let after: Value = client.get(&info).send().await.unwrap().json().await.unwrap();
    assert!(after["cells"].as_array().unwrap().iter().any(|c| c["name"] == "NEWER"));
}

#[tokio::test]
async fn files_that_are_not_layouts_are_told_apart() {
    let (app, home, client) = app().await;
    for (name, bytes, status, code) in [
        ("junk.gds", b"not a layout".to_vec(), 422, "bad_gds"),
        ("cycle.gds", cycle(), 422, "gds_cycle"),
    ] {
        let file = home.path().join(name);
        std::fs::write(&file, bytes).unwrap();
        let answer = client.get(app.url(&format!("/api/files/gds/info?path={}", encode(&file)))).send().await.unwrap();
        assert_eq!(answer.status(), status, "{name}");
        assert_eq!(answer.json::<Value>().await.unwrap()["error"], code);
    }
    let folder = encode(home.path());
    let answer = client.get(app.url(&format!("/api/files/gds/info?path={folder}"))).send().await.unwrap();
    assert_eq!(answer.status(), 400);
}

fn cycle() -> Vec<u8> {
    let mut w = Writer::new(1e-9);
    w.cell("A");
    w.sref("A", [0, 0], Turn::default());
    w.end_cell();
    w.finish()
}

/// Processor time this thread has used.
fn worked() -> std::time::Duration {
    let mut t = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: fills the struct it is given.
    assert_eq!(unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut t) }, 0);
    std::time::Duration::new(t.tv_sec as u64, t.tv_nsec as u32)
}

/// The server answers on the thread this test runs on, so what it works there can be told.
#[tokio::test]
async fn a_large_frame_is_packed_off_the_async_threads() {
    let (app, home, client) = app().await;
    let mut w = Writer::new(1e-9);
    w.cell("A");
    // A saw no two teeth of which are alike, so that packing it is work.
    let teeth = 60_000;
    let mut saw: Vec<[i32; 2]> = (0..teeth).map(|i| [i * 10, 1000 + (i64::from(i) * 7_919_993 % 99_991) as i32]).collect();
    saw.extend([[teeth * 10, 0], [0, 0]]);
    w.boundary(1, 0, &saw);
    for i in 0..3001 {
        w.rect(2, 0, i, 0, i + 1, 1);
    }
    w.end_cell();
    w.cell("TOP");
    w.aref("A", 4, 5, [[0, 0], [2_400_000, 0], [0, 500_000]], Turn::default());
    w.end_cell();
    let file = home.path().join("saw.gds");
    std::fs::write(&file, w.finish()).unwrap();
    let info: Value =
        client.get(app.url(&format!("/api/files/gds/info?path={}", encode(&file)))).send().await.unwrap().json().await.unwrap();
    let view = app.url(&format!(
        "/api/files/gds/view?path={}&stamp={}&cell={}&x0=0&y0=0&x1=2400000&y1=500000&scale=0.001&depth=8",
        encode(&file),
        info["stamp"].as_str().unwrap(),
        info["main"],
    ));
    let before = worked();
    let answer = client.get(&view).header("accept-encoding", "gzip").send().await.unwrap();
    let spent = worked() - before;
    assert_eq!(answer.headers()["content-encoding"], "gzip");
    let mut frame = Vec::new();
    std::io::Read::read_to_end(&mut flate2::read::GzDecoder::new(&answer.bytes().await.unwrap()[..]), &mut frame).unwrap();
    assert!(frame.len() > 8_000_000, "{}", frame.len());
    assert!(spent.as_millis() < 300, "{spent:?}");
}
