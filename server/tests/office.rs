//! What office files may and may not do to the server: limits, refusals, nothing outside the zip.

mod common;

use std::io::{Cursor, Write};

use labdeck::office::{self, Kind, Refused};
use zip::write::SimpleFileOptions;

fn zip_of(parts: &[(&str, &[u8])]) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in parts {
        writer.start_file(*name, SimpleFileOptions::default()).unwrap();
        writer.write_all(bytes).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

fn file_of(bytes: &[u8]) -> std::fs::File {
    let mut file = tempfile::tempfile().unwrap();
    file.write_all(bytes).unwrap();
    file
}

fn open(kind: Kind, bytes: &[u8]) -> Result<office::Opened, Refused> {
    office::open(file_of(bytes), kind)
}

fn doc(kind: Kind, parts: &[(&str, &[u8])]) -> serde_json::Value {
    match open(kind, &zip_of(parts)).unwrap() {
        office::Opened::Model(value) => value,
        office::Opened::Book(_) => panic!("a workbook"),
    }
}

fn book(parts: &[(&str, &[u8])]) -> office::xlsx::Book {
    match open(Kind::Xlsx, &zip_of(parts)).unwrap() {
        office::Opened::Book(book) => book,
        office::Opened::Model(_) => panic!("not a workbook"),
    }
}

const W: &str = r#"xmlns:w="w" xmlns:r="r" xmlns:a="a" xmlns:wp="wp""#;

fn docx_body(body: &str) -> Vec<u8> {
    format!("<?xml version=\"1.0\"?><w:document {W}><w:body>{body}</w:body></w:document>").into_bytes()
}

#[test]
fn a_zip_bomb_is_refused_by_the_bytes_it_gives() {
    let zeros = vec![b' '; (office::PART_MAX + 10) as usize];
    let bytes = zip_of(&[("word/document.xml", &zeros)]);
    assert!(bytes.len() < 1 << 20);
    assert_eq!(open(Kind::Docx, &bytes).err(), Some(Refused::TooLarge));
}

#[test]
fn too_many_entries_are_refused() {
    let names: Vec<String> = (0..office::ENTRIES_MAX + 1).map(|i| format!("e{i}")).collect();
    let parts: Vec<(&str, &[u8])> = names.iter().map(|n| (n.as_str(), &b""[..])).collect();
    assert_eq!(open(Kind::Docx, &zip_of(&parts)).err(), Some(Refused::TooLarge));
}

#[test]
fn a_doctype_and_its_entities_are_refused() {
    let xml = br#"<!DOCTYPE x [<!ENTITY a "aaaaaaaaaa"><!ENTITY b "&a;&a;&a;&a;">]><w:document xmlns:w="w"><w:body><w:p><w:r><w:t>&b;</w:t></w:r></w:p></w:body></w:document>"#;
    assert_eq!(open(Kind::Docx, &zip_of(&[("word/document.xml", xml)])).err(), Some(Refused::Broken));
}

#[test]
fn deep_nesting_is_refused() {
    let body = "<w:sdt>".repeat(5000) + &"</w:sdt>".repeat(5000);
    assert_eq!(open(Kind::Docx, &zip_of(&[("word/document.xml", &docx_body(&body))])).err(), Some(Refused::Broken));
}

#[test]
fn garbage_old_and_encrypted_files_each_say_which_they_are() {
    assert_eq!(open(Kind::Docx, b"not a zip at all").err(), Some(Refused::Broken));
    let zip = zip_of(&[("word/document.xml", &docx_body(""))]);
    assert_eq!(open(Kind::Docx, &zip[..zip.len() / 2]).err(), Some(Refused::Broken));
    let mut cfb = vec![0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];
    cfb.resize(2048, 0);
    assert_eq!(open(Kind::Xlsx, &cfb).err(), Some(Refused::OldFormat));
    let name: Vec<u8> = "EncryptedPackage".encode_utf16().flat_map(u16::to_le_bytes).collect();
    cfb[1024..1024 + name.len()].copy_from_slice(&name);
    assert_eq!(open(Kind::Xlsx, &cfb).err(), Some(Refused::Encrypted));
    let manifest = br#"<odf:manifest xmlns:odf="o"><odf:file-entry odf:full-path="Contents/section0.xml"><odf:encryption-data/></odf:file-entry></odf:manifest>"#;
    let hwpx = zip_of(&[("META-INF/manifest.xml", manifest), ("Contents/section0.xml", b"junk")]);
    assert_eq!(open(Kind::Hwpx, &hwpx).err(), Some(Refused::Encrypted));
}

#[test]
fn outside_links_and_pictures_are_never_named_as_loadable() {
    let rels = br#"<Relationships><Relationship Id="rId1" Type="x/image" Target="http://evil.example/a.png" TargetMode="External"/><Relationship Id="rId2" Type="x/hyperlink" Target="javascript:alert(1)" TargetMode="External"/><Relationship Id="rId3" Type="x/hyperlink" Target="file:///etc/passwd" TargetMode="External"/></Relationships>"#;
    let body = r#"<w:p><w:r><w:drawing><wp:inline><wp:extent cx="952500" cy="952500"/><a:graphic><a:graphicData><a:blip r:link="rId1" r:embed="rId1"/></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p><w:p><w:hyperlink r:id="rId2"><w:r><w:t>one</w:t></w:r></w:hyperlink><w:hyperlink r:id="rId3"><w:r><w:t>two</w:t></w:r></w:hyperlink></w:p>"#;
    let value = doc(Kind::Docx, &[("word/document.xml", &docx_body(body)), ("word/_rels/document.xml.rels", rels)]);
    let text = value.to_string();
    for bad in ["evil.example", "javascript:", "file:"] {
        assert!(!text.contains(bad), "{bad}: {text}");
    }
    assert!(text.contains("\"mark\""), "the linked picture is marked: {text}");
    assert!(text.contains("one") && text.contains("two"));
}

#[test]
fn only_pictures_come_out_as_media_so_macros_and_objects_never_do() {
    let png = b"\x89PNG\r\n\x1a\nrest";
    let parts: [(&str, &[u8]); 4] = [
        ("word/media/a.png", png),
        ("word/vbaProject.bin", b"\xD0\xCF\x11\xE0macro"),
        ("word/embeddings/o.bin", b"MZ program"),
        ("word/media/fake.png", b"<html><script>alert(1)</script>"),
    ];
    let bytes = zip_of(&parts);
    let (kind, got) = office::media(file_of(&bytes), "word/media/a.png").unwrap();
    assert_eq!((kind, got.as_slice()), ("image/png", &png[..]));
    for part in ["word/vbaProject.bin", "word/embeddings/o.bin", "word/media/fake.png", "../../etc/passwd", "nothing"] {
        assert!(office::media(file_of(&bytes), part).is_err(), "{part}");
    }
}

#[test]
fn docx_keeps_headings_lists_merges_footnotes_headers_and_the_page() {
    let styles = br#"<w:styles xmlns:w="w"><w:style w:type="paragraph" w:styleId="H1"><w:name w:val="heading 1"/><w:rPr><w:b/><w:sz w:val="32"/></w:rPr></w:style></w:styles>"#;
    let numbering = br#"<w:numbering xmlns:w="w"><w:abstractNum w:abstractNumId="0"><w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="decimal"/><w:lvlText w:val="%1."/></w:lvl></w:abstractNum><w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num></w:numbering>"#;
    let notes = br#"<w:footnotes xmlns:w="w"><w:footnote w:id="1"><w:p><w:r><w:t>the note</w:t></w:r></w:p></w:footnote></w:footnotes>"#;
    let header = br#"<w:hdr xmlns:w="w"><w:p><w:r><w:t>the header</w:t></w:r></w:p></w:hdr>"#;
    let rels = br#"<Relationships><Relationship Id="h" Type="x/header" Target="header1.xml"/></Relationships>"#;
    let item = |t: &str| format!(r#"<w:p><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr></w:pPr><w:r><w:t>{t}</w:t></w:r></w:p>"#);
    let cell = |props: &str, t: &str| format!("<w:tc><w:tcPr>{props}</w:tcPr><w:p><w:r><w:t>{t}</w:t></w:r></w:p></w:tc>");
    let body = format!(
        r#"<w:p><w:pPr><w:pStyle w:val="H1"/></w:pPr><w:r><w:t>Title</w:t></w:r><w:r><w:footnoteReference w:id="1"/></w:r></w:p>{}{}<w:tbl><w:tblGrid><w:gridCol w:w="1500"/><w:gridCol w:w="1500"/></w:tblGrid><w:tr>{}</w:tr><w:tr>{}{}</w:tr><w:tr>{}{}</w:tr></w:tbl><w:sectPr><w:headerReference w:type="default" r:id="h"/><w:pgSz w:w="12240" w:h="15840"/><w:pgMar w:left="1440" w:right="1440" w:top="1440" w:bottom="1440"/></w:sectPr>"#,
        item("first"),
        item("second"),
        cell(r#"<w:gridSpan w:val="2"/>"#, "wide"),
        cell(r#"<w:vMerge w:val="restart"/>"#, "tall"),
        cell("", "x"),
        cell("<w:vMerge/>", ""),
        cell("", "y"),
    );
    let value = doc(
        Kind::Docx,
        &[
            ("word/document.xml", &docx_body(&body)),
            ("word/styles.xml", styles),
            ("word/numbering.xml", numbering),
            ("word/footnotes.xml", notes),
            ("word/header1.xml", header),
            ("word/_rels/document.xml.rels", rels),
        ],
    );
    let section = &value["sections"][0];
    assert_eq!(section["page"]["width"], 816.0);
    assert_eq!(section["page"]["height"], 1056.0);
    let blocks = &section["blocks"];
    assert_eq!(blocks[0]["level"], 1);
    assert_eq!(blocks[0]["runs"][0]["text"], "Title");
    assert_eq!(blocks[0]["runs"][0]["b"], true);
    assert_eq!(blocks[0]["runs"][1]["k"], "note");
    assert_eq!(blocks[1]["list"], "1.");
    assert_eq!(blocks[2]["list"], "2.");
    let rows = &blocks[3]["rows"];
    assert_eq!(rows[0]["cells"][0]["colspan"], 2);
    assert_eq!(rows[1]["cells"][0]["rowspan"], 2);
    assert_eq!(rows[2]["cells"].as_array().unwrap().len(), 1);
    assert_eq!(value["notes"][0]["blocks"][0]["runs"][0]["text"], "the note");
    assert_eq!(section["header"][0]["runs"][0]["text"], "the header");
}

#[test]
fn hwpx_keeps_text_outline_tables_equations_and_the_page() {
    let head = r##"<hh:head xmlns:hh="h"><hh:refList><hh:charProperties><hh:charPr id="0" height="1000" textColor="#000000"/><hh:charPr id="1" height="1600" textColor="#FF0000"><hh:bold/></hh:charPr></hh:charProperties><hh:paraProperties><hh:paraPr id="0"><hh:align horizontal="JUSTIFY"/></hh:paraPr><hh:paraPr id="1"><hh:align horizontal="CENTER"/><hh:heading type="OUTLINE" idRef="0" level="0"/></hh:paraPr></hh:paraProperties></hh:refList></hh:head>"##;
    let section = r#"<hs:sec xmlns:hs="s" xmlns:hp="p">
<hp:p paraPrIDRef="1"><hp:run charPrIDRef="1"><hp:secPr><hp:pagePr width="59528" height="84189"><hp:margin left="8504" right="8504" top="5668" bottom="4252" header="4252" footer="4252"/></hp:pagePr></hp:secPr><hp:t>제목</hp:t></hp:run></hp:p>
<hp:p paraPrIDRef="0"><hp:run charPrIDRef="0"><hp:t>가<hp:tab/>나</hp:t><hp:equation><hp:script>x over {y}</hp:script></hp:equation><hp:ctrl><hp:footNote><hp:subList><hp:p><hp:run><hp:t>각주</hp:t></hp:run></hp:p></hp:subList></hp:footNote></hp:ctrl></hp:run></hp:p>
<hp:p><hp:run charPrIDRef="0"><hp:tbl><hp:tr><hp:tc><hp:subList><hp:p><hp:run><hp:t>칸</hp:t></hp:run></hp:p></hp:subList><hp:cellAddr colAddr="0" rowAddr="0"/><hp:cellSpan colSpan="2" rowSpan="1"/><hp:cellSz width="15000" height="1000"/></hp:tc></hp:tr></hp:tbl></hp:run></hp:p>
</hs:sec>"#;
    let value = doc(Kind::Hwpx, &[("Contents/header.xml", head.as_bytes()), ("Contents/section0.xml", section.as_bytes())]);
    let page = &value["sections"][0]["page"];
    assert_eq!(page["width"], 793.71);
    let blocks = &value["sections"][0]["blocks"];
    assert_eq!(blocks[0]["level"], 1);
    assert_eq!(blocks[0]["align"], "center");
    assert_eq!(blocks[0]["runs"][0]["text"], "제목");
    assert_eq!(blocks[0]["runs"][0]["color"], "#ff0000");
    let runs = blocks[1]["runs"].as_array().unwrap();
    assert!(runs.iter().any(|r| r["k"] == "eq" && r["text"] == "x over {y}"), "{runs:?}");
    assert!(runs.iter().any(|r| r["k"] == "note"));
    assert_eq!(value["notes"][0]["blocks"][0]["runs"][0]["text"], "각주");
    let table = blocks.as_array().unwrap().iter().find(|b| b["t"] == "table").expect("a table");
    assert_eq!(table["rows"][0]["cells"][0]["colspan"], 2);
}

const P: &str = r#"xmlns:p="p" xmlns:a="a" xmlns:r="r" xmlns:c="c""#;

#[test]
fn pptx_draws_slides_in_order_with_theme_placeholders_notes_and_charts() {
    let pres = format!(r#"<p:presentation {P}><p:sldIdLst><p:sldId id="256" r:id="s2"/><p:sldId id="257" r:id="s1"/></p:sldIdLst><p:sldSz cx="12192000" cy="6858000"/></p:presentation>"#);
    let pres_rels = br#"<Relationships><Relationship Id="s1" Type="x/slide" Target="slides/slide1.xml"/><Relationship Id="s2" Type="x/slide" Target="slides/slide2.xml"/><Relationship Id="m" Type="x/slideMaster" Target="slideMasters/m.xml"/></Relationships>"#;
    let theme = format!(r#"<a:theme {P}><a:themeElements><a:clrScheme name="x"><a:dk1><a:srgbClr val="000000"/></a:dk1><a:lt1><a:srgbClr val="FFFFFF"/></a:lt1><a:accent1><a:srgbClr val="4472C4"/></a:accent1></a:clrScheme><a:fontScheme name="x"><a:majorFont><a:latin typeface="Calibri Light"/></a:majorFont><a:minorFont><a:latin typeface="Calibri"/></a:minorFont></a:fontScheme></a:themeElements></a:theme>"#);
    let master = format!(r#"<p:sldMaster {P}><p:cSld><p:bg><p:bgPr><a:solidFill><a:schemeClr val="accent1"/></a:solidFill></p:bgPr></p:bg><p:spTree><p:sp><p:nvSpPr><p:nvPr><p:ph type="title"/></p:nvPr></p:nvSpPr><p:spPr><a:xfrm><a:off x="952500" y="952500"/><a:ext cx="9525000" cy="952500"/></a:xfrm></p:spPr></p:sp></p:spTree></p:cSld><p:clrMap bg1="lt1" tx1="dk1"/><p:txStyles><p:titleStyle><a:lvl1pPr><a:defRPr sz="4400"><a:latin typeface="+mj-lt"/></a:defRPr></a:lvl1pPr></p:titleStyle></p:txStyles></p:sldMaster>"#);
    let master_rels = br#"<Relationships><Relationship Id="t" Type="x/theme" Target="../theme/t.xml"/></Relationships>"#;
    let slide = |text: &str, extra: &str| format!(r#"<p:sld {P}><p:cSld><p:spTree><p:sp><p:nvSpPr><p:nvPr><p:ph type="title"/></p:nvPr></p:nvSpPr><p:spPr/><p:txBody><a:bodyPr/><a:p><a:r><a:rPr/><a:t>{text}</a:t></a:r></a:p></p:txBody></p:sp>{extra}</p:spTree></p:cSld></p:sld>"#);
    let chart_frame = r#"<p:graphicFrame><p:xfrm><a:off x="0" y="0"/><a:ext cx="952500" cy="952500"/></p:xfrm><a:graphic><a:graphicData uri="x/chart"><c:chart r:id="c1"/></a:graphicData></a:graphic></p:graphicFrame><p:graphicFrame><p:xfrm><a:off x="0" y="0"/><a:ext cx="952500" cy="952500"/></p:xfrm><a:graphic><a:graphicData uri="x/unknownThing"/></a:graphic></p:graphicFrame>"#;
    let s2_rels = br#"<Relationships><Relationship Id="c1" Type="x/chart" Target="../charts/c.xml"/><Relationship Id="n" Type="x/notesSlide" Target="../notesSlides/n.xml"/></Relationships>"#;
    let chart = format!(r#"<c:chartSpace {P}><c:chart><c:plotArea><c:barChart><c:barDir val="col"/><c:ser><c:tx><c:strRef><c:strCache><c:pt idx="0"><c:v>runs</c:v></c:pt></c:strCache></c:strRef></c:tx><c:cat><c:strRef><c:strCache><c:pt idx="0"><c:v>a</c:v></c:pt><c:pt idx="1"><c:v>b</c:v></c:pt></c:strCache></c:strRef></c:cat><c:val><c:numRef><c:numCache><c:ptCount val="2"/><c:pt idx="0"><c:v>1.5</c:v></c:pt><c:pt idx="1"><c:v>3</c:v></c:pt></c:numCache></c:numRef></c:val></c:ser></c:barChart></c:plotArea></c:chart></c:chartSpace>"#);
    let notes = format!(r#"<p:notes {P}><p:cSld><p:spTree><p:sp><p:nvSpPr><p:nvPr><p:ph type="body"/></p:nvPr></p:nvSpPr><p:txBody><a:p><a:r><a:t>say this</a:t></a:r></a:p></p:txBody></p:sp></p:spTree></p:cSld></p:notes>"#);
    let value = doc(
        Kind::Pptx,
        &[
            ("ppt/presentation.xml", pres.as_bytes()),
            ("ppt/_rels/presentation.xml.rels", pres_rels),
            ("ppt/theme/t.xml", theme.as_bytes()),
            ("ppt/slideMasters/m.xml", master.as_bytes()),
            ("ppt/slideMasters/_rels/m.xml.rels", master_rels),
            ("ppt/slideLayouts/l.xml", format!(r#"<p:sldLayout {P}><p:cSld><p:spTree/></p:cSld></p:sldLayout>"#).as_bytes()),
            ("ppt/slideLayouts/_rels/l.xml.rels", br#"<Relationships><Relationship Id="m" Type="x/slideMaster" Target="../slideMasters/m.xml"/></Relationships>"#),
            ("ppt/slides/slide1.xml", slide("second", "").as_bytes()),
            ("ppt/slides/_rels/slide1.xml.rels", br#"<Relationships><Relationship Id="l" Type="x/slideLayout" Target="../slideLayouts/l.xml"/></Relationships>"#),
            ("ppt/slides/slide2.xml", slide("first", chart_frame).as_bytes()),
            ("ppt/slides/_rels/slide2.xml.rels", std::str::from_utf8(s2_rels).unwrap().replace("</Relationships>", r#"<Relationship Id="l" Type="x/slideLayout" Target="../slideLayouts/l.xml"/></Relationships>"#).as_bytes()),
            ("ppt/charts/c.xml", chart.as_bytes()),
            ("ppt/notesSlides/n.xml", notes.as_bytes()),
        ],
    );
    assert_eq!(value["width"], 1280.0);
    assert_eq!(value["height"], 720.0);
    let first = &value["slides"][0];
    assert_eq!(first["bg"]["color"], "#4472c4");
    let title = &first["shapes"][0];
    assert_eq!((title["x"].as_f64(), title["y"].as_f64(), title["w"].as_f64()), (Some(100.0), Some(100.0), Some(1000.0)));
    let run = &title["text"]["paras"][0]["runs"][0];
    assert_eq!(run["text"], "first");
    assert_eq!(run["font"], "Calibri Light");
    assert!((run["size"].as_f64().unwrap() - 44.0).abs() < 0.01);
    assert_eq!(first["shapes"][1]["chart"]["type"], "bar");
    assert_eq!(first["shapes"][1]["chart"]["series"][0]["values"][1], 3.0);
    assert!(first["shapes"][2]["mark"].is_string(), "what is not drawn is marked: {first}");
    assert_eq!(first["notes"], "say this");
    assert_eq!(value["slides"][1]["shapes"][0]["text"]["paras"][0]["runs"][0]["text"], "second");
}

#[test]
fn xlsx_keeps_values_formats_styles_merges_widths_and_frozen_panes() {
    let workbook = br#"<workbook xmlns:r="r"><sheets><sheet name="One" sheetId="1" r:id="a"/><sheet name="Two" sheetId="2" r:id="b"/></sheets></workbook>"#;
    let rels = br#"<Relationships><Relationship Id="a" Type="x/worksheet" Target="worksheets/s1.xml"/><Relationship Id="b" Type="x/worksheet" Target="/xl/worksheets/s2.xml"/></Relationships>"#;
    let shared = br#"<sst><si><t>hello</t></si><si><r><t>ri</t></r><r><t>ch</t></r><rPh><t>no</t></rPh></si></sst>"#;
    let styles = br#"<styleSheet><numFmts><numFmt numFmtId="164" formatCode="0.000"/></numFmts><fonts><font/><font><b/><color rgb="FFFF0000"/></font></fonts><fills><fill/><fill><patternFill patternType="solid"><fgColor rgb="FF00FF00"/></patternFill></fill></fills><borders><border/><border><bottom style="thin"/></border></borders><cellXfs><xf/><xf numFmtId="164" fontId="1" fillId="1" borderId="1"/><xf numFmtId="14"/></cellXfs></styleSheet>"#;
    let s1 = br#"<worksheet><sheetViews><sheetView><pane xSplit="1" ySplit="2" state="frozen"/></sheetView></sheetViews><cols><col min="2" max="3" width="20" customWidth="1"/></cols><sheetData><row r="1" ht="30" customHeight="1"><c r="A1" t="s"><v>0</v></c><c r="B1" t="s"><v>1</v></c></row><row r="3"><c r="A3" s="1"><v>1.5</v></c><c r="B3" s="2"><v>45000</v></c><c r="C3" t="b"><v>1</v></c><c r="D3" t="inlineStr"><is><t>in</t></is></c><c r="E3"><f>A3*2</f></c><c r="F3" t="e"><v>#DIV/0!</v></c></row></sheetData><mergeCells><mergeCell ref="A1:C2"/></mergeCells></worksheet>"#;
    let s2 = br#"<worksheet><sheetData/></worksheet>"#;
    let parts: [(&str, &[u8]); 6] = [
        ("xl/workbook.xml", workbook),
        ("xl/_rels/workbook.xml.rels", rels),
        ("xl/sharedStrings.xml", shared),
        ("xl/styles.xml", styles),
        ("xl/worksheets/s1.xml", s1),
        ("xl/worksheets/s2.xml", s2),
    ];
    let book = book(&parts);
    let meta = book.meta();
    assert_eq!(meta["sheets"][1]["name"], "Two");
    let sheet = &meta["sheets"][0];
    assert_eq!((sheet["rows"].as_u64(), sheet["cols"].as_u64()), (Some(3), Some(6)));
    assert_eq!(sheet["merges"][0], serde_json::json!([0, 0, 1, 2]));
    assert_eq!(sheet["frozen"], serde_json::json!([2, 1]));
    assert_eq!(sheet["widths"][0], serde_json::json!([1, 2, 145.0]));
    assert_eq!(sheet["heights"][0], serde_json::json!([0, 40.0]));
    assert_eq!(meta["styles"][1]["fmt"], "0.000");
    assert_eq!(meta["styles"][1]["color"], "#ff0000");
    assert_eq!(meta["styles"][1]["bg"], "#00ff00");
    assert_eq!(meta["styles"][1]["bottom"][0], 1);
    assert_eq!(meta["styles"][2]["fmt"], "yyyy-mm-dd");
    let rows = book.rows(0, 0, 10).rows;
    assert_eq!(rows[0], serde_json::json!([0, [[0, 0, "s", "hello"], [1, 0, "s", "rich"]]]));
    assert_eq!(
        rows[1],
        serde_json::json!([2, [[0, 1, "n", 1.5], [1, 2, "n", 45000.0], [2, 0, "b", true], [3, 0, "s", "in"], [4, 0, "f", "=A3*2"], [5, 0, "e", "#DIV/0!"]]])
    );
    assert_eq!(book.rows(0, 1, 1).rows.as_array().unwrap().len(), 0, "rows are asked by their place in the sheet");
}

#[test]
fn a_cell_far_past_the_sheet_is_not_allocated() {
    let parts: [(&str, &[u8]); 3] = [
        ("xl/workbook.xml", br#"<workbook xmlns:r="r"><sheets><sheet name="s" r:id="a"/></sheets></workbook>"#),
        ("xl/_rels/workbook.xml.rels", br#"<Relationships><Relationship Id="a" Type="x/worksheet" Target="s.xml"/></Relationships>"#),
        ("xl/s.xml", br#"<worksheet><sheetData><row r="4000000000"><c r="ZZZZZZZZ1"><v>1</v></c></row><row r="1048576"><c r="XFD1048576"><v>1</v></c></row></sheetData><mergeCells><mergeCell ref="A1:XFD1048576"/></mergeCells></worksheet>"#),
    ];
    let book = book(&parts);
    let meta = book.meta();
    assert_eq!(meta["sheets"][0]["rows"], 1048576);
}

#[test]
fn rows_that_do_not_fit_in_one_answer_are_asked_for_again_and_none_is_lost() {
    let sheet = |rows: &str| -> office::xlsx::Book {
        let sheet = format!("<worksheet><sheetData>{rows}</sheetData></worksheet>");
        book(&[
            ("xl/workbook.xml", br#"<workbook xmlns:r="r"><sheets><sheet name="s" r:id="a"/></sheets></workbook>"#),
            ("xl/_rels/workbook.xml.rels", br#"<Relationships><Relationship Id="a" Type="x/worksheet" Target="s.xml"/></Relationships>"#),
            ("xl/sharedStrings.xml", format!("<sst><si><t>{}</t></si></sst>", "가".repeat(9000)).as_bytes()),
            ("xl/s.xml", sheet.as_bytes()),
        ])
    };
    let all = |book: &office::xlsx::Book| {
        let (mut from, mut got, mut asked) = (0, Vec::new(), 0);
        loop {
            let answer = book.rows(0, from, 200 - from);
            assert!(serde_json::to_vec(&answer).unwrap().len() < 4 << 20);
            asked += 1;
            got.extend(answer.rows.as_array().unwrap().iter().map(|r| (r[0].as_u64().unwrap(), r[1].as_array().unwrap().len())));
            let Some(next) = answer.next else { return (got, asked, answer.cut) };
            assert!(next > from, "each answer has a row at the least");
            from = next;
        }
    };
    // 400 columns: 100 rows fill an answer.
    let wide = sheet(&format!("<row>{}</row>", "<c><v>1</v></c>".repeat(400)).repeat(200));
    assert_eq!(all(&wide), ((0..200).map(|r| (r, 400)).collect(), 2, false));
    // 27 KB in every cell: two megabytes are 77 of them.
    let long = sheet(&format!("<row>{}</row>", r#"<c t="s"><v>0</v></c>"#.repeat(10)).repeat(200));
    let (got, asked, cut) = all(&long);
    assert_eq!((got, cut), ((0..200).map(|r| (r, 10)).collect(), false));
    assert!(asked > 20, "{asked}");
    // A row past the limit by itself still comes, each text cut to its share and said so.
    let row = sheet(&format!("<row>{}</row>", r#"<c t="s"><v>0</v></c>"#.repeat(16_384)).repeat(2));
    let answer = row.rows(0, 0, 200);
    assert_eq!((answer.next, answer.cut, answer.rows[0][1].as_array().unwrap().len()), (Some(1), true, 16_384));
    assert_eq!(answer.rows[0][1][5][3], format!("{}…", "가".repeat(42)));
    // Cells past the last column of a row are written twice over: the last one stays.
    let twice = sheet(&format!("<row>{}</row>", r#"<c r="A1"><v>1</v></c><c r="A1"><v>2</v></c>"#.repeat(50_000)));
    assert_eq!(twice.rows(0, 0, 1).rows, serde_json::json!([[0, [[0, 0, "n", 2.0]]]]));
}

#[tokio::test]
async fn the_routes_want_a_signed_in_device_and_say_why_a_file_is_not_shown() {
    let app = common::spawn_app().await;
    let client = app.login().await;
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("d.docx");
    let png = b"\x89PNG\r\n\x1a\nrest";
    std::fs::write(&path, zip_of(&[("word/document.xml", &docx_body("<w:p><w:r><w:t>hi</w:t></w:r></w:p>")), ("word/media/a.png", png)])).unwrap();
    let address = |route: &str, path: &std::path::Path| app.url(&format!("/api/files/office{route}?path={}", path.to_str().unwrap()));
    let outsider = common::client();
    for route in ["", "/rows", "/media"] {
        let got = outsider.get(address(route, &path)).send().await.unwrap();
        assert_eq!(got.status(), 401, "{route}");
    }
    let got: serde_json::Value = client.get(address("", &path)).send().await.unwrap().json().await.unwrap();
    assert_eq!(got["sections"][0]["blocks"][0]["runs"][0]["text"], "hi");
    assert!(got["stamp"].is_string());

    let media = client.get(format!("{}&part=word/media/a.png", address("/media", &path))).send().await.unwrap();
    assert_eq!(media.status(), 200);
    assert_eq!(media.headers()["content-type"], "image/png");
    assert!(media.headers()["content-security-policy"].to_str().unwrap().contains("sandbox"));

    let book = folder.path().join("b.xlsx");
    std::fs::write(
        &book,
        zip_of(&[
            ("xl/workbook.xml", br#"<workbook xmlns:r="r"><sheets><sheet name="s" r:id="a"/></sheets></workbook>"#),
            ("xl/_rels/workbook.xml.rels", br#"<Relationships><Relationship Id="a" Type="x/worksheet" Target="s.xml"/></Relationships>"#),
            ("xl/s.xml", br#"<worksheet><sheetData><row r="5"><c r="B5"><v>7</v></c></row></sheetData></worksheet>"#),
        ]),
    )
    .unwrap();
    let meta: serde_json::Value = client.get(address("", &book)).send().await.unwrap().json().await.unwrap();
    assert_eq!(meta["sheets"][0]["rows"], 5);
    let rows: serde_json::Value = client.get(format!("{}&sheet=0&from=0&count=100", address("/rows", &book))).send().await.unwrap().json().await.unwrap();
    assert_eq!(rows["rows"], serde_json::json!([[4, [[1, 0, "n", 7.0]]]]));

    assert_eq!(rows["stamp"], meta["stamp"]);
    let asked = |stamp: &serde_json::Value| format!("{}&sheet=0&from=0&count=100&v={}", address("/rows", &book), stamp.as_str().unwrap());
    assert_eq!(client.get(asked(&meta["stamp"])).send().await.unwrap().status(), 200);
    // Saved while it is open: rows of the new file do not go under the sheets of the old one.
    std::fs::File::options().append(true).open(&book).unwrap().set_modified(std::time::SystemTime::now() + std::time::Duration::from_secs(9)).unwrap();
    let got = client.get(asked(&meta["stamp"])).send().await.unwrap();
    assert_eq!(got.status(), 409);
    assert_eq!(got.json::<serde_json::Value>().await.unwrap()["error"], "changed");

    let old = folder.path().join("o.docx");
    std::fs::write(&old, [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1, 0, 0]).unwrap();
    let got = client.get(address("", &old)).send().await.unwrap();
    assert_eq!(got.status(), 422);
    assert_eq!(got.json::<serde_json::Value>().await.unwrap()["error"], "old_format");
    let other = folder.path().join("x.txt");
    std::fs::write(&other, "x").unwrap();
    assert_eq!(client.get(address("", &other)).send().await.unwrap().status(), 400);
}

#[test]
fn bullets_drawn_in_a_symbol_font_keep_their_shape() {
    use office::bullet;
    assert_eq!(bullet("§", Some("Wingdings")), "▪");
    assert_eq!(bullet("\u{f0d8}", Some("Wingdings")), "➢");
    assert_eq!(bullet("\u{f0b7}", Some("Symbol")), "•");
    assert_eq!(bullet("\u{f123}", None), "•");
    assert_eq!(bullet("§", Some("Arial")), "§");
    assert_eq!(bullet("–", None), "–");
}

#[test]
fn embedded_objects_are_marked_in_their_place_and_never_named() {
    let rels = br#"<Relationships><Relationship Id="o" Type="x/oleObject" Target="embeddings/o.bin"/></Relationships>"#;
    let body = r#"<w:p><w:r><w:object><o:OLEObject xmlns:o="o" r:id="o"/></w:object></w:r></w:p>"#;
    let value = doc(Kind::Docx, &[("word/document.xml", &docx_body(body)), ("word/_rels/document.xml.rels", rels), ("word/embeddings/o.bin", b"MZ")]);
    let text = value.to_string();
    assert!(text.contains(r#""label":"object""#) && !text.contains("embeddings"), "{text}");

    let pres = format!(r#"<p:presentation {P}><p:sldIdLst><p:sldId id="256" r:id="s"/></p:sldIdLst><p:sldSz cx="12192000" cy="6858000"/></p:presentation>"#);
    let slide = format!(r#"<p:sld {P}><p:cSld><p:spTree><p:graphicFrame><p:xfrm><a:off x="0" y="0"/><a:ext cx="952500" cy="952500"/></p:xfrm><a:graphic><a:graphicData uri="x/ole"><p:oleObj r:id="o"/></a:graphicData></a:graphic></p:graphicFrame></p:spTree></p:cSld></p:sld>"#);
    let value = doc(
        Kind::Pptx,
        &[
            ("ppt/presentation.xml", pres.as_bytes()),
            ("ppt/_rels/presentation.xml.rels", br#"<Relationships><Relationship Id="s" Type="x/slide" Target="slides/s.xml"/></Relationships>"#),
            ("ppt/slides/s.xml", slide.as_bytes()),
            ("ppt/slides/_rels/s.xml.rels", br#"<Relationships><Relationship Id="o" Type="x/oleObject" Target="../embeddings/o.bin"/></Relationships>"#),
            ("ppt/embeddings/o.bin", b"MZ"),
        ],
    );
    let text = value.to_string();
    assert!(text.contains(r#""mark":"object""#) && !text.contains("embeddings"), "{text}");
}

#[test]
fn a_hangul_picture_is_drawn_from_the_file_or_marked() {
    let section = r#"<hs:sec xmlns:hs="s" xmlns:hp="p"><hp:p><hp:run><hp:pic><hp:sz width="7200" height="3600"/><hc:img xmlns:hc="c" binaryItemIDRef="image1"/></hp:pic><hp:pic><hc:img xmlns:hc="c" binaryItemIDRef="gone"/></hp:pic></hp:run></hp:p></hs:sec>"#;
    let hpf = br#"<opf:package xmlns:opf="o"><opf:manifest><opf:item id="image1" href="BinData/image1.png"/></opf:manifest></opf:package>"#;
    let value = doc(Kind::Hwpx, &[("Contents/content.hpf", hpf), ("Contents/section0.xml", section.as_bytes()), ("BinData/image1.png", b"\x89PNG\r\n\x1a\n")]);
    let runs = &value["sections"][0]["blocks"][0]["runs"];
    assert_eq!((&runs[0]["k"], &runs[0]["part"]), (&"img".into(), &"BinData/image1.png".into()), "{runs}");
    assert_eq!(runs[1]["label"], "picture");
}

/// Files cut short and with bytes turned over are refused or read, never a panic.
/// `OFFICE_SEEDS` may name a list of real files to damage as well.
#[test]
fn damaged_files_never_panic() {
    let mut seeds: Vec<(Kind, Vec<u8>)> = vec![
        (Kind::Docx, zip_of(&[("word/document.xml", &docx_body("<w:p><w:r><w:t>text</w:t></w:r></w:p><w:tbl><w:tr><w:tc><w:tcPr><w:gridSpan w:val=\"9\"/><w:vMerge/></w:tcPr></w:tc></w:tr></w:tbl>"))])),
    ];
    for path in std::env::var("OFFICE_SEEDS").ok().and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default().lines() {
        let Some(kind) = Kind::of(path.rsplit('.').next().unwrap()) else { continue };
        seeds.push((kind, std::fs::read(path).unwrap()));
    }
    let mut state = 0x9e37_79b9_u64;
    let mut random = move |below: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state % below.max(1) as u64) as usize
    };
    for (kind, seed) in &seeds {
        for round in 0..30 {
            let mut bytes = seed.clone();
            if round % 3 == 0 {
                bytes.truncate(random(bytes.len()));
            } else {
                for _ in 0..=random(8) {
                    let at = random(bytes.len());
                    bytes[at] ^= 1 << random(8);
                }
            }
            let _ = open(*kind, &bytes);
        }
        // Damage inside the XML too: the zip's own checks stop most of what is done above.
        let Ok(mut zip) = zip::ZipArchive::new(std::io::Cursor::new(seed)) else { continue };
        let mut parts = Vec::new();
        for i in 0..zip.len() {
            let mut file = zip.by_index(i).unwrap();
            let mut data = Vec::new();
            std::io::Read::read_to_end(&mut file, &mut data).unwrap();
            let name = file.name().unwrap().to_string();
            // Only a picture's first bytes matter here, and packing all of one again is slow.
            if !name.ends_with(".xml") && !name.ends_with(".rels") {
                data.truncate(16);
            }
            parts.push((name, data));
        }
        let xml: Vec<usize> = (0..parts.len()).filter(|&i| parts[i].0.ends_with(".xml")).collect();
        for _ in 0..30 {
            let mut damaged = parts.clone();
            let Some(&at) = xml.get(random(xml.len())) else { break };
            for _ in 0..=random(20) {
                let data = &mut damaged[at].1;
                if data.is_empty() {
                    break;
                }
                let i = random(data.len());
                // A number made huge or nothing, or a byte changed.
                if data[i].is_ascii_digit() {
                    data[i] = if random(2) == 0 { b'0' } else { b'9' };
                    for _ in 0..random(12) {
                        data.insert(i, b'9');
                    }
                } else if random(4) == 0 {
                    data[i] ^= 1 << random(7);
                }
            }
            let refs: Vec<(&str, &[u8])> = damaged.iter().map(|(n, d)| (n.as_str(), d.as_slice())).collect();
            if let Ok(office::Opened::Book(book)) = open(*kind, &zip_of(&refs)) {
                let _ = book.meta().to_string();
            }
        }
    }
}

#[test]
fn a_group_of_drawings_in_word_shows_every_text_box_and_picture_in_it() {
    let rels = br#"<Relationships><Relationship Id="p1" Type="x/image" Target="media/a.png"/><Relationship Id="p2" Type="x/image" Target="media/b.png"/></Relationships>"#;
    let boxed = |t: &str| format!("<v:shape><v:textbox><w:txbxContent><w:p><w:r><w:t>{t}</w:t></w:r></w:p></w:txbxContent></v:textbox></v:shape>");
    let picture = |id: &str| format!(r#"<v:shape><v:imagedata r:id="{id}"/></v:shape>"#);
    let shown = |inside: &str| {
        let body = format!(r#"<w:p><w:r><w:pict xmlns:v="v"><v:group>{inside}</v:group></w:pict></w:r></w:p>"#);
        doc(Kind::Docx, &[("word/document.xml", &docx_body(&body)), ("word/_rels/document.xml.rels", rels)])["sections"][0]["blocks"].to_string()
    };
    let text = shown(&format!("{}{}{}", picture("p1"), boxed("Figure 1"), boxed("Figure 2")));
    for part in ["media/a.png", "Figure 1", "Figure 2"] {
        assert!(text.contains(part), "{part}: {text}");
    }
    let text = shown(&format!("{}{}", picture("p1"), picture("p2")));
    assert!(text.contains("media/a.png") && text.contains("media/b.png"), "{text}");
}

#[test]
fn a_field_inside_the_instruction_of_another_is_not_shown() {
    let mark = |kind: &str| format!(r#"<w:r><w:fldChar w:fldCharType="{kind}"/></w:r>"#);
    let (begin, separate, end) = (mark("begin"), mark("separate"), mark("end"));
    let body = format!(
        "<w:p>{begin}<w:r><w:instrText>IF </w:instrText></w:r>{begin}<w:r><w:instrText>PAGE</w:instrText></w:r>{separate}<w:r><w:t>inner</w:t></w:r>{end}<w:r><w:instrText> = 1 a b</w:instrText></w:r>{separate}<w:r><w:t>result</w:t></w:r>{end}</w:p>"
    );
    let value = doc(Kind::Docx, &[("word/document.xml", &docx_body(&body))]);
    let text = value["sections"][0]["blocks"].to_string();
    assert!(text.contains("result") && !text.contains("inner"), "{text}");
}

#[test]
fn a_document_whose_main_part_has_another_name_opens() {
    let root = |target: &str| format!(r#"<Relationships><Relationship Id="r" Type="x/officeDocument" Target="{target}"/></Relationships>"#);
    let styles = br#"<w:styles xmlns:w="w"><w:style w:type="paragraph" w:styleId="H"><w:name w:val="heading 1"/></w:style></w:styles>"#;
    let value = doc(
        Kind::Docx,
        &[
            ("_rels/.rels", root("/word/document2.xml").as_bytes()),
            ("word/document2.xml", &docx_body(r#"<w:p><w:pPr><w:pStyle w:val="H"/></w:pPr><w:r><w:t>hi</w:t></w:r></w:p>"#)),
            ("word/_rels/document2.xml.rels", br#"<Relationships><Relationship Id="s" Type="x/styles" Target="styles2.xml"/></Relationships>"#),
            ("word/styles2.xml", styles),
        ],
    );
    let block = &value["sections"][0]["blocks"][0];
    assert_eq!((&block["runs"][0]["text"], &block["level"]), (&"hi".into(), &1.into()));
    let book = book(&[
        ("_rels/.rels", root("xl/workbook2.xml").as_bytes()),
        ("xl/workbook2.xml", br#"<workbook xmlns:r="r"><sheets><sheet name="s" r:id="a"/></sheets></workbook>"#),
        ("xl/_rels/workbook2.xml.rels", br#"<Relationships><Relationship Id="a" Type="x/worksheet" Target="s.xml"/></Relationships>"#),
        ("xl/s.xml", br#"<worksheet><sheetData><row r="1"><c r="A1"><v>7</v></c></row></sheetData></worksheet>"#),
    ]);
    assert_eq!(book.meta()["sheets"][0]["rows"], 1);
}

#[test]
fn hwpx_shows_captions_with_their_numbers_and_every_shape_of_a_group() {
    let caption = |side: &str, kind: &str, what: &str, n: u32, t: &str| {
        format!(r#"<hp:caption side="{side}"><hp:subList><hp:p><hp:run><hp:t>{what} </hp:t><hp:ctrl><hp:autoNum num="{n}" numType="{kind}"><hp:autoNumFormat type="DIGIT"/></hp:autoNum></hp:ctrl><hp:t> {t}</hp:t></hp:run></hp:p></hp:subList></hp:caption>"#)
    };
    let boxed = |t: &str| format!("<hp:rect><hp:drawText><hp:subList><hp:p><hp:run><hp:t>{t}</hp:t></hp:run></hp:p></hp:subList></hp:drawText></hp:rect>");
    let section = format!(
        r#"<hs:sec xmlns:hs="s" xmlns:hp="p"><hp:p><hp:run><hp:tbl>{}<hp:tr><hp:tc><hp:subList><hp:p><hp:run><hp:t>칸</hp:t></hp:run></hp:p></hp:subList></hp:tc></hp:tr></hp:tbl></hp:run></hp:p><hp:p><hp:run><hp:pic><hp:img binaryItemIDRef="i"/>{}</hp:pic></hp:run></hp:p><hp:p><hp:run><hp:container>{}{}<hp:pic><hp:img binaryItemIDRef="i"/></hp:pic></hp:container></hp:run></hp:p></hs:sec>"#,
        caption("TOP", "TABLE", "표", 3, "결과"),
        caption("BOTTOM", "PICTURE", "그림", 4, "구조"),
        boxed("하나"),
        boxed("둘"),
    );
    let manifest = r#"<opf:package xmlns:opf="o"><opf:manifest><opf:item id="i" href="BinData/a.png"/></opf:manifest></opf:package>"#;
    let value = doc(Kind::Hwpx, &[("Contents/section0.xml", section.as_bytes()), ("Contents/content.hpf", manifest.as_bytes()), ("BinData/a.png", b"\x89PNG\r\n\x1a\n")]);
    let blocks = value["sections"][0]["blocks"].as_array().unwrap();
    let texts: Vec<String> = blocks
        .iter()
        .map(|b| match b["runs"].as_array() {
            Some(runs) => runs.iter().map(|r| r["text"].as_str().or(r["part"].as_str()).unwrap_or("?")).collect(),
            None => b["t"].as_str().unwrap().to_string(),
        })
        .collect();
    assert_eq!(texts, ["표 3 결과", "table", "BinData/a.png", "그림 4 구조", "BinData/a.png", "하나", "둘"]);
}

fn one_slide(shapes: &str, more: &[(&str, &[u8])]) -> serde_json::Value {
    let pres = format!(r#"<p:presentation {P}><p:sldIdLst><p:sldId id="256" r:id="s"/></p:sldIdLst></p:presentation>"#);
    let slide = format!(r#"<p:sld {P}><p:cSld><p:spTree>{shapes}</p:spTree></p:cSld></p:sld>"#);
    let mut parts: Vec<(&str, &[u8])> = vec![
        ("ppt/presentation.xml", pres.as_bytes()),
        ("ppt/_rels/presentation.xml.rels", br#"<Relationships><Relationship Id="s" Type="x/slide" Target="slides/s.xml"/></Relationships>"#),
        ("ppt/slides/s.xml", slide.as_bytes()),
    ];
    parts.extend(more);
    doc(Kind::Pptx, &parts)["slides"][0].clone()
}

#[test]
fn a_numbered_list_under_the_next_item_of_a_slide_starts_again() {
    let item = |level: u32, kind: &str| format!(r#"<a:p><a:pPr lvl="{level}"><a:buAutoNum type="{kind}"/></a:pPr><a:r><a:t>x</a:t></a:r></a:p>"#);
    let paras: String = [(0, "arabicPeriod"), (1, "alphaLcPeriod"), (1, "alphaLcPeriod"), (0, "arabicPeriod"), (1, "alphaLcPeriod")].iter().map(|(l, k)| item(*l, k)).collect();
    let slide = one_slide(&format!(r#"<p:sp><p:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="9525" cy="9525"/></a:xfrm></p:spPr><p:txBody><a:bodyPr/>{paras}</p:txBody></p:sp>"#), &[]);
    let labels: Vec<&str> = slide["shapes"][0]["text"]["paras"].as_array().unwrap().iter().map(|p| p["bullet"]["text"].as_str().unwrap()).collect();
    assert_eq!(labels, ["1.", "a.", "b.", "2.", "a."]);
}

#[test]
fn characters_excel_writes_by_number_are_read_as_themselves() {
    let book = book(&[
        ("xl/workbook.xml", br#"<workbook xmlns:r="r"><sheets><sheet name="s" r:id="a"/></sheets></workbook>"#),
        ("xl/_rels/workbook.xml.rels", br#"<Relationships><Relationship Id="a" Type="x/worksheet" Target="s.xml"/></Relationships>"#),
        ("xl/sharedStrings.xml", b"<sst><si><t>one_x000D_\ntwo</t></si><si><t>a_x005F_x000D_b _x12 _xZZZZ_</t></si></sst>"),
        ("xl/s.xml", br#"<worksheet><sheetData><row r="1"><c r="A1" t="s"><v>0</v></c><c r="B1" t="s"><v>1</v></c><c r="C1" t="inlineStr"><is><t>x_x0009_y</t></is></c></row></sheetData></worksheet>"#),
    ]);
    let row = &book.rows(0, 0, 1).rows[0][1];
    assert_eq!((&row[0][3], &row[1][3], &row[2][3]), (&"one\ntwo".into(), &"a_x000D_b _x12 _xZZZZ_".into(), &"x\ty".into()));
}
