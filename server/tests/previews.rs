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
    for what in ["archive", "npy", "report"] {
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

// NumPy arrays.

fn npy(version: u8, header: &str, values: &[u8]) -> Vec<u8> {
    let mut out = [b"\x93NUMPY".as_slice(), &[version, 0]].concat();
    match version {
        1 => out.extend_from_slice(&(header.len() as u16).to_le_bytes()),
        _ => out.extend_from_slice(&(header.len() as u32).to_le_bytes()),
    }
    out.extend_from_slice(header.as_bytes());
    out.extend_from_slice(values);
    out
}

fn header(descr: &str, fortran: bool, shape: &str) -> String {
    let fortran = if fortran { "True" } else { "False" };
    format!("{{'descr': '{descr}', 'fortran_order': {fortran}, 'shape': {shape}, }}\n")
}

fn array(descr: &str, shape: &str, values: &[u8]) -> Vec<u8> {
    npy(1, &header(descr, false, shape), values)
}

#[tokio::test]
async fn an_array_shows_its_header_and_first_values() {
    let app = spawn_app().await;
    let client = app.login().await;
    let row = |answer: &Value, r: usize| answer["table"]["rows"][r].clone();

    // 200 rows of 60 columns: the first 100 by 50.
    let values: Vec<u8> = (0..200 * 60).flat_map(|i| (i as i32).to_le_bytes()).collect();
    let (status, answer) = ask(&app, &client, "npy", &array("<i4", "(200, 60)", &values), "").await;
    assert_eq!(status, 200);
    assert_eq!(answer["arrays"], json!([{"name": "", "dtype": "int32", "shape": [200, 60], "fortran": false, "hidden": null}]));
    let table = &answer["table"];
    assert_eq!((table["rows"].as_array().unwrap().len(), table["rows"][0].as_array().unwrap().len()), (100, 50));
    assert_eq!((&table["total_rows"], &table["total_columns"], &table["short"]), (&json!(200), &json!(60), &json!(false)));
    assert_eq!(row(&answer, 1)[2], "62");

    // Fortran order, three dimensions, big-endian: the slice [0, :, :] of a (2, 2, 3) array.
    let values: Vec<u8> = (0..12).flat_map(|i| f64::from(i).to_be_bytes()).collect();
    let (_, answer) = ask(&app, &client, "npy", &npy(2, &header(">f8", true, "(2, 2, 3)"), &values), "").await;
    assert_eq!(answer["table"]["slice"], "[0, :, :]");
    assert_eq!(answer["arrays"][0]["dtype"], "float64 (big-endian)");
    assert_eq!(answer["table"]["rows"], json!([["0.0", "4.0", "8.0"], ["2.0", "6.0", "10.0"]]));

    for (descr, bytes, shown) in [
        ("|b1", vec![0, 1], ["False", "True"]),
        ("<i8", [(-1i64).to_le_bytes(), i64::MIN.to_le_bytes()].concat(), ["-1", "-9223372036854775808"]),
        (">i2", vec![0xff, 0xfe, 0, 5], ["-2", "5"]),
        ("<u8", [u64::MAX.to_le_bytes(), 7u64.to_le_bytes()].concat(), ["18446744073709551615", "7"]),
        ("<f2", vec![0x00, 0x3c, 0x00, 0x7e], ["1.0", "nan"]),
        ("<f4", [1.5f32.to_le_bytes(), f32::NEG_INFINITY.to_le_bytes()].concat(), ["1.5", "-inf"]),
        ("<c8", [1f32, -2.0, 0.0, 3.0].iter().flat_map(|v| v.to_le_bytes()).collect(), ["1.0-2.0j", "0.0+3.0j"]),
        ("|S3", b"ab\0c\x07d".to_vec(), ["ab", "c\u{fffd}d"]),
        (">U2", [0xd55cu32, 0xae00, 0x61, 0].iter().flat_map(|c| c.to_be_bytes()).collect(), ["한글", "a"]),
    ] {
        let (_, answer) = ask(&app, &client, "npy", &array(descr, "(2,)", &bytes), "").await;
        assert_eq!(answer["table"]["rows"], json!([[shown[0]], [shown[1]]]), "{descr}");
    }
    let (_, answer) = ask(&app, &client, "npy", &npy(3, &header("<i4", false, "()"), &9i32.to_le_bytes()), "").await;
    assert_eq!(answer["table"]["rows"], json!([["9"]]));
    let (_, answer) = ask(&app, &client, "npy", &array("<i4", "(3, 0)", b""), "").await;
    assert_eq!(answer["table"]["rows"], json!([]));
}

#[tokio::test]
async fn an_array_that_claims_more_than_it_holds_or_holds_objects() {
    let app = spawn_app().await;
    let client = app.login().await;

    // Exabytes claimed, eight bytes held: what is there shows and nothing is made room for.
    for shape in ["(1000000000000, 1000000000000)", "(18446744073709551615, 18446744073709551615, 3)"] {
        let (status, answer) = ask(&app, &client, "npy", &array("<i4", shape, &[1, 0, 0, 0, 2, 0, 0, 0]), "").await;
        assert_eq!(status, 200);
        assert_eq!(answer["table"]["short"], true);
        assert_eq!(answer["table"]["rows"][0][0], "1");
        assert_eq!(answer["table"]["rows"][99][0], Value::Null);
    }
    let (_, answer) = ask(&app, &client, "npy", &array("|S99999999999", "(2,)", b"abc"), "").await;
    assert_eq!(answer["table"]["short"], true);

    // A pickle of an object array is never read.
    let (_, answer) = ask(&app, &client, "npy", &array("|O", "(2,)", b"\x80\x04cos\nsystem\n"), "").await;
    assert_eq!((&answer["arrays"][0]["hidden"], &answer["table"]), (&json!("object"), &Value::Null));
    let structured = "{'descr': [('x', '<f8'), ('who', '|O')], 'fortran_order': False, 'shape': (1,), }";
    let (_, answer) = ask(&app, &client, "npy", &npy(1, structured, b""), "").await;
    assert_eq!(answer["arrays"][0]["dtype"], "structured (x, who)");
    assert_eq!(answer["arrays"][0]["hidden"], "structured");
    let (_, answer) = ask(&app, &client, "npy", &array("<M8[ns]", "(1,)", b""), "").await;
    assert_eq!(answer["arrays"][0]["hidden"], "other");

    let good = array("<i4", "(1,)", b"");
    let deep = format!("{{'descr': {}{}, 'fortran_order': False, 'shape': (), }}", "[".repeat(5000), "]".repeat(5000));
    for broken in [&good[..8], &good[..30], b"\x93NUMPY\x09\x00", b"\x93NUMPY\x02\x00\xff\xff\xff\xff", &npy(1, &deep, b""), &npy(1, "os.system()", b"")] {
        assert_eq!(ask(&app, &client, "npy", broken, "").await.0, 422);
    }
}

#[tokio::test]
async fn a_npz_lists_its_arrays_and_one_is_chosen() {
    let app = spawn_app().await;
    let client = app.login().await;
    let big: Vec<u8> = (0..500_000u32).flat_map(|i| i.to_le_bytes()).collect();
    let big = array("<u4", "(5000, 100)", &big);
    let pickled = array("|O", "()", b"\x80\x04");
    let npz = zip_of(&[("weights.npy", &big), ("names.npy", &array("|S2", "(1,)", b"hi")), ("o.npy", &pickled), ("junk.npy", b"junk")]);
    let (status, answer) = ask(&app, &client, "npy", &npz, "").await;
    assert_eq!(status, 200);
    assert_eq!(answer["arrays"].as_array().unwrap().iter().map(|a| a["name"].as_str().unwrap()).collect::<Vec<_>>(), ["weights", "names", "o", "junk"]);
    assert_eq!(answer["arrays"][3]["hidden"], "broken");
    // Packed: read forward as far as the last value shown.
    assert_eq!(answer["table"]["rows"][99][49], "9949");
    assert_eq!(answer["table"]["short"], false);
    let (_, answer) = ask(&app, &client, "npy", &npz, "&array=1").await;
    assert_eq!((&answer["chosen"], &answer["table"]["rows"]), (&json!(1), &json!([["hi"]])));
    let (_, answer) = ask(&app, &client, "npy", &npz, "&array=2").await;
    assert_eq!(answer["table"], Value::Null);
    assert_eq!(ask(&app, &client, "npy", &npz[..100], "").await.0, 422);
}

// LVS and DRC results.

async fn report(app: &TestApp, client: &reqwest::Client, text: &str) -> (u16, Value) {
    ask(app, client, "report", text.as_bytes(), "").await
}

/// The kind the text viewer's opening says a file is, whatever it is called.
async fn told(app: &TestApp, client: &reqwest::Client, text: &str) -> Value {
    ask(app, client, "text/open", text.as_bytes(), "").await.1["report"].clone()
}

const STARS: &str = "**************************************************************************\n";

fn section(title: &str) -> String {
    format!("{STARS}                      {title}\n{STARS}")
}

/// A Calibre LVS report with this word in the overall banner, then `more`.
fn lvs(overall: &str, more: &str) -> String {
    let head = "##################################################\n##                                              ##\n##          C A L I B R E    S Y S T E M        ##\n##                                              ##\n##             L V S   R E P O R T              ##\n##                                              ##\n##################################################\n\nREPORT FILE NAME:         made_up.lvs.rep\nLAYOUT NAME:              top.gds\n\n";
    let banner = match overall {
        "" => String::new(),
        word => format!("                  #   #         #####################\n                   # #          #                   #\n                    #           #     {word}     #\n                   # #          #                   #\n                  #   #         #####################\n"),
    };
    format!("{head}{}\n\n{banner}\n{more}", section("OVERALL COMPARISON RESULTS"))
}

#[tokio::test]
async fn a_calibre_lvs_report_passes_only_on_its_own_word() {
    let app = spawn_app().await;
    let client = app.login().await;
    let cells = |status: &str| {
        format!("{}\n  Result         Layout                        Source\n  -----------    -----------                   --------------\n  CORRECT        inv_made_up                   inv_made_up\n  {status}      top_made_up                   top_made_up\n\n{}", section("CELL  SUMMARY"), section("LVS PARAMETERS"))
    };

    let good = lvs("CORRECT", &cells("CORRECT"));
    assert_eq!(told(&app, &client, &good).await, "calibre-lvs");
    let (status, answer) = report(&app, &client, &good).await;
    assert_eq!(status, 200);
    assert_eq!((&answer["verdict"], &answer["result"], &answer["items"]), (&json!("pass"), &json!("CORRECT"), &json!([])));

    // INCORRECT holds the word CORRECT.
    let nets = format!("{}\n LAYOUT CELL NAME:         top_made_up\n SOURCE CELL NAME:         top_made_up\n\n{STARS}                         INCORRECT NETS\nDISC#  LAYOUT NAME                    SOURCE NAME\n{STARS}\n  1    Net 5 (1.200,3.400)            net_a\n                                      ** missing connection **\n\n  2    Net 9                          net_b\n", section("CELL COMPARISON RESULTS ( TOP LEVEL )"));
    let bad = lvs("INCORRECT", &(cells("INCORRECT") + &nets));
    let (_, answer) = report(&app, &client, &bad).await;
    assert_eq!((&answer["verdict"], &answer["result"]), (&json!("fail"), &json!("INCORRECT")));
    let items = answer["items"].as_array().unwrap();
    assert_eq!(items[0]["title"], "top_made_up / top_made_up");
    assert_eq!(items[1]["title"], "INCORRECT NETS #1 · top_made_up");
    assert!(items[1]["detail"].as_str().unwrap().contains("missing connection"));
    let at = items[2]["at"].as_u64().unwrap() as usize;
    assert!(bad[at..].starts_with("  2    Net 9"));

    let (_, answer) = report(&app, &client, &lvs("NOT COMPARED", "  Error:    Power or ground net missing.\n")).await;
    assert_eq!((&answer["verdict"], &answer["result"]), (&json!("fail"), &json!("NOT COMPARED")));

    // No banner: nothing is guessed, however the rest reads.
    let none = lvs("", &(cells("CORRECT") + "  CORRECT\n#  CORRECT  #\nThe nets are CORRECT.\n"));
    for text in [none, good[..good.find("#     CORRECT").unwrap()].to_string()] {
        let (_, answer) = report(&app, &client, &text).await;
        assert_eq!((&answer["verdict"], &answer["result"]), (&json!("unknown"), &Value::Null), "{text}");
    }
    // The banner says correct and something else says it is not.
    for against in [cells("INCORRECT"), nets.clone(), "  Error:    Different numbers of nets.\n".to_string()] {
        let (_, answer) = report(&app, &client, &lvs("CORRECT", &against)).await;
        assert_eq!(answer["verdict"], "unknown", "{against}");
    }
}

/// A Calibre DRC summary report with these rules and results in all.
fn drc(rules: &[(&str, u64)], generated: Option<u64>) -> String {
    let rule = "--------------------------------------------------------------------------------\n";
    let mut out = format!("=================================================================================\n=== CALIBRE::DRC-H SUMMARY REPORT\n===\nExecution Date/Time:       Mon Jan 15 14:03:02 2024\n{rule}--- RULECHECK RESULTS STATISTICS\n---\n");
    for (name, count) in rules {
        out += &format!("RULECHECK {name} ................ TOTAL Result Count = {count} ({count})\n");
    }
    out += &format!("{rule}--- RULECHECK RESULTS STATISTICS (BY CELL)\n---\nCELL top ...... TOTAL Result Count = 9 (9)\n    RULECHECK ignored ...... TOTAL Result Count = 9 (9)\n{rule}--- SUMMARY\n---\n");
    out += &format!("TOTAL DRC RuleChecks Executed:   {}\n", rules.len());
    if let Some(n) = generated {
        out += &format!("TOTAL DRC Results Generated:     {n} ({n})\n");
    }
    out
}

#[tokio::test]
async fn a_calibre_lvs_report_is_read_with_its_drawing_indented_and_around_the_box() {
    let app = spawn_app().await;
    let client = app.login().await;
    let text = |word: &str| {
        format!("\n      ##########################\n      ##  C A L I B R E    S Y S T E M  ##\n      ##   L V S   R E P O R T   ##\n      ##########################\n\n  OVERALL COMPARISON RESULTS\n\n        #      #####################   _   _\n     #  #      #                   #   *   *\n      ##       #     {word}     #     |\n               #                   #   \\___/\n               #####################\n")
    };
    assert_eq!(told(&app, &client, &text("CORRECT")).await, "calibre-lvs");
    assert_eq!(report(&app, &client, &text("CORRECT")).await.1["verdict"], "pass");
    assert_eq!(report(&app, &client, &text("INCORRECT")).await.1["verdict"], "fail");
    // Words beside the box make it no banner.
    let talked = text("CORRECT").replace("#     |", "# not really");
    assert_eq!(report(&app, &client, &talked).await.1["verdict"], "unknown");
}

#[tokio::test]
async fn a_calibre_drc_summary_lists_the_rules_with_results_most_first() {
    let app = spawn_app().await;
    let client = app.login().await;
    let bad = drc(&[("M1.W.1", 2), ("M1.S.1", 0), ("V1.EN.1", 40)], Some(42));
    assert_eq!(told(&app, &client, &bad).await, "calibre-drc");
    let (_, answer) = report(&app, &client, &bad).await;
    assert_eq!((&answer["verdict"], &answer["total"]), (&json!("fail"), &json!(42)));
    let titles: Vec<_> = answer["items"].as_array().unwrap().iter().map(|i| (i["title"].as_str().unwrap(), i["count"].as_u64().unwrap())).collect();
    assert_eq!(titles, [("V1.EN.1", 40), ("M1.W.1", 2)]);

    let good = drc(&[("M1.W.1", 0), ("M1.S.1", 0)], Some(0));
    assert_eq!(report(&app, &client, &good).await.1["verdict"], "pass");
    let skipped = good.replace("TOTAL Result Count = 0 (0)", "NOT EXECUTED");
    for unsure in [drc(&[("M1.W.1", 0)], None), drc(&[], Some(0)), skipped, good.replace("TOTAL DRC Results", "TOTAL Results")] {
        assert_eq!(report(&app, &client, &unsure).await.1["verdict"], "unknown", "{unsure}");
    }
    assert_eq!(report(&app, &client, &drc(&[("M1.W.1", 3)], None)).await.1["verdict"], "fail");
}

#[tokio::test]
async fn a_calibre_results_database_counts_its_rules_and_never_passes() {
    let app = spawn_app().await;
    let client = app.login().await;
    let db = "top_made_up 1000\nM1.W.1\n1 1 2 Jan 15 14:03:02 2024\nRule File Pathname: /made/up.rules\nM1 width below 0.1\np 1 4\n0 0\n100 0\n100 100\n0 100\nM1.S.1\n0 0 1 Jan 15 14:03:02 2024\nM1 spacing\nV1.EN.1\n2 2 1 Jan 15 14:03:02 2024\nvia enclosure\ne 1 1\nCN top c 1 0 0 1 0 0\n0 0 5 0\ne 2 1\n0 9 5 9\n";
    assert_eq!(told(&app, &client, db).await, "calibre-db");
    let (_, answer) = report(&app, &client, db).await;
    assert_eq!((&answer["verdict"], &answer["total"], &answer["complete"]), (&json!("fail"), &json!(3), &json!(true)));
    assert_eq!(answer["items"][0]["title"], "V1.EN.1");
    assert_eq!(answer["items"][1]["detail"], "M1 width below 0.1");
    let at = answer["items"][1]["at"].as_u64().unwrap() as usize;
    assert!(db[at..].starts_with("M1.W.1"));
    // Cut off inside its results.
    let (_, answer) = report(&app, &client, &db[..db.find("e 2 1").unwrap()]).await;
    assert_eq!(answer["complete"], false);
    let none = "top_made_up 1000\nM1.W.1\n0 0 1 Jan 15 14:03:02 2024\nM1 width\n";
    let (_, answer) = report(&app, &client, none).await;
    assert_eq!((&answer["verdict"], &answer["notes"]), (&json!("unknown"), &json!(["no_verdict"])));
}

fn lyrdb(categories: &str, items: &str) -> String {
    format!("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<report-database>\n <description>made up</description>\n <top-cell>top</top-cell>\n <categories>\n{categories} </categories>\n <cells/>\n <items>\n{items} </items>\n</report-database>\n")
}

fn category(name: &str, inside: &str) -> String {
    format!("<category><name>{name}</name><description>about {name} &amp; more</description><categories>{inside}</categories></category>\n")
}

fn item(category: &str) -> String {
    format!("<item><tags/><category>{category}</category><cell>top</cell><values><value>box: (0,0;1,1)</value></values></item>\n")
}

#[tokio::test]
async fn a_klayout_database_counts_nested_categories() {
    let app = spawn_app().await;
    let client = app.login().await;
    // Names as KLayout writes them: quoted when they hold a dot or a quote.
    let categories = category("M1.W", &category("sub rule", "")) + &category("plain", "") + &category("it's", "") + &category("clean", "");
    let items = item("'M1.W'") + &item("'M1.W'.'sub rule'") + &item("'M1.W'.'sub rule'") + &item("plain").repeat(5) + &item("'it\\'s'");
    let bad = lyrdb(&categories, &items);
    assert_eq!(told(&app, &client, &bad).await, "klayout");
    let (_, answer) = report(&app, &client, &bad).await;
    assert_eq!((&answer["verdict"], &answer["total"]), (&json!("fail"), &json!(9)), "{answer}");
    let shown: Vec<_> = answer["items"].as_array().unwrap().iter().map(|i| (i["title"].as_str().unwrap(), i["count"].as_u64().unwrap(), i["depth"].as_u64().unwrap())).collect();
    assert_eq!(shown, [("plain", 5, 0), ("M1.W", 3, 0), ("sub rule", 2, 1), ("it's", 1, 0)]);
    assert_eq!(answer["items"][1]["detail"], "about M1.W & more");

    // It has no line that says it passed.
    let good = lyrdb(&category("M1.W", ""), "");
    let (_, answer) = report(&app, &client, &good).await;
    assert_eq!((&answer["verdict"], &answer["total"], &answer["notes"]), (&json!("unknown"), &json!(0), &json!(["no_verdict"])));

    let deep = lyrdb(&("<category><categories>".repeat(5000) + &"</categories></category>".repeat(5000)), "");
    let entities = good.replace("<report-database>", "<!DOCTYPE x [<!ENTITY a \"aaaa\"><!ENTITY b \"&a;&a;\">]>\n<report-database>").replace("made up", "&b;");
    let unknown_entity = good.replace("made up", "&b;");
    let cut = good[..good.len() - 10].to_string();
    let no_items = good.replace("<items>\n </items>", "");
    let no_checks = lyrdb("", "");
    let huge = good.replace("made up", &"x".repeat(17 << 20));
    let two_roots = good.clone() + "<report-database><items>" + &item("a");
    for unsure in [deep, unknown_entity, cut, no_items, no_checks, huge, two_roots] {
        let (status, answer) = report(&app, &client, &unsure).await;
        assert_eq!((status, answer["verdict"].as_str()), (200, Some("unknown")), "{}", &unsure[..unsure.len().min(400)]);
    }
    // A DOCTYPE before the root is not taken for a report at all, or passes nothing.
    let (status, answer) = report(&app, &client, &entities).await;
    assert!(status == 400 || answer["verdict"] == "unknown", "{answer}");
}

fn netgen(result: &str) -> String {
    format!("Subcircuit summary:\nCircuit 1: inv_made_up                     |Circuit 2: inv_made_up\n-------------------------------------------|-------------------------------------------\nnfet (1)                                   |nfet (1)\nNumber of devices: 2                       |Number of devices: 2\n---------------------------------------------------------------------------------------\nResolving symmetries by property value.\n{result}")
}

#[tokio::test]
async fn netgen_passes_only_when_its_final_result_is_a_unique_match() {
    let app = spawn_app().await;
    let client = app.login().await;
    let good = netgen("Netlists match uniquely.\n\nFinal result: Circuits match uniquely.\n.\n");
    assert_eq!(told(&app, &client, &good).await, "netgen");
    let (_, answer) = report(&app, &client, &good).await;
    assert_eq!((&answer["verdict"], &answer["result"]), (&json!("pass"), &json!("Circuits match uniquely.")));
    // The log writes the result on the line after.
    assert_eq!(report(&app, &client, &netgen("Final result: \nCircuits match uniquely.\n.\n")).await.1["verdict"], "pass");

    for failed in [
        "NET mismatches: Class fragments follow\nNet: a |(no matching net)\nFinal result: \nNetlists do not match.\n",
        "Final result: Top level cell failed pin matching.\n",
        "Final result: Circuits match uniquely.\nProperty errors were found.\n",
        "Netlists match uniquely with property errors.\nFinal result: Circuits match uniquely.\n.\n",
        "Final result: Circuits match uniquely with port errors.\n",
        "Final result: Netlists do not match.\nFinal result: Circuits match uniquely.\n.\n",
    ] {
        let (_, answer) = report(&app, &client, &netgen(failed)).await;
        assert_eq!(answer["verdict"], "fail", "{failed}");
        assert!(!answer["items"].as_array().unwrap().is_empty() || failed.contains("port"), "{failed}");
    }
    for unsure in [
        "Netlists match uniquely.\n",
        "Circuits match uniquely.\n",
        "Final result: \n",
        "Final result: Circuits match uniq",
        "Final result: Circuits match with 2 symmetries.\n",
        "Final result: Circuits match uniquely.\n.\nSubcircuit summary:\nCircuit 1: a |Circuit 2: a\n",
    ] {
        assert_eq!(report(&app, &client, &netgen(unsure)).await.1["verdict"], "unknown", "{unsure}");
    }
}

#[tokio::test]
async fn a_file_that_only_mentions_a_report_stays_text_and_a_packed_one_is_read() {
    let app = spawn_app().await;
    let client = app.login().await;
    for text in [
        "the CALIBRE SYSTEM LVS REPORT says CORRECT\n",
        "## C A L I B R E    S Y S T E M ##\nnothing else\n",
        "# === CALIBRE::DRC-H SUMMARY REPORT\n",
        "Subcircuit summary:\nno table\n",
        "<reports><report-database/></reports>\n",
        "top 1000\nM1.W.1\nno header\n",
    ] {
        assert_eq!(told(&app, &client, text).await, Value::Null, "{text}");
        assert_eq!(report(&app, &client, text).await.0, 400);
    }
    let packed = gz(drc(&[("M1.W.1", 1)], Some(1)).as_bytes());
    let (_, answer) = ask(&app, &client, "report", &packed, "").await;
    assert_eq!(answer["verdict"], "fail");
    // A gzip file cut off passes nothing.
    let packed = gz(netgen("Final result: Circuits match uniquely.\n.\n").as_bytes());
    let (_, answer) = ask(&app, &client, "report", &packed[..packed.len() - 8], "").await;
    assert_eq!((&answer["verdict"], &answer["complete"]), (&json!("unknown"), &json!(false)));
}
