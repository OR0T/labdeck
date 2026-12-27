//! The read-only previews: what each shows of a file, and what it refuses or cuts short.

mod common;

use std::io::{Cursor, Write};
use std::path::Path;

use common::{spawn_app, TestApp};
use flate2::{write::GzEncoder, Compression};
use serde_json::{json, Value};
use zip::write::SimpleFileOptions;

fn encode(text: &str) -> String {
    text.bytes().map(|b| format!("%{b:02X}")).collect()
}

fn url(app: &TestApp, what: &str, path: &Path, more: &str) -> String {
    app.url(&format!("/api/files/{what}?path={}{more}", encode(path.to_str().unwrap())))
}

async fn ask(app: &TestApp, client: &reqwest::Client, what: &str, bytes: &[u8], more: &str) -> (u16, Value) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("file");
    std::fs::write(&path, bytes).unwrap();
    let response = client.get(url(app, what, &path, more)).send().await.unwrap();
    (response.status().as_u16(), response.json().await.unwrap())
}

#[tokio::test]
async fn every_preview_needs_a_sign_in() {
    let app = spawn_app().await;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.zip");
    std::fs::write(&path, zip_of(&[("a", b"a")])).unwrap();
    for what in ["archive"] {
        let status = reqwest::Client::new().get(url(&app, what, &path, "")).send().await.unwrap().status();
        assert_eq!(status, 401, "{what}");
    }
}

// Archives.

fn zip_of(parts: &[(&str, &[u8])]) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in parts {
        writer.start_file(*name, SimpleFileOptions::default()).unwrap();
        writer.write_all(bytes).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

/// One entry of a tar: its header, and its bytes to whole blocks. `size` is what the header says.
fn tar_entry(name: &[u8], kind: u8, data: &[u8], size: u64) -> Vec<u8> {
    let mut header = [0u8; 512];
    header[..name.len()].copy_from_slice(name);
    header[124..136].copy_from_slice(format!("{size:011o}\0").as_bytes());
    header[136..148].copy_from_slice(b"14000000000\0");
    header[156] = kind;
    header[257..265].copy_from_slice(b"ustar\x0000");
    header[148..156].copy_from_slice(b"        ");
    let sum: u32 = header.iter().map(|&b| u32::from(b)).sum();
    header[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
    let mut out = header.to_vec();
    out.extend_from_slice(data);
    out.resize(512 + data.len().div_ceil(512) * 512, 0);
    out
}

fn tar_of(entries: &[Vec<u8>]) -> Vec<u8> {
    let mut out = entries.concat();
    out.resize(out.len() + 1024, 0);
    out
}

fn gz(bytes: &[u8]) -> Vec<u8> {
    let mut encoder = GzEncoder::new(Vec::new(), Compression::fast());
    encoder.write_all(bytes).unwrap();
    encoder.finish().unwrap()
}

fn names(listing: &Value) -> Vec<&str> {
    listing["entries"].as_array().unwrap().iter().map(|e| e["name"].as_str().unwrap()).collect()
}

#[tokio::test]
async fn a_zip_is_listed_from_its_directory_without_unpacking() {
    let app = spawn_app().await;
    let client = app.login().await;
    // A bomb: 64 MiB of zeros in a few kilobytes. Listing it gives only what its record says.
    let zeros = vec![0u8; 64 << 20];
    let bytes = zip_of(&[("docs/", b""), ("docs/readme.txt", b"hello"), ("../../etc/x", b"no"), ("bad\x07name\n", b""), ("big.bin", &zeros)]);
    assert!(bytes.len() < 1 << 20);
    let (status, listing) = ask(&app, &client, "archive", &bytes, "").await;
    assert_eq!(status, 200);
    assert_eq!(names(&listing), ["docs", "docs/readme.txt", "../../etc/x", "bad\u{fffd}name\u{fffd}", "big.bin"]);
    assert_eq!(listing["count"], 5);
    assert_eq!(listing["total"], 5 + 2 + (64 << 20));
    assert_eq!(listing["entries"][0]["dir"], true);
    assert_eq!(listing["entries"][1]["size"], 5);
    assert!(listing["entries"][1]["date"].as_str().unwrap().len() == 16);
    assert_eq!(listing["cut"], false);
    assert_eq!(listing["partial"], false);

    // Something in front, as a program that unpacks itself has.
    let front = [b"#!/bin/sh\nexit 0\n".as_slice(), &zip_of(&[("a.txt", b"a")])].concat();
    let (_, listing) = ask(&app, &client, "archive", &front, "").await;
    assert_eq!(names(&listing), ["a.txt"]);

    // Cut off, or no archive at all.
    for broken in [&bytes[..bytes.len() / 2], b"just words".as_slice(), b""] {
        let (status, body) = ask(&app, &client, "archive", broken, "").await;
        assert_eq!((status, body["error"].as_str()), (422, Some("broken")));
    }
}

#[tokio::test]
async fn a_long_list_is_cut_and_still_counted() {
    let app = spawn_app().await;
    let client = app.login().await;
    let entries: Vec<Vec<u8>> = (0..20_005).map(|i| tar_entry(format!("f{i}").as_bytes(), b'0', b"", 0)).collect();
    let (_, listing) = ask(&app, &client, "archive", &tar_of(&entries), "").await;
    assert_eq!(listing["entries"].as_array().unwrap().len(), 20_000);
    assert_eq!((&listing["count"], &listing["cut"], &listing["partial"]), (&json!(20_005), &json!(true), &json!(false)));
}

#[tokio::test]
async fn a_tar_is_listed_packed_or_not() {
    let app = spawn_app().await;
    let client = app.login().await;
    let long = "deep/".repeat(40) + "end.txt";
    let pax = b"30 path=\xed\x95\x9c\xea\xb8\x80/\xeb\xac\xb8\xec\x84\x9c.txt\n";
    let pax = [format!("{} ", pax.len()).as_bytes(), &pax[3..]].concat();
    let tar = tar_of(&[
        tar_entry(b"src/", b'5', b"", 0),
        tar_entry(b"src/a.rs", b'0', b"fn main() {}\n", 13),
        tar_entry(b"././@LongLink", b'L', long.as_bytes(), long.len() as u64),
        tar_entry(b"cut-short", b'0', b"x", 1),
        tar_entry(b"PaxHeader", b'x', &pax, pax.len() as u64),
        tar_entry(b"short", b'0', b"", 0),
        tar_entry(b"../up", b'2', b"", 0),
        // CP949, as a Korean tool on Windows writes it.
        tar_entry(b"\xc7\xd1\xb1\xdb.txt", b'0', b"", 0),
    ]);
    for bytes in [tar.clone(), gz(&tar)] {
        let (status, listing) = ask(&app, &client, "archive", &bytes, "").await;
        assert_eq!(status, 200, "{listing}");
        assert_eq!(names(&listing), ["src", "src/a.rs", &long, "한글/문서.txt", "../up", "한글.txt"]);
        assert_eq!(listing["total"], 14);
        assert_eq!(listing["entries"][4]["link"], true);
        assert_eq!(listing["partial"], false);
    }
}

#[tokio::test]
async fn a_tar_that_ends_early_or_claims_too_much_is_partial() {
    let app = spawn_app().await;
    let client = app.login().await;
    let first = tar_entry(b"a.txt", b'0', b"a", 1);
    // A header that says 8 GiB follow, and nothing does.
    let huge = tar_of(&[first.clone(), tar_entry(b"huge", b'0', b"", (8 << 30) - 1)]);
    let cut = gz(&tar_of(&[first.clone(), tar_entry(b"b", b'0', &[7u8; 100_000], 100_000)]));
    let junk = [first.clone(), vec![9u8; 512]].concat();
    for bytes in [huge.clone(), gz(&huge), cut[..cut.len() - 40].to_vec(), junk] {
        let (status, listing) = ask(&app, &client, "archive", &bytes, "").await;
        assert_eq!(status, 200, "{listing}");
        assert_eq!(names(&listing)[0], "a.txt");
        assert_eq!(listing["partial"], true, "{listing}");
    }
    for broken in [gz(b"not a tar, only words that are packed"), vec![0x1f, 0x8b, 1, 2, 3]] {
        assert_eq!(ask(&app, &client, "archive", &broken, "").await.0, 422);
    }
    // A long name as large as the header says it is takes no more than what is kept of it.
    let endless = tar_of(&[first, tar_entry(b"L", b'L', b"name", (8 << 30) - 1)]);
    let (_, listing) = ask(&app, &client, "archive", &gz(&endless), "").await;
    assert_eq!(listing["partial"], true);
}
