//! Small office files that ask for much: what they may take of the memory and the time, counted
//! by an allocator that keeps the most a thread held at once.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::io::{Cursor, Write};
use std::time::{Duration, Instant};

use labdeck::office::{self, Kind, Limits, Opened, Refused, Stop};
use zip::write::SimpleFileOptions;

struct Counting;

thread_local! {
    static HELD: Cell<isize> = const { Cell::new(0) };
    static PEAK: Cell<isize> = const { Cell::new(0) };
}

fn count(bytes: isize) {
    let _ = HELD.try_with(|held| {
        held.set(held.get() + bytes);
        let _ = PEAK.try_with(|peak| peak.set(peak.get().max(held.get())));
    });
}

// SAFETY: every call goes to the system's allocator as it came.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count(layout.size() as isize);
        System.alloc(layout)
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        count(-(layout.size() as isize));
        System.dealloc(ptr, layout)
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        count(size as isize - layout.size() as isize);
        System.realloc(ptr, layout, size)
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

const MB: usize = 1 << 20;

type Parts = Vec<(String, String)>;

fn zip_of(parts: &Parts) -> std::fs::File {
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, text) in parts {
        writer.start_file(name.as_str(), SimpleFileOptions::default()).unwrap();
        writer.write_all(text.as_bytes()).unwrap();
    }
    let bytes = writer.finish().unwrap().into_inner();
    assert!(bytes.len() < 4 * MB, "the bombs are small files");
    let mut file = tempfile::tempfile().unwrap();
    file.write_all(&bytes).unwrap();
    file
}

struct Got {
    opened: Result<Opened, Refused>,
    peak: usize,
    took: Duration,
}

impl Got {
    /// The answer of a document, or what a workbook tells of itself.
    fn value(&self) -> serde_json::Value {
        match self.opened.as_ref().unwrap() {
            Opened::Model(value) => value.clone(),
            Opened::Book(book) => book.meta().clone(),
        }
    }
}

fn read(kind: Kind, parts: &Parts, limits: &Limits) -> Got {
    let file = zip_of(parts);
    let before = HELD.get();
    PEAK.set(before);
    let start = Instant::now();
    let opened = office::open_with(file, kind, limits, Stop::default());
    Got { opened, peak: (PEAK.get() - before) as usize, took: start.elapsed() }
}

fn parts(list: &[(&str, &str)]) -> Parts {
    list.iter().map(|(n, t)| (n.to_string(), t.to_string())).collect()
}

fn rels(list: &[(&str, &str, &str)]) -> String {
    let list: String = list.iter().map(|(id, kind, target)| format!(r#"<Relationship Id="{id}" Type="x/{kind}" Target="{target}"/>"#)).collect();
    format!("<Relationships>{list}</Relationships>")
}

const W: &str = r#"xmlns:w="w" xmlns:r="r""#;
const P: &str = r#"xmlns:p="p" xmlns:a="a" xmlns:r="r" xmlns:c="c""#;

fn docx(body: &str, more: &[(&str, &str)]) -> Parts {
    let mut all = parts(&[("word/document.xml", &format!("<w:document {W}><w:body>{body}</w:body></w:document>"))]);
    all.extend(parts(more));
    all
}

fn hwpx(run: &str) -> Parts {
    parts(&[("Contents/section0.xml", &sec(run))])
}

fn sec(run: &str) -> String {
    format!(r#"<hs:sec xmlns:hs="s" xmlns:hp="p"><hp:p><hp:run>{run}</hp:run></hp:p></hs:sec>"#)
}

/// A presentation that shows one slide `times` over.
fn pptx(times: usize, shapes: &str, slide_rels: &[(&str, &str, &str)], more: &[(&str, &str)]) -> Parts {
    let mut all = parts(&[
        ("ppt/presentation.xml", &format!("<p:presentation {P}><p:sldIdLst>{}</p:sldIdLst></p:presentation>", r#"<p:sldId r:id="s"/>"#.repeat(times))),
        ("ppt/_rels/presentation.xml.rels", &rels(&[("s", "slide", "slides/s.xml")])),
        ("ppt/slides/s.xml", &format!("<p:sld {P}><p:cSld><p:spTree>{shapes}</p:spTree></p:cSld></p:sld>")),
        ("ppt/slides/_rels/s.xml.rels", &rels(slide_rels)),
    ]);
    all.retain(|(name, _)| !more.iter().any(|(n, _)| n == name));
    all.extend(parts(more));
    all
}

const PLACE: &str = r#"<a:xfrm><a:off x="0" y="0"/><a:ext cx="9525" cy="9525"/></a:xfrm>"#;

fn sp(geometry: &str, text: &str) -> String {
    format!("<p:sp><p:spPr>{PLACE}{geometry}</p:spPr><p:txBody>{text}</p:txBody></p:sp>")
}

fn frame(uri: &str, data: &str) -> String {
    format!(r#"<p:graphicFrame><p:xfrm><a:off x="0" y="0"/><a:ext cx="1" cy="1"/></p:xfrm><a:graphic><a:graphicData uri="{uri}">{data}</a:graphicData></a:graphic></p:graphicFrame>"#)
}

fn xlsx(sheets: usize, sheet: &str, more: &[(&str, &str)]) -> Parts {
    let mut all = parts(&[
        ("xl/workbook.xml", &format!(r#"<workbook xmlns:r="r"><sheets>{}</sheets></workbook>"#, r#"<sheet name="s" r:id="a"/>"#.repeat(sheets))),
        ("xl/_rels/workbook.xml.rels", &rels(&[("a", "worksheet", "s.xml")])),
        ("xl/s.xml", &format!(r#"<worksheet xmlns:r="r">{sheet}</worksheet>"#)),
    ]);
    all.extend(parts(more));
    all
}

fn chart(series: usize, points: usize) -> String {
    let points: String = (0..points).map(|i| format!(r#"<c:pt idx="{i}"><c:v>1</c:v></c:pt>"#)).collect();
    let series = format!("<c:ser><c:val><c:numLit>{points}</c:numLit></c:val></c:ser>").repeat(series);
    format!("<c:chartSpace {P}><c:chart><c:plotArea><c:barChart>{series}</c:barChart></c:plotArea></c:chart></c:chartSpace>")
}

#[test]
fn whatever_an_answer_is_made_of_is_charged_to_its_budget() {
    let section = |h: &str| format!(r#"<w:p><w:pPr><w:sectPr><w:headerReference w:type="default" r:id="{h}"/></w:sectPr></w:pPr></w:p>"#);
    let two_headers = rels(&[("a", "header", "a.xml"), ("b", "header", "b.xml")]);
    let header = |run: &str| format!("<w:hdr {W}><w:p><w:r>{run}</w:r></w:p></w:hdr>");
    let long = "n".repeat(1900);
    let picture = format!("{long}.png");
    let nines = "9".repeat(300);
    let point = format!(r#"<a:pt x="{nines}" y="{nines}"/>"#);
    let notes = format!(
        r#"<p:notes {P}><p:cSld><p:spTree><p:sp><p:nvSpPr><p:nvPr><p:ph type="body"/></p:nvPr></p:nvSpPr><p:txBody><a:p><a:r><a:t>{}</a:t></a:r></a:p></p:txBody></p:sp></p:spTree></p:cSld></p:notes>"#,
        "n".repeat(200_000)
    );
    let drawn = format!(r#"<x xmlns:c="c">{}</x>"#, "<a><c:chart/></a>".repeat(500));
    let bombs: Vec<(&str, Kind, Parts)> = vec![
        (
            "pieces of a run, in the header of each section",
            Kind::Docx,
            docx(
                &format!("{}{}", section("a"), section("b")).repeat(45),
                &[("word/_rels/document.xml.rels", &two_headers), ("word/a.xml", &header(&"<w:t/>".repeat(2000))), ("word/b.xml", &header(&"<w:tab/>".repeat(2000)))],
            ),
        ),
        ("empty tables", Kind::Docx, docx(&"<w:tbl/>".repeat(20_000), &[])),
        ("empty cells", Kind::Docx, docx(&format!("<w:tbl><w:tr>{}</w:tr></w:tbl>", "<w:tc/>".repeat(20_000)), &[])),
        ("foreign parts", Kind::Docx, docx(&"<w:altChunk/>".repeat(20_000), &[])),
        ("page breaks", Kind::Docx, docx(&format!("<w:p><w:r>{}</w:r></w:p>", r#"<w:t>a</w:t><w:br w:type="page"/>"#.repeat(5000)), &[])),
        ("equations", Kind::Docx, docx(&format!("<w:p>{}</w:p>", "<w:oMath/>".repeat(20_000)), &[])),
        (
            "the long name of a picture",
            Kind::Docx,
            docx(
                &format!("<w:p><w:r>{}</w:r></w:p>", r#"<w:drawing><w:blip r:embed="p"/></w:drawing>"#.repeat(8000)),
                &[("word/_rels/document.xml.rels", &rels(&[("p", "image", &picture)]))],
            ),
        ),
        ("line breaks", Kind::Pptx, pptx(100, &sp("", &format!("<a:p>{}</a:p>", "<a:br/>".repeat(1000))), &[], &[])),
        ("equations on slides", Kind::Pptx, pptx(100, &sp("", &format!("<a:p>{}</a:p>", "<a:m/>".repeat(1000))), &[], &[])),
        ("empty paragraphs", Kind::Pptx, pptx(100, &sp("", &"<a:p/>".repeat(500)), &[], &[])),
        ("notes", Kind::Pptx, pptx(400, "", &[("n", "notesSlide", "../n.xml")], &[("ppt/n.xml", &notes)])),
        (
            "the steps of a path",
            Kind::Pptx,
            pptx(40, &sp(&format!("<a:custGeom><a:pathLst><a:path>{}</a:path></a:pathLst></a:custGeom>", format!("<a:cubicBezTo>{}</a:cubicBezTo>", point.repeat(3)).repeat(1000)), ""), &[], &[]),
        ),
        ("the name of a geometry", Kind::Pptx, pptx(100, &sp(&format!(r#"<a:prstGeom prst="{long}"/>"#), "").repeat(200), &[], &[])),
        (
            "cells of a slide's table",
            Kind::Pptx,
            pptx(100, &frame("x", &format!("<a:tbl>{}</a:tbl>", format!("<a:tr>{}</a:tr>", "<a:tc/>".repeat(50)).repeat(20))), &[], &[]),
        ),
        ("a chart named many times", Kind::Pptx, pptx(1, &frame("x/chart", r#"<c:chart r:id="c"/>"#).repeat(300), &[("c", "chart", "../c.xml")], &[("ppt/c.xml", &chart(4, 500))])),
        ("tabs in Hangul text", Kind::Hwpx, hwpx(&format!("<hp:t>{}</hp:t>", "<hp:tab/>".repeat(40_000)))),
        ("cells in a Hangul table", Kind::Hwpx, hwpx(&format!("<hp:tbl><hp:tr>{}</hp:tr></hp:tbl>", "<hp:tc/>".repeat(20_000)))),
        (
            "the column widths of Hangul tables",
            Kind::Hwpx,
            hwpx(&r#"<hp:tbl><hp:tr><hp:tc><hp:cellAddr colAddr="200"/></hp:tc></hp:tr></hp:tbl>"#.repeat(4000)),
        ),
        ("row heights of many sheets", Kind::Xlsx, xlsx(100, &format!("<sheetData>{}</sheetData>", r#"<row ht="9" customHeight="1"/>"#.repeat(3000)), &[])),
        ("merges of many sheets", Kind::Xlsx, xlsx(100, &r#"<mergeCell ref="A1:B2"/>"#.repeat(3000), &[])),
        ("column widths of many sheets", Kind::Xlsx, xlsx(150, &r#"<col min="1" max="2" width="9"/>"#.repeat(2000), &[])),
        (
            "drawings of many sheets",
            Kind::Xlsx,
            xlsx(200, "", &[("xl/_rels/s.xml.rels", &rels(&[("d", "drawing", "d.xml")])), ("xl/d.xml", &drawn)]),
        ),
        (
            "cell styles",
            Kind::Xlsx,
            xlsx(1, "", &[("xl/styles.xml", &format!("<styleSheet><cellXfs>{}</cellXfs></styleSheet>", "<xf><alignment wrapText=\"1\"/></xf>".repeat(19_000)))]),
        ),
    ];
    let limits = Limits { output: MB, ..Limits::default() };
    let mut wrong = Vec::new();
    for (name, kind, parts) in &bombs {
        let got = read(*kind, parts, &limits);
        let value = got.value();
        let json = value.to_string().len();
        // Most of what is held is the tree of the part itself, some 20 MB for the longest.
        if value["truncated"] != true || json > MB || got.peak > 40 * MB {
            wrong.push(format!("{name}: said in part {}, {json} bytes of JSON, {} MB held", value["truncated"], got.peak / MB));
        }
    }
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}

#[test]
fn a_thousand_pages_of_text_are_shown_whole() {
    let run = format!(r#"<w:r><w:rPr><w:rFonts w:ascii="Calibri" w:eastAsia="Batang"/><w:sz w:val="22"/></w:rPr><w:t>{}</w:t></w:r>"#, "three or four words ".repeat(2));
    let body = format!("<w:p>{}</w:p>", run.repeat(4)).repeat(30_000);
    let got = read(Kind::Docx, &docx(&body, &[]), &Limits::default());
    let value = got.value();
    assert_eq!((value["sections"][0]["blocks"].as_array().unwrap().len(), &value["truncated"]), (30_000, &false.into()));
    assert!(got.peak < 600 * MB, "{} MB", got.peak / MB);
}

#[test]
fn an_answer_is_held_once() {
    let limits = Limits { output: 32 * MB, ..Limits::default() };
    let tabs = "<w:tab/>".repeat(1000);
    let section = r#"<w:p><w:pPr><w:sectPr><w:headerReference w:type="default" r:id="a"/></w:sectPr></w:pPr></w:p><w:p><w:pPr><w:sectPr><w:headerReference w:type="default" r:id="b"/></w:sectPr></w:pPr></w:p>"#;
    let headed = rels(&[("a", "header", "a.xml"), ("b", "header", "b.xml")]);
    let header = format!("<w:hdr {W}><w:p><w:r>{tabs}</w:r></w:p></w:hdr>");
    let sections: Parts = (0..90).map(|i| (format!("Contents/section{i}.xml"), sec(&format!("<hp:t>{}</hp:t>", "<hp:tab/>".repeat(700))))).collect();
    let bombs = [
        ("docx", Kind::Docx, docx(&section.repeat(45), &[("word/_rels/document.xml.rels", &headed), ("word/a.xml", &header), ("word/b.xml", &header)])),
        ("hwpx", Kind::Hwpx, sections),
        ("pptx", Kind::Pptx, pptx(100, &sp("", &format!("<a:p>{}</a:p>", "<a:br/>".repeat(1000))), &[], &[])),
        ("xlsx", Kind::Xlsx, xlsx(100, &r#"<mergeCell ref="A1:B2"/>"#.repeat(3000), &[])),
    ];
    for (name, kind, parts) in &bombs {
        let got = read(*kind, parts, &limits);
        assert_eq!(got.value()["truncated"], true, "{name}");
        // The tree of the longest, in 90 parts, takes 15 MB.
        assert!(got.peak < 44 * MB, "{name}: {} MB held for an answer of 32", got.peak / MB);
    }
}

#[test]
fn a_part_is_refused_while_it_is_read_when_the_memory_of_the_file_is_spent() {
    let limits = Limits { memory: 16 * MB, ..Limits::default() };
    let attributes: String = (0..60).map(|i| format!(r#" a{i}="""#)).collect();
    let shapes = [
        ("attributes", format!("<w:x{attributes}/>")),
        ("elements", "<w:x/>".to_string()),
        ("elements in elements", "<w:x><w:x><w:x/></w:x></w:x>".to_string()),
        ("texts", "<w:x>a</w:x>".to_string()),
        ("one attribute", r#"<w:x a="1"/>"#.to_string()),
    ];
    for (name, one) in &shapes {
        let text = one.repeat(3 * MB / one.len());
        let got = read(Kind::Docx, &docx(&text, &[]), &limits);
        assert_eq!(got.opened.err(), Some(Refused::TooLarge), "{name}");
        assert!(got.peak < 30 * MB, "{name}: {} MB held of the 16 there are, and 3 of text", got.peak / MB);
    }
    // Parts that each fit do not fit together.
    let third = format!("<w:x>{}</w:x>", format!("<w:x{attributes}/>").repeat(900));
    let alone = docx("", &[("word/styles.xml", &third)]);
    assert!(read(Kind::Docx, &alone, &limits).opened.is_ok());
    let all = docx("", &[("word/styles.xml", &third), ("word/numbering.xml", &third), ("word/footnotes.xml", &third)]);
    let got = read(Kind::Docx, &all, &limits);
    assert_eq!(got.opened.err(), Some(Refused::TooLarge));
    assert!(got.peak < 30 * MB, "{} MB", got.peak / MB);
}

#[test]
fn what_came_before_the_part_that_does_not_fit_is_shown() {
    let limits = Limits { memory: 8 * MB, ..Limits::default() };
    let fat = "<x/>".repeat(100_000);
    let text = |t: &str| sp("", &format!("<a:p><a:r><a:t>{t}</a:t></a:r></a:p>"));
    let slides = pptx(
        1,
        &text("first"),
        &[],
        &[
            ("ppt/presentation.xml", &format!(r#"<p:presentation {P}><p:sldIdLst><p:sldId r:id="s"/><p:sldId r:id="t"/></p:sldIdLst></p:presentation>"#)),
            ("ppt/_rels/presentation.xml.rels", &rels(&[("s", "slide", "slides/s.xml"), ("t", "slide", "slides/t.xml")])),
            ("ppt/slides/t.xml", &format!("<p:sld {P}>{fat}</p:sld>")),
        ],
    );
    let value = read(Kind::Pptx, &slides, &limits).value();
    assert_eq!((value["slides"].as_array().unwrap().len(), &value["truncated"]), (1, &true.into()));
    let sections = parts(&[("Contents/section0.xml", &sec("<hp:t>first</hp:t>")), ("Contents/section1.xml", &sec(&fat))]);
    let value = read(Kind::Hwpx, &sections, &limits).value();
    assert_eq!((value["sections"].as_array().unwrap().len(), &value["truncated"]), (1, &true.into()));
    let headed = docx(
        r#"<w:p><w:r><w:t>body</w:t></w:r></w:p><w:sectPr><w:headerReference w:type="default" r:id="h"/></w:sectPr>"#,
        &[("word/_rels/document.xml.rels", &rels(&[("h", "header", "h.xml")])), ("word/h.xml", &format!("<w:hdr {W}>{fat}</w:hdr>"))],
    );
    let value = read(Kind::Docx, &headed, &limits).value();
    assert_eq!((&value["sections"][0]["blocks"][0]["runs"][0]["text"], &value["truncated"]), (&"body".into(), &true.into()));
}

#[test]
fn a_list_is_not_searched_again_for_each_that_names_an_entry_of_it() {
    let many = 8000;
    let place = |i: usize| format!(r#"<p:sp><p:nvSpPr><p:nvPr><p:ph type="t{i}" idx="{i}"/></p:nvPr></p:nvSpPr><p:spPr/></p:sp>"#);
    let places = |from: usize| (from..from + many / 2).map(place).collect::<String>();
    let styles: String = (0..many).map(|i| format!(r#"<a:tblStyle styleId="{i}"/>"#)).collect();
    let junk = "<x/>".repeat(100_000);
    let chart = format!("<c:chartSpace {P}><c:chart>{junk}</c:chart></c:chartSpace>");
    let drawings: Vec<(String, &str, String)> = (0..many).map(|i| (format!("d{i}"), "diagramDrawing", format!("drawing{i}.xml"))).collect();
    let drawings: Vec<(&str, &str, &str)> = drawings.iter().map(|(a, b, c)| (a.as_str(), *b, c.as_str())).chain([("m", "diagramData", "data.xml")]).collect();
    let bombs: Vec<(&str, Kind, Parts)> = vec![
        (
            "notes that are not there",
            Kind::Docx,
            docx(
                &format!("<w:p>{}</w:p>", r#"<w:r><w:footnoteReference w:id="x"/></w:r>"#.repeat(3 * many)),
                &[("word/footnotes.xml", &format!("<w:footnotes {W}>{}</w:footnotes>", r#"<w:footnote w:id="1"/>"#.repeat(3 * many)))],
            ),
        ),
        (
            "a font of the theme with an endless name",
            Kind::Docx,
            docx(
                &format!("<w:p>{}</w:p>", r#"<w:r><w:rPr><w:rFonts w:asciiTheme="minor"/></w:rPr></w:r>"#.repeat(2000)),
                &[(
                    "word/theme/theme1.xml",
                    &format!(r#"<a:theme xmlns:a="a"><a:themeElements><a:fontScheme><a:minorFont><a:latin typeface="{}"/></a:minorFont></a:fontScheme></a:themeElements></a:theme>"#, "'".repeat(200_000)),
                )],
            ),
        ),
        (
            "placeholders of the layout",
            Kind::Pptx,
            pptx(1, &places(1_000_000), &[("l", "slideLayout", "../l.xml")], &[("ppt/l.xml", &format!("<p:sldLayout {P}><p:cSld><p:spTree>{}</p:spTree></p:cSld></p:sldLayout>", places(0)))]),
        ),
        (
            "table styles",
            Kind::Pptx,
            pptx(1, &frame("x", "<a:tbl><a:tblPr><a:tableStyleId>none</a:tableStyleId></a:tblPr></a:tbl>").repeat(many), &[], &[("ppt/tableStyles.xml", &format!("<a:tblStyleLst {P}>{styles}</a:tblStyleLst>"))]),
        ),
        (
            "the levels of the text styles",
            Kind::Pptx,
            pptx(
                1,
                &sp("", &"<a:p/>".repeat(20)).repeat(200),
                &[],
                &[("ppt/presentation.xml", &format!(r#"<p:presentation {P}><p:defaultTextStyle>{junk}</p:defaultTextStyle><p:sldIdLst><p:sldId r:id="s"/></p:sldIdLst></p:presentation>"#))],
            ),
        ),
        ("a chart with nothing in it", Kind::Pptx, pptx(1, &frame("x/chart", r#"<c:chart r:id="c"/>"#).repeat(3000), &[("c", "chart", "../c.xml")], &[("ppt/c.xml", &chart)])),
        ("the drawing of a diagram", Kind::Pptx, pptx(1, &frame("x/diagram", r#"<x r:dm="m"/><relIds r:dm="m"/>"#).repeat(many), &drawings, &[])),
        (
            "the font of each cell style",
            Kind::Xlsx,
            xlsx(1, "", &[("xl/styles.xml", &format!("<styleSheet><fonts><font>{junk}</font></fonts><cellXfs>{}</cellXfs></styleSheet>", "<xf/>".repeat(2000)))]),
        ),
        (
            "the drawing of each sheet",
            Kind::Xlsx,
            xlsx(200, "", &[("xl/_rels/s.xml.rels", &rels(&[("d", "drawing", "d.xml")])), ("xl/d.xml", &format!(r#"<x xmlns:c="c"><a>{}</a></x>"#, junk.repeat(5)))]),
        ),
    ];
    let mut slow = Vec::new();
    for (name, kind, parts) in &bombs {
        let got = read(*kind, parts, &Limits::default());
        // Each takes well under a second without optimisation, and took ten and more.
        if got.took > Duration::from_secs(5) || got.value()["truncated"] != false {
            slow.push(format!("{name}: {:.1} s", got.took.as_secs_f64()));
        }
    }
    assert!(slow.is_empty(), "\n{}", slow.join("\n"));
}

#[test]
fn a_reading_ends_when_its_time_is_up_or_nobody_waits() {
    let row = |r: usize| format!(r#"<row r="{r}">{}</row>"#, "<c><v>1</v></c>".repeat(10));
    let rows: String = (1..=20_000).map(row).collect();
    let paragraphs = "<w:p><w:r><w:t>text</w:t></w:r></w:p>".repeat(30_000);
    let honest = [(Kind::Xlsx, xlsx(1, &format!("<sheetData>{rows}</sheetData>"), &[])), (Kind::Docx, docx(&paragraphs, &[]))];
    for (kind, parts) in &honest {
        let whole = read(*kind, parts, &Limits::default());
        assert_eq!(whole.value()["truncated"], false);
        let short = read(*kind, parts, &Limits { time: Duration::ZERO, ..Limits::default() });
        assert!(short.opened.is_err() || short.value()["truncated"] == true);
        assert!(short.took < whole.took / 2, "{:?} of {:?}", short.took, whole.took);
        let stop = Stop::default();
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        let file = zip_of(parts);
        let start = Instant::now();
        let _ = office::open_with(file, *kind, &Limits::default(), stop);
        assert!(start.elapsed() < whole.took / 2, "{:?} of {:?}", start.elapsed(), whole.took);
    }
}

#[test]
fn each_section_file_of_a_hangul_document_is_read_once_under_its_own_name() {
    let one = |t: &str| sec(&format!("<hp:t>{t}</hp:t>"));
    let names = parts(&[("Contents/section1.xml", &one("a")), ("Contents/section01.xml", &one("b")), ("Contents/section0.xml", &one("c"))]);
    let value = read(Kind::Hwpx, &names, &Limits::default()).value();
    let texts: Vec<&str> = value["sections"].as_array().unwrap().iter().map(|s| s["blocks"][0]["runs"][0]["text"].as_str().unwrap()).collect();
    assert_eq!(texts, ["c", "b", "a"]);
}

#[test]
fn a_header_is_told_when_it_changes() {
    let section = |h: &str| format!(r#"<w:p><w:pPr><w:sectPr><w:headerReference w:type="default" r:id="{h}"/></w:sectPr></w:pPr></w:p>"#);
    let header = |t: &str| format!("<w:hdr {W}><w:p><w:r><w:t>{t}</w:t></w:r></w:p></w:hdr>");
    let body = [section("a"), section("a"), section("b"), section("a")].concat();
    let rels = rels(&[("a", "header", "a.xml"), ("b", "header", "b.xml")]);
    let value = read(Kind::Docx, &docx(&body, &[("word/_rels/document.xml.rels", &rels), ("word/a.xml", &header("A")), ("word/b.xml", &header("B"))]), &Limits::default()).value();
    let shown: Vec<Option<&str>> = value["sections"].as_array().unwrap().iter().map(|s| s["header"][0]["runs"][0]["text"].as_str()).collect();
    assert_eq!(shown, [Some("A"), None, Some("B"), Some("A"), None]);
}
