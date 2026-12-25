// Office files made by hand, small and complete enough for the file screen's viewers.

import { crc32, deflateRawSync } from "node:zlib";

/** A zip of the given entries. */
export function zip(parts: Record<string, string | Buffer>): Buffer {
  const files: Buffer[] = [];
  const directory: Buffer[] = [];
  let at = 0;
  for (const [name, body] of Object.entries(parts)) {
    const raw = Buffer.from(body);
    const packed = deflateRawSync(raw);
    const named = Buffer.from(name);
    const sizes = Buffer.alloc(12);
    sizes.writeUInt32LE(crc32(raw) >>> 0, 0);
    sizes.writeUInt32LE(packed.length, 4);
    sizes.writeUInt32LE(raw.length, 8);
    const local = Buffer.concat([Buffer.from([0x50, 0x4b, 3, 4, 20, 0, 0, 8, 8, 0, 0, 0, 0, 0]), sizes, Buffer.from([named.length, 0, 0, 0]), named, packed]);
    const entry = Buffer.alloc(46);
    entry.writeUInt32LE(0x02014b50, 0);
    entry.writeUInt16LE(20, 4);
    entry.writeUInt16LE(20, 6);
    entry.writeUInt16LE(0x800, 8);
    entry.writeUInt16LE(8, 10);
    sizes.copy(entry, 16);
    entry.writeUInt16LE(named.length, 28);
    entry.writeUInt32LE(at, 42);
    files.push(local);
    directory.push(Buffer.concat([entry, named]));
    at += local.length;
  }
  const listed = Buffer.concat(directory);
  const end = Buffer.alloc(22);
  end.writeUInt32LE(0x06054b50, 0);
  end.writeUInt16LE(directory.length, 8);
  end.writeUInt16LE(directory.length, 10);
  end.writeUInt32LE(listed.length, 12);
  end.writeUInt32LE(at, 16);
  return Buffer.concat([...files, listed, end]);
}

// A 16×10 picture of one blue.
const PNG = Buffer.from("iVBORw0KGgoAAAANSUhEUgAAABAAAAAKCAIAAAAy3EnLAAAAFElEQVR4nGPQK91GEmIY1TA0NQAAFRzXodhisdIAAAAASUVORK5CYII=", "base64");

const rel = (list: [string, string, string, boolean?][]) =>
  `<Relationships>${list.map(([id, type, target, out]) => `<Relationship Id="${id}" Type="http://x/${type}" Target="${target}"${out ? ' TargetMode="External"' : ""}/>`).join("")}</Relationships>`;

const W = 'xmlns:w="w" xmlns:r="r" xmlns:a="a" xmlns:wp="wp"';

export function docx(): Buffer {
  const p = (text: string, props = "", run = "") => `<w:p><w:pPr>${props}</w:pPr><w:r><w:rPr>${run}</w:rPr><w:t xml:space="preserve">${text}</w:t></w:r></w:p>`;
  const item = (text: string) => p(text, '<w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr>');
  const cell = (text: string, props = "") => `<w:tc><w:tcPr>${props}</w:tcPr>${p(text)}</w:tc>`;
  const picture = '<w:p><w:r><w:drawing><wp:inline><wp:extent cx="2857500" cy="952500"/><a:graphic><a:graphicData><a:blip r:embed="img"/></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>';
  const body = [
    p("분기 보고서", '<w:pStyle w:val="H1"/>'),
    `<w:p><w:r><w:t xml:space="preserve">This report has a footnote</w:t></w:r><w:r><w:rPr><w:vertAlign w:val="superscript"/></w:rPr><w:footnoteReference w:id="1"/></w:r><w:r><w:t xml:space="preserve"> and a </w:t></w:r><w:hyperlink r:id="web"><w:r><w:rPr><w:u w:val="single"/></w:rPr><w:t>link</w:t></w:r></w:hyperlink><w:r><w:t>.</w:t></w:r></w:p>`,
    p("Results", '<w:pStyle w:val="H2"/>'),
    item("Timing closed at 1.2 GHz"),
    item("전력은 예산 안에 들었습니다"),
    `<w:tbl><w:tblGrid><w:gridCol w:w="3000"/><w:gridCol w:w="3000"/><w:gridCol w:w="3000"/></w:tblGrid><w:tr>${cell("Block", '<w:shd w:fill="DDEBF7"/>')}${cell("Area", '<w:shd w:fill="DDEBF7"/>')}${cell("Power", '<w:shd w:fill="DDEBF7"/>')}</w:tr><w:tr>${cell("Core", '<w:vMerge w:val="restart"/>')}${cell("0.42 mm²")}${cell("31 mW")}</w:tr><w:tr>${cell("", "<w:vMerge/>")}${cell("merged across two", '<w:gridSpan w:val="2"/>')}</w:tr></w:tbl>`,
    picture,
    // A picture the file only links to on another machine.
    picture.replace('r:embed="img"', 'r:link="far"'),
    '<w:p><w:r><w:br w:type="page"/></w:r></w:p>',
    p("둘째 쪽", '<w:pStyle w:val="H2"/>'),
    p("A long paragraph of running text that wraps on a narrow screen. ".repeat(8)),
    '<w:sectPr><w:headerReference w:type="default" r:id="h"/><w:footerReference w:type="default" r:id="f"/><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:left="1440" w:right="1440" w:top="1440" w:bottom="1440"/></w:sectPr>',
  ].join("");
  const style = (id: string, name: string, size: number) =>
    `<w:style w:type="paragraph" w:styleId="${id}"><w:name w:val="${name}"/><w:pPr><w:spacing w:before="240" w:after="120"/></w:pPr><w:rPr><w:b/><w:color w:val="1F4E79"/><w:sz w:val="${size}"/></w:rPr></w:style>`;
  return zip({
    "word/document.xml": `<w:document ${W}><w:body>${body}</w:body></w:document>`,
    "word/styles.xml": `<w:styles ${W}>${style("H1", "heading 1", 36)}${style("H2", "heading 2", 28)}</w:styles>`,
    "word/numbering.xml": `<w:numbering ${W}><w:abstractNum w:abstractNumId="0"><w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="decimal"/><w:lvlText w:val="%1."/><w:pPr><w:ind w:left="720" w:hanging="360"/></w:pPr></w:lvl></w:abstractNum><w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num></w:numbering>`,
    "word/footnotes.xml": `<w:footnotes ${W}><w:footnote w:id="1">${p("Measured on the post-layout netlist.")}</w:footnote></w:footnotes>`,
    "word/header1.xml": `<w:hdr ${W}>${p("labdeck · 머리글", '<w:jc w:val="right"/>')}</w:hdr>`,
    "word/footer1.xml": `<w:ftr ${W}>${p("바닥글", '<w:jc w:val="center"/>')}</w:ftr>`,
    "word/media/image1.png": PNG,
    "word/_rels/document.xml.rels": rel([
      ["h", "header", "header1.xml"],
      ["f", "footer", "footer1.xml"],
      ["img", "image", "media/image1.png"],
      ["web", "hyperlink", "https://example.com/spec", true],
      ["far", "image", "https://example.com/far.png", true],
    ]),
  });
}

export function hwpx(): Buffer {
  const run = (text: string, shape = 0) => `<hp:run charPrIDRef="${shape}"><hp:t>${text}</hp:t></hp:run>`;
  const p = (inner: string, shape = 0) => `<hp:p paraPrIDRef="${shape}">${inner}</hp:p>`;
  const cell = (row: number, col: number, text: string, fill = 0, span = 1) =>
    `<hp:tc borderFillIDRef="${fill}"><hp:subList vertAlign="CENTER">${p(run(text))}</hp:subList><hp:cellAddr colAddr="${col}" rowAddr="${row}"/><hp:cellSpan colSpan="${span}" rowSpan="1"/><hp:cellSz width="14000" height="1000"/></hp:tc>`;
  const section = [
    p(`<hp:run charPrIDRef="1"><hp:secPr outlineShapeIDRef="1"><hp:pagePr width="59528" height="84189"><hp:margin left="8504" right="8504" top="5668" bottom="4252" header="4252" footer="4252"/></hp:pagePr></hp:secPr><hp:t>연구 계획서</hp:t></hp:run>`, 1),
    p(run("연구 목표"), 2),
    p(run("칩렛 사이의 연결을 설계하고 검증합니다. 글꼴은 화면의 한글 글꼴로 바뀝니다. ".repeat(3))),
    p(run("추진 방법"), 2),
    p('<hp:run charPrIDRef="0"><hp:t>지연 시간은 다음과 같습니다: </hp:t><hp:equation><hp:script>t = {L} over {v} + t _{serdes}</hp:script></hp:equation></hp:run>'),
    p(`<hp:run charPrIDRef="0"><hp:tbl><hp:tr>${cell(0, 0, "항목", 1)}${cell(0, 1, "1차 연도", 1)}${cell(0, 2, "2차 연도", 1)}</hp:tr><hp:tr>${cell(1, 0, "설계")}${cell(1, 1, "두 해에 걸쳐 진행", 0, 2)}</hp:tr></hp:tbl></hp:run>`),
  ].join("");
  return zip({
    mimetype: "application/hwp+zip",
    "Contents/header.xml": `<hh:head xmlns:hh="h"><hh:refList><hh:charProperties><hh:charPr id="0" height="1000" textColor="#000000"/><hh:charPr id="1" height="1800" textColor="#1F4E79"><hh:bold/></hh:charPr></hh:charProperties><hh:paraProperties><hh:paraPr id="0"><hh:align horizontal="JUSTIFY"/></hh:paraPr><hh:paraPr id="1"><hh:align horizontal="CENTER"/></hh:paraPr><hh:paraPr id="2"><hh:align horizontal="LEFT"/><hh:heading type="OUTLINE" idRef="0" level="0"/></hh:paraPr></hh:paraProperties><hh:borderFills><hh:borderFill id="1"><hc:fillBrush xmlns:hc="c"><hc:winBrush faceColor="#DDEBF7"/></hc:fillBrush></hh:borderFill></hh:borderFills><hh:numberings><hh:numbering id="1"><hh:paraHead level="1" start="1" numFormat="DIGIT">^1.</hh:paraHead></hh:numbering></hh:numberings></hh:refList></hh:head>`,
    "Contents/section0.xml": `<hs:sec xmlns:hs="s" xmlns:hp="p">${section}</hs:sec>`,
  });
}

const P = 'xmlns:p="p" xmlns:a="a" xmlns:r="r" xmlns:c="c"';

export function pptx(link = false): Buffer {
  const emu = (v: number) => Math.round(v * 9525);
  const xfrm = (x: number, y: number, w: number, h: number) => `<a:xfrm><a:off x="${emu(x)}" y="${emu(y)}"/><a:ext cx="${emu(w)}" cy="${emu(h)}"/></a:xfrm>`;
  const ph = (type: string, x: number, y: number, w: number, h: number) =>
    `<p:sp><p:nvSpPr><p:nvPr><p:ph type="${type}"${type === "body" ? ' idx="1"' : ""}/></p:nvPr></p:nvSpPr><p:spPr>${xfrm(x, y, w, h)}</p:spPr></p:sp>`;
  const text = (type: string, paras: string[]) =>
    `<p:sp><p:nvSpPr><p:nvPr><p:ph type="${type}"${type === "body" ? ' idx="1"' : ""}/></p:nvPr></p:nvSpPr><p:spPr/><p:txBody><a:bodyPr/>${paras.map((t) => `<a:p><a:r><a:t>${t}</a:t></a:r></a:p>`).join("")}</p:txBody></p:sp>`;
  const box = (geom: string, x: number, y: number, w: number, h: number, color: string, label: string) =>
    `<p:sp><p:nvSpPr><p:nvPr/></p:nvSpPr><p:spPr>${xfrm(x, y, w, h)}<a:prstGeom prst="${geom}"/><a:solidFill><a:schemeClr val="${color}"/></a:solidFill></p:spPr><p:txBody><a:bodyPr anchor="ctr"/><a:p><a:pPr algn="ctr"/><a:r><a:rPr sz="1800"><a:solidFill><a:schemeClr val="lt1"/></a:solidFill></a:rPr><a:t>${label}</a:t></a:r></a:p></p:txBody></p:sp>`;
  const frame = (x: number, y: number, w: number, h: number, uri: string, inner: string) =>
    `<p:graphicFrame><p:xfrm><a:off x="${emu(x)}" y="${emu(y)}"/><a:ext cx="${emu(w)}" cy="${emu(h)}"/></p:xfrm><a:graphic><a:graphicData uri="x/${uri}">${inner}</a:graphicData></a:graphic></p:graphicFrame>`;
  const cell = (t: string) => `<a:tc><a:txBody><a:bodyPr/><a:p><a:r><a:rPr sz="1600"/><a:t>${t}</a:t></a:r></a:p></a:txBody><a:tcPr/></a:tc>`;
  const table = `<a:tbl><a:tblPr firstRow="1" bandRow="1"><a:tableStyleId>{5C22544A-7EE6-4342-B048-85BDC9FD1C3A}</a:tableStyleId></a:tblPr><a:tblGrid><a:gridCol w="${emu(180)}"/><a:gridCol w="${emu(180)}"/></a:tblGrid>${[["Block", "Power"], ["Core", "31 mW"], ["PHY", "12 mW"]]
    .map((row) => `<a:tr h="${emu(36)}">${row.map(cell).join("")}</a:tr>`)
    .join("")}</a:tbl>`;
  const pts = (tag: string, values: (string | number)[]) => `<c:${tag}><c:strCache>${values.map((v, i) => `<c:pt idx="${i}"><c:v>${v}</c:v></c:pt>`).join("")}</c:strCache></c:${tag}>`;
  const series = (name: string, values: number[]) =>
    `<c:ser><c:tx>${pts("strRef", [name])}</c:tx><c:cat>${pts("strRef", ["2024", "2025", "2026"])}</c:cat><c:val>${pts("numRef", values)}</c:val></c:ser>`;
  const slide = (shapes: string, extra = "") => `<p:sld ${P}${extra}><p:cSld><p:spTree>${shapes}</p:spTree></p:cSld></p:sld>`;
  const layoutRel: [string, string, string] = ["l", "slideLayout", "../slideLayouts/l.xml"];
  const picture = `<p:pic><p:nvPicPr><p:nvPr/></p:nvPicPr><p:blipFill><a:blip r:embed="img"/></p:blipFill><p:spPr>${xfrm(880, 200, 320, 200)}</p:spPr></p:pic>`;
  const colors = [["dk1", "000000"], ["lt1", "FFFFFF"], ["dk2", "1F3864"], ["lt2", "E7E6E6"], ["accent1", "4472C4"], ["accent2", "ED7D31"], ["accent3", "A5A5A5"], ["accent4", "FFC000"], ["accent5", "5B9BD5"], ["accent6", "70AD47"]];
  const linked = `<p:sp><p:nvSpPr><p:nvPr/></p:nvSpPr><p:spPr>${xfrm(60, 640, 300, 40)}</p:spPr><p:txBody><a:bodyPr/><a:p><a:r><a:rPr><a:hlinkClick r:id="web"/></a:rPr><a:t>spec</a:t></a:r></a:p></p:txBody></p:sp>`;
  return zip({
    "ppt/presentation.xml": `<p:presentation ${P}><p:sldIdLst><p:sldId id="256" r:id="s1"/><p:sldId id="257" r:id="s2"/><p:sldId id="258" r:id="s3"/></p:sldIdLst><p:sldSz cx="12192000" cy="6858000"/></p:presentation>`,
    "ppt/_rels/presentation.xml.rels": rel([1, 2, 3].map((n) => [`s${n}`, "slide", `slides/slide${n}.xml`])),
    "ppt/theme/t.xml": `<a:theme ${P}><a:themeElements><a:clrScheme name="x">${colors.map(([n, c]) => `<a:${n}><a:srgbClr val="${c}"/></a:${n}>`).join("")}</a:clrScheme><a:fontScheme name="x"><a:majorFont><a:latin typeface="Calibri Light"/></a:majorFont><a:minorFont><a:latin typeface="Calibri"/></a:minorFont></a:fontScheme></a:themeElements></a:theme>`,
    "ppt/slideMasters/m.xml": `<p:sldMaster ${P}><p:cSld><p:spTree>${box("rect", 0, 690, 1280, 30, "dk2", "")}${ph("title", 60, 40, 1160, 100)}${ph("body", 60, 170, 780, 480)}</p:spTree></p:cSld><p:clrMap bg1="lt1" tx1="dk1"/><p:txStyles><p:titleStyle><a:lvl1pPr><a:defRPr sz="4000" b="1"><a:solidFill><a:schemeClr val="dk2"/></a:solidFill></a:defRPr></a:lvl1pPr></p:titleStyle><p:bodyStyle><a:lvl1pPr marL="342900" indent="-342900"><a:buChar char="•"/><a:defRPr sz="2600"/></a:lvl1pPr></p:bodyStyle></p:txStyles></p:sldMaster>`,
    "ppt/slideMasters/_rels/m.xml.rels": rel([["t", "theme", "../theme/t.xml"]]),
    "ppt/slideLayouts/l.xml": `<p:sldLayout ${P}><p:cSld><p:spTree/></p:cSld></p:sldLayout>`,
    "ppt/slideLayouts/_rels/l.xml.rels": rel([["m", "slideMaster", "../slideMasters/m.xml"]]),
    "ppt/slides/slide1.xml": slide(text("title", ["칩렛 연결 설계"]) + text("body", ["Die-to-die link at 16 Gb/s", "전력 0.3 pJ/bit 목표", "Shapes, tables and charts below"]) + picture + (link ? linked : "")),
    "ppt/slides/_rels/slide1.xml.rels": rel([layoutRel, ["img", "image", "../media/image1.png"], ["n", "notesSlide", "../notesSlides/n.xml"], ["web", "hyperlink", "https://example.com/spec", true]]),
    "ppt/slides/slide2.xml": slide(
      text("title", ["Flow and results"]) +
        box("roundRect", 60, 170, 220, 90, "accent1", "RTL") +
        box("rightArrow", 300, 190, 100, 50, "accent3", "") +
        box("ellipse", 420, 170, 220, 90, "accent2", "PnR") +
        frame(60, 320, 360, 110, "table", table) +
        frame(480, 300, 460, 340, "chart", '<c:chart r:id="c"/>') +
        frame(980, 300, 240, 160, "something", ""),
    ),
    "ppt/slides/_rels/slide2.xml.rels": rel([layoutRel, ["c", "chart", "../charts/c.xml"]]),
    "ppt/slides/slide3.xml": slide(text("title", ["Hidden backup"]), ' show="0"'),
    "ppt/slides/_rels/slide3.xml.rels": rel([layoutRel]),
    "ppt/charts/c.xml": `<c:chartSpace ${P}><c:chart><c:plotArea><c:barChart><c:barDir val="col"/><c:grouping val="clustered"/>${series("Area", [4, 3.2, 2.5])}${series("Power", [2.4, 1.9, 1.1])}</c:barChart></c:plotArea><c:legend/></c:chart></c:chartSpace>`,
    "ppt/notesSlides/n.xml": `<p:notes ${P}><p:cSld><p:spTree>${text("body", ["첫 장에서는 목표만 말합니다."])}</p:spTree></p:cSld></p:notes>`,
    "ppt/media/image1.png": PNG,
  });
}

const column = (n: number): string => (n >= 26 ? column(Math.floor(n / 26) - 1) : "") + String.fromCharCode(65 + (n % 26));

export function xlsx(rows: number): Buffer {
  const text = (ref: string, value: string, style = 0) => `<c r="${ref}" s="${style}" t="inlineStr"><is><t>${value}</t></is></c>`;
  const number = (ref: string, value: number, style = 0) => `<c r="${ref}" s="${style}"><v>${value}</v></c>`;
  const data = [
    `<row r="1" ht="30" customHeight="1">${text("A1", "측정 결과 (merged A1:F1)", 1)}</row>`,
    `<row r="2">${["Run", "Date", "Delay (ns)", "Power", "Yield", "Note"].map((h, i) => text(`${column(i)}2`, h, 2)).join("")}</row>`,
  ];
  for (let r = 3; r <= rows; r++) {
    data.push(
      `<row r="${r}">${number(`A${r}`, r - 2)}${number(`B${r}`, 45000 + (r % 700), 3)}${number(`C${r}`, 1 + (r % 97) / 1000, 4)}${number(`D${r}`, (r % 13) * 1234.5 - 2000, 5)}${number(`E${r}`, (r % 100) / 100, 6)}${r === 3 ? text(`F${r}`, "a long note that runs on into the empty cells beside it") : ""}</row>`,
    );
  }
  const side = '<left style="thin"/><right style="thin"/><top style="thin"/><bottom style="medium"/>';
  return zip({
    "xl/workbook.xml": '<workbook xmlns:r="r"><sheets><sheet name="결과" sheetId="1" r:id="a"/><sheet name="Summary" sheetId="2" r:id="b"/></sheets></workbook>',
    "xl/_rels/workbook.xml.rels": rel([["a", "worksheet", "worksheets/s1.xml"], ["b", "worksheet", "worksheets/s2.xml"]]),
    "xl/styles.xml": `<styleSheet><numFmts><numFmt numFmtId="164" formatCode="0.000"/><numFmt numFmtId="165" formatCode="#,##0.0;[Red]-#,##0.0"/></numFmts><fonts><font/><font><b/><sz val="14"/></font><font><b/><color rgb="FFFFFFFF"/></font></fonts><fills><fill/><fill><patternFill patternType="solid"><fgColor rgb="FF1F4E79"/></patternFill></fill></fills><borders><border/><border>${side}</border></borders><cellXfs><xf/><xf fontId="1"><alignment horizontal="center" vertical="center"/></xf><xf fontId="2" fillId="1" borderId="1"/><xf numFmtId="14"/><xf numFmtId="164"/><xf numFmtId="165"/><xf numFmtId="9"/></cellXfs></styleSheet>`,
    "xl/worksheets/s1.xml": `<worksheet><sheetViews><sheetView><pane xSplit="1" ySplit="2" state="frozen"/></sheetView></sheetViews><cols><col min="2" max="2" width="13" customWidth="1"/><col min="3" max="5" width="11" customWidth="1"/></cols><sheetData>${data.join("")}</sheetData><mergeCells><mergeCell ref="A1:F1"/></mergeCells></worksheet>`,
    "xl/worksheets/s2.xml": `<worksheet><sheetData><row r="2">${text("B2", "second sheet")}</row></sheetData></worksheet>`,
  });
}

/** An EMF+ picture: one red bitmap over the whole frame, so it shows only if its `data:` bitmap does. */
function emf(): Buffer {
  const words = (...values: number[]) => {
    const out = Buffer.alloc(values.length * 4);
    values.forEach((v, i) => out.writeUInt32LE(v >>> 0, i * 4));
    return out;
  };
  const record = (kind: number, body: Buffer) => Buffer.concat([words(kind, body.length + 8), body]);
  const plus = (kind: number, flags: number, data: Buffer) => Buffer.concat([words(kind | (flags << 16), data.length + 12, data.length), data]);
  const floats = (...values: number[]) => {
    const out = Buffer.alloc(values.length * 4);
    values.forEach((v, i) => out.writeFloatLE(v, i * 4));
    return out;
  };
  const version = 0xdbc01002;
  const red = Buffer.from([0, 0, 255, 255]);
  const records = Buffer.concat([
    plus(0x4001, 0, words(version, 0, 96, 96)),
    plus(0x4008, 5 << 8, Buffer.concat([words(version, 1, 2, 2, 8, 0x26200a, 0), red, red, red, red])),
    plus(0x401a, 0, Buffer.concat([words(0xffffffff, 2), floats(0, 0, 2, 2, 0, 0, 100, 100)])),
    plus(0x4002, 0, Buffer.alloc(0)),
  ]);
  const comment = record(70, Buffer.concat([words(records.length + 4), Buffer.from("EMF+"), records]));
  const header = Buffer.concat([words(0, 0, 99, 99, 0, 0, 2646, 2646), Buffer.from(" EMF"), words(0x10000, 0, 3, 1, 0, 0, 0, 1000, 1000, 264, 264)]);
  return Buffer.concat([record(1, header), comment, record(14, words(0, 16))]);
}

/** A Word document whose one picture is an EMF. */
export function emfDocx(): Buffer {
  return zip({
    "word/document.xml": `<?xml version="1.0"?><w:document xmlns:w="w" xmlns:r="r" xmlns:a="a" xmlns:wp="wp"><w:body><w:p><w:r><w:drawing><wp:inline><wp:extent cx="952500" cy="952500"/><a:graphic><a:graphicData><a:blip r:embed="rId1"/></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p></w:body></w:document>`,
    "word/_rels/document.xml.rels": `<Relationships><Relationship Id="rId1" Type="x/image" Target="media/figure.emf"/></Relationships>`,
    "word/media/figure.emf": emf(),
  });
}

/** A sheet with so many columns that 200 rows of it do not fit in one answer of the server. */
export function wideXlsx(rows: number, columns: number): Buffer {
  const row = (r: number) => `<row r="${r}">${Array.from({ length: columns }, (_, c) => `<c r="${column(c)}${r}"><v>${r * 1000 + c}</v></c>`).join("")}</row>`;
  return zip({
    "xl/workbook.xml": '<workbook xmlns:r="r"><sheets><sheet name="Wide" sheetId="1" r:id="a"/></sheets></workbook>',
    "xl/_rels/workbook.xml.rels": rel([["a", "worksheet", "worksheets/s1.xml"]]),
    "xl/worksheets/s1.xml": `<worksheet><sheetData>${Array.from({ length: rows }, (_, i) => row(i + 1)).join("")}</sheetData></worksheet>`,
  });
}
