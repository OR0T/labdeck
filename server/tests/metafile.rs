//! EMF and WMF pictures: what is drawn, what keeps its note, and that no bytes can harm.

mod common;

use std::io::{Cursor, Write};

use labdeck::office::{self, metafile, Kind};
use proptest::prelude::*;
use zip::write::SimpleFileOptions;

fn words(values: &[i32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

fn record(kind: u32, body: &[u8]) -> Vec<u8> {
    let mut body = body.to_vec();
    body.resize(body.len().div_ceil(4) * 4, 0);
    let mut out = words(&[kind as i32, body.len() as i32 + 8]);
    out.extend(body);
    out
}

fn eof() -> Vec<u8> {
    record(14, &words(&[0, 16, 20]))
}

/// An EMF of 100 by 100 pixels holding `records`.
fn emf(records: &[Vec<u8>]) -> Vec<u8> {
    let mut header = words(&[0, 0, 99, 99, 0, 0, 2646, 2646]);
    header.extend(b" EMF");
    header.extend(words(&[0x10000, 0, records.len() as i32 + 1]));
    header.extend([4, 0, 0, 0]);
    header.extend(words(&[0, 0, 0, 1000, 1000, 264, 264]));
    let mut out = record(1, &header);
    records.iter().for_each(|r| out.extend(r));
    out
}

fn rectangle() -> Vec<u8> {
    record(43, &words(&[10, 10, 90, 90]))
}

fn whole(records: &[Vec<u8>]) -> Vec<u8> {
    let mut records = records.to_vec();
    records.push(eof());
    emf(&records)
}

fn wmf() -> Vec<u8> {
    let mut out = 0x9AC6_CDD7u32.to_le_bytes().to_vec();
    for v in [0i16, 0, 0, 100, 100, 1440, 0, 0, 0] {
        out.extend(v.to_le_bytes());
    }
    for v in [1i16, 9, 0x300, 0, 0, 0, 0, 0, 0] {
        out.extend(v.to_le_bytes());
    }
    for (function, params) in [(0x020Bu16, vec![0i16, 0]), (0x020C, vec![100, 100]), (0x041B, vec![90, 90, 10, 10]), (0, vec![])] {
        out.extend((params.len() as u32 + 3).to_le_bytes());
        out.extend(function.to_le_bytes());
        params.iter().for_each(|p| out.extend(p.to_le_bytes()));
    }
    out
}

/// An EMF+ only picture: one 2 by 2 bitmap stretched over the frame.
fn plus_image() -> Vec<u8> {
    fn plus(kind: u16, flags: u16, data: &[u8]) -> Vec<u8> {
        let mut out = kind.to_le_bytes().to_vec();
        out.extend(flags.to_le_bytes());
        out.extend(words(&[data.len() as i32 + 12, data.len() as i32]));
        out.extend(data);
        out
    }
    let comment = |records: Vec<u8>| {
        let mut body = words(&[records.len() as i32 + 4]);
        body.extend(b"EMF+");
        body.extend(records);
        record(70, &body)
    };
    let version = 0xDBC0_1002u32 as i32;
    let mut bitmap = words(&[version, 1, 2, 2, 8, 0x0026_200A, 0]);
    bitmap.extend([0, 0, 255, 255].repeat(4));
    let mut draw = words(&[-1, 2]);
    for v in [0f32, 0.0, 2.0, 2.0, 0.0, 0.0, 100.0, 100.0] {
        draw.extend(v.to_le_bytes());
    }
    let mut first = plus(0x4001, 0, &words(&[version, 0, 96, 96]));
    first.extend(plus(0x4008, 5 << 8, &bitmap));
    first.extend(plus(0x401a, 0, &draw));
    first.extend(plus(0x4002, 0, &[]));
    // GDI+ ends these files with an EOF record four bytes short.
    emf(&[comment(first), record(14, &words(&[0, 16]))])
}

/// One glyph given by its number, in `face`.
fn glyph(face: &str, number: u16) -> Vec<u8> {
    let mut font = words(&[1, -20, 0, 0, 0, 400, 0, 0]);
    font.extend(face.encode_utf16().flat_map(u16::to_le_bytes));
    font.resize(96, 0);
    let mut text = words(&[0, 0, 99, 99, 2, 0, 0, 10, 50, 1, 76, 0x10, 0, 0, 0, 0, 80]);
    text.extend(number.to_le_bytes());
    text.extend([0, 0]);
    text.extend(words(&[10]));
    whole(&[record(82, &font), record(37, &words(&[1])), record(84, &text)])
}

fn clean(svg: &str) {
    assert!(svg.starts_with("<svg "), "{svg}");
    assert!(!svg.contains("<script") && !svg.contains("<a ") && !svg.contains("<foreignObject"), "{svg}");
    for (at, _) in svg.match_indices("href=\"") {
        assert!(svg[at + 6..].starts_with("data:image/"), "{svg}");
    }
    let mut reader = quick_xml::Reader::from_str(svg);
    loop {
        match reader.read_event() {
            Ok(quick_xml::events::Event::Eof) => break,
            Ok(_) => {}
            Err(e) => panic!("{e}: {svg}"),
        }
    }
}

#[test]
fn an_emf_and_a_wmf_are_drawn_as_svg() {
    for bytes in [whole(&[rectangle()]), wmf()] {
        let svg = metafile::to_svg(&bytes).expect("drawn");
        clean(&svg);
        assert!(svg.contains("<path"), "{svg}");
    }
}

#[test]
fn an_emf_plus_bitmap_with_a_short_end_record_is_drawn() {
    let svg = metafile::to_svg(&plus_image()).expect("drawn");
    clean(&svg);
    assert!(svg.contains("<image") && svg.contains("data:image/png;base64,"), "{svg}");
}

#[test]
fn calibris_apostrophe_given_by_glyph_number_is_written_out_and_other_glyphs_are_not_guessed() {
    let svg = metafile::to_svg(&glyph("Calibri", 859)).expect("drawn");
    assert!(svg.contains('\u{2019}'), "{svg}");
    assert_eq!(metafile::to_svg(&glyph("Calibri", 100)), None);
    assert_eq!(metafile::to_svg(&glyph("Arial", 859)), None);
}

/// Text in the file's own characters.
fn said(text: &str) -> Vec<u8> {
    let units: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let n = text.encode_utf16().count() as i32;
    let mut body = words(&[0, 0, 99, 99, 2, 0, 0, 10, 50, n, 76, 0, 0, 0, 0, 0, 0]);
    body.extend(&units);
    whole(&[rectangle(), record(84, &body)])
}

#[test]
fn text_that_xml_forbids_never_reaches_the_svg() {
    let svg = metafile::to_svg(&said("a<&\"b \u{1}\u{b}\u{ffff}\u{fffe}c")).expect("drawn");
    clean(&svg);
    assert!(svg.contains("&lt;&amp;"), "{svg}");
    let legal = |c: char| matches!(c, '\t' | '\n' | '\r' | ' '..='\u{d7ff}' | '\u{e000}'..='\u{fffd}' | '\u{10000}'..);
    assert!(svg.chars().all(legal), "{:?}", svg.chars().filter(|c| !legal(*c)).collect::<Vec<_>>());
}

#[test]
fn what_would_be_wrong_or_empty_is_not_drawn() {
    assert_eq!(metafile::to_svg(&whole(&[rectangle(), record(200, &[0; 8])])), None, "an unknown record");
    assert_eq!(metafile::to_svg(&whole(&[])), None, "nothing drawn");
    assert_eq!(metafile::to_svg(b"\x01\0\0\0 junk"), None);
    assert_eq!(metafile::to_svg(b""), None);
    // A bitmap said to be 100000 pixels square is not allocated.
    let mut blit = words(&[0, 0, 99, 99, 0, 0, 0, 0, 100_000, 100_000, 80, 40, 120, 4, 0, 0x00CC_0020, 100, 100]);
    blit.extend(words(&[40, 100_000, 100_000, 0x0020_0001, 0, 0, 0, 0, 0, 0, 0]));
    assert_eq!(metafile::to_svg(&whole(&[record(81, &blit)])), None);
}

fn zip_of(parts: &[(&str, &[u8])]) -> std::fs::File {
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in parts {
        writer.start_file(*name, SimpleFileOptions::default()).unwrap();
        writer.write_all(bytes).unwrap();
    }
    let mut file = tempfile::tempfile().unwrap();
    file.write_all(&writer.finish().unwrap().into_inner()).unwrap();
    file
}

fn model(kind: Kind, parts: &[(&str, &[u8])]) -> serde_json::Value {
    let office::Opened::Model(value) = office::open(zip_of(parts), kind).unwrap() else { panic!("a workbook") };
    value
}

#[test]
fn documents_show_the_pictures_that_can_be_drawn_and_mark_the_rest() {
    let good = whole(&[rectangle()]);
    let bad = whole(&[record(200, &[0; 8])]);

    // PPTX: a picture shape and the slide's background.
    let rels = |pairs: &[(&str, &str, &str)]| {
        let inner: String = pairs.iter().map(|(id, kind, target)| format!(r#"<Relationship Id="{id}" Type="x/{kind}" Target="{target}"/>"#)).collect();
        format!("<Relationships>{inner}</Relationships>")
    };
    let pic = |id: &str| format!(r#"<p:pic><p:nvPicPr><p:cNvPr id="2" name="p"/></p:nvPicPr><p:blipFill><a:blip r:embed="{id}"/></p:blipFill><p:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="100" cy="100"/></a:xfrm></p:spPr></p:pic>"#);
    let slide = format!(
        r#"<p:sld xmlns:p="p" xmlns:a="a" xmlns:r="r"><p:cSld><p:bg><p:bgPr><a:blipFill><a:blip r:embed="rId2"/></a:blipFill></p:bgPr></p:bg><p:spTree>{}{}</p:spTree></p:cSld></p:sld>"#,
        pic("rId1"),
        pic("rId2")
    );
    let value = model(
        Kind::Pptx,
        &[
            ("ppt/presentation.xml", br#"<p:presentation xmlns:p="p" xmlns:r="r"><p:sldIdLst><p:sldId id="256" r:id="rId1"/></p:sldIdLst><p:sldSz cx="1000" cy="1000"/></p:presentation>"#),
            ("ppt/_rels/presentation.xml.rels", rels(&[("rId1", "slide", "slides/slide1.xml")]).as_bytes()),
            ("ppt/slides/slide1.xml", slide.as_bytes()),
            ("ppt/slides/_rels/slide1.xml.rels", rels(&[("rId1", "image", "../media/good.emf"), ("rId2", "image", "../media/bad.emf")]).as_bytes()),
            ("ppt/media/good.emf", &good),
            ("ppt/media/bad.emf", &bad),
        ],
    );
    let slide = &value["slides"][0];
    assert_eq!(slide["shapes"][0]["image"]["part"], "ppt/media/good.emf", "{slide}");
    assert_eq!((&slide["shapes"][1]["mark"], slide["shapes"][1].get("image")), (&"picture".into(), None), "{slide}");
    assert!(slide["bg"].is_null(), "{slide}");

    // HWPX, with a WMF.
    let section = r#"<hs:sec xmlns:hs="s" xmlns:hp="p" xmlns:hc="c"><hp:p><hp:run><hp:pic><hp:sz width="100" height="100"/><hc:img binaryItemIDRef="a"/></hp:pic><hp:pic><hp:sz width="100" height="100"/><hc:img binaryItemIDRef="b"/></hp:pic></hp:run></hp:p></hs:sec>"#;
    let hpf = br#"<opf:package xmlns:opf="o"><opf:manifest><opf:item id="a" href="BinData/a.wmf"/><opf:item id="b" href="BinData/b.emf"/></opf:manifest></opf:package>"#;
    let value = model(
        Kind::Hwpx,
        &[("Contents/content.hpf", hpf), ("Contents/section0.xml", section.as_bytes()), ("BinData/a.wmf", &wmf()), ("BinData/b.emf", &bad)],
    );
    let runs = &value["sections"][0]["blocks"][0]["runs"];
    assert_eq!((&runs[0]["k"], &runs[0]["part"]), (&"img".into(), &"BinData/a.wmf".into()), "{runs}");
    assert_eq!((&runs[1]["k"], &runs[1]["label"], runs[1].get("part")), (&"mark".into(), &"picture".into(), None), "{runs}");

    // The picture comes out as SVG, the other not at all.
    let parts: [(&str, &[u8]); 2] = [("word/media/a.emf", &good), ("word/media/b.emf", &bad)];
    let (kind, bytes) = office::media(zip_of(&parts), "word/media/a.emf").unwrap();
    assert_eq!(kind, "image/svg+xml");
    clean(std::str::from_utf8(&bytes).unwrap());
    assert!(office::media(zip_of(&parts), "word/media/b.emf").is_err());
}

/// Records of any kind with any contents, after a sound header.
fn any_records() -> impl Strategy<Value = Vec<u8>> {
    let kind = prop_oneof![1u32..125, any::<u32>()];
    let value = prop_oneof![-4i32..200, any::<i32>()];
    proptest::collection::vec((kind, proptest::collection::vec(value, 0..30)), 0..30)
        .prop_map(|records| whole(&records.into_iter().map(|(k, v)| record(k, &words(&v))).collect::<Vec<_>>()))
}

fn damaged(sound: Vec<u8>) -> impl Strategy<Value = Vec<u8>> {
    let len = sound.len();
    (proptest::collection::vec((0..len, any::<u8>()), 1..12), 0..=len).prop_map(move |(changes, keep)| {
        let mut bytes = sound.clone();
        changes.into_iter().for_each(|(at, v)| bytes[at] = v);
        bytes.truncate(if keep < len / 2 { len } else { keep });
        bytes
    })
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 1500, failure_persistence: None, ..ProptestConfig::default() })]

    #[test]
    fn no_bytes_panic_or_make_unsound_svg(bytes in prop_oneof![
        any_records(),
        proptest::collection::vec(any::<u8>(), 0..400),
        damaged(plus_image()),
        damaged(wmf()),
        damaged(glyph("Calibri", 859)),
    ]) {
        if let Some(svg) = metafile::to_svg(&bytes) {
            clean(&svg);
        }
    }
}
