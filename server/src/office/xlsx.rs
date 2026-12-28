//! Workbooks: every sheet's cells as the file stores them, with the styles, sizes, merges and
//! frozen panes, kept and handed out a window of rows at a time.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use quick_xml::events::{BytesStart, Event};
use quick_xml::{Reader, XmlVersion};
use serde::Serialize;
use serde_json::{json, Map, Value};

use super::budget::{Budget, Memory};
use super::color::{self, Theme};
use super::docx::{face, with};
use super::package::Package;
use super::xml::{Node, DEPTH_MAX};
use super::Refused;

const SHEETS_MAX: usize = 200;
const ROWS_MAX: u32 = 1_048_576;
const COLS_MAX: u32 = 16_384;
const CELL_TEXT_MAX: usize = 32_767;
const MERGES_MAX: usize = 20_000;
const WIDTHS_MAX: usize = 2000;
const HEIGHTS_MAX: usize = 200_000;
const DRAWINGS_MAX: usize = 500;
const STYLES_MAX: usize = 20_000;
/// One answer: rows asked, and the bytes of text in them.
pub const WINDOW_ROWS: u32 = 500;
const WINDOW_CELLS: usize = 40_000;
const WINDOW_TEXT: usize = 2 << 20;
/// What a row takes in the memory of the file beside its cells, and a text beside its bytes.
const ROW_BYTES: usize = 64;
const TEXT_BYTES: usize = 64;

enum Cell {
    Number(f64),
    Text(Arc<str>),
    Bool(bool),
    Error(Arc<str>),
    /// A formula the file keeps no result of.
    Formula(Arc<str>),
    Empty,
}

impl Cell {
    fn text(&self) -> Option<&str> {
        match self {
            Cell::Text(t) | Cell::Error(t) | Cell::Formula(t) => Some(t),
            _ => None,
        }
    }
}

#[derive(Default)]
struct Sheet {
    rows: BTreeMap<u32, Vec<(u32, u32, Cell)>>,
}

pub struct Book {
    meta: Value,
    sheets: Vec<Sheet>,
    /// Roughly the bytes kept, for the cache's limit.
    pub bytes: usize,
}

/// Some rows of a sheet, those that hold anything.
#[derive(Serialize)]
pub struct Rows {
    pub rows: Value,
    /// The row to ask on from, when the answer is full before the rows asked for are in it.
    pub next: Option<u32>,
    /// Whether a text was cut, in a row too long to be sent whole.
    pub cut: bool,
}

impl Book {
    pub fn meta(&self) -> &Value {
        &self.meta
    }

    /// Rows `from..from + count` of a sheet, as many as one answer holds and one at the least.
    pub fn rows(&self, sheet: usize, from: u32, count: u32) -> Rows {
        let mut out = Vec::new();
        let (mut cells, mut text) = (0, 0);
        let (mut next, mut cut) = (None, false);
        let end = from.saturating_add(count.min(WINDOW_ROWS));
        for (row, held) in self.sheets.get(sheet).into_iter().flat_map(|s| s.rows.range(from.min(end)..end)) {
            let bytes: usize = held.iter().map(|(_, _, cell)| cell.text().map_or(0, str::len)).sum();
            if !out.is_empty() && (cells + held.len() > WINDOW_CELLS || text + bytes > WINDOW_TEXT) {
                next = Some(*row);
                break;
            }
            cells += held.len();
            text += bytes;
            // A row with too much text of its own is sent with each text cut to an equal share.
            let share = if bytes > WINDOW_TEXT { WINDOW_TEXT / held.len().max(1) } else { usize::MAX };
            let held: Vec<Value> = held
                .iter()
                .map(|(col, style, cell)| {
                    let (kind, value) = match cell {
                        Cell::Number(n) => ("n", json!(n)),
                        Cell::Bool(b) => ("b", json!(b)),
                        Cell::Text(t) | Cell::Error(t) | Cell::Formula(t) => {
                            let kind = match cell {
                                Cell::Error(_) => "e",
                                Cell::Formula(_) => "f",
                                _ => "s",
                            };
                            if t.len() <= share {
                                (kind, Value::from(&**t))
                            } else {
                                cut = true;
                                (kind, Value::from(format!("{}…", head(t, share))))
                            }
                        }
                        Cell::Empty => ("z", Value::Null),
                    };
                    json!([col, style, kind, value])
                })
                .collect();
            out.push(Value::Array(vec![(*row).into(), held.into()]));
        }
        Rows { rows: out.into(), next, cut }
    }
}

/// The start of a text, `most` bytes at the most.
fn head(text: &str, most: usize) -> &str {
    text.get(..text.floor_char_boundary(most)).unwrap_or("")
}

/// What a streaming read hands on: an element opening or closing, and text.
enum Piece<'a> {
    Open(&'a str, &'a BytesStart<'a>),
    Close(&'a str),
    Text(&'a str),
}

/// Reads a part without building it: sheets are far longer than anything else in an office file.
fn stream(bytes: &[u8], memory: &mut Memory, mut f: impl FnMut(Piece, &mut Memory) -> Result<(), Refused>) -> Result<(), Refused> {
    let text = std::str::from_utf8(bytes).map_err(|_| Refused::Broken)?;
    let mut reader = Reader::from_str(text.strip_prefix('\u{feff}').unwrap_or(text));
    let mut depth = 0usize;
    loop {
        memory.step(1)?;
        match reader.read_event().map_err(|_| Refused::Broken)? {
            Event::DocType(_) => return Err(Refused::Broken),
            Event::Start(e) => {
                depth += 1;
                if depth > DEPTH_MAX {
                    return Err(Refused::Broken);
                }
                f(Piece::Open(e.local_name().as_ref(), &e), memory)?;
            }
            Event::Empty(e) => {
                f(Piece::Open(e.local_name().as_ref(), &e), memory)?;
                f(Piece::Close(e.local_name().as_ref()), memory)?;
            }
            Event::End(e) => {
                depth = depth.checked_sub(1).ok_or(Refused::Broken)?;
                f(Piece::Close(e.local_name().as_ref()), memory)?;
            }
            Event::Text(e) => f(Piece::Text(&e.xml10_content()), memory)?,
            Event::CData(e) => f(Piece::Text(&e.xml10_content()), memory)?,
            Event::GeneralRef(e) => {
                let c = match e.resolve_char_ref() {
                    Ok(Some(c)) => c,
                    _ => match e.xml10_content().as_ref() {
                        "lt" => '<',
                        "gt" => '>',
                        "amp" => '&',
                        "quot" => '"',
                        "apos" => '\'',
                        _ => return Err(Refused::Broken),
                    },
                };
                f(Piece::Text(c.encode_utf8(&mut [0; 4])), memory)?;
            }
            Event::Eof => return if depth == 0 { Ok(()) } else { Err(Refused::Broken) },
            _ => {}
        }
    }
}

fn attr(e: &BytesStart<'_>, name: &str) -> Option<String> {
    let found = e.try_get_attribute(name).ok().flatten()?;
    found.normalized_value(XmlVersion::Implicit1_0).ok().map(|v| v.into_owned())
}

/// "B7" as (row, column), both from 0; none outside the sheet Excel has.
fn place(reference: &str) -> Option<(u32, u32)> {
    let mut col = 0u32;
    let mut row = 0u32;
    for c in reference.bytes() {
        match c {
            b'A'..=b'Z' if row == 0 => col = col.checked_mul(26)?.checked_add(u32::from(c - b'A') + 1)?,
            b'0'..=b'9' => row = row.checked_mul(10)?.checked_add(u32::from(c - b'0'))?,
            b'$' => {}
            _ => return None,
        }
    }
    ((1..=ROWS_MAX).contains(&row) && (1..=COLS_MAX).contains(&col)).then(|| (row - 1, col - 1))
}

/// Adds to a cell's text, up to what a cell may hold.
fn add(text: &mut String, more: &str) {
    text.push_str(head(more, CELL_TEXT_MAX.saturating_sub(text.len())));
}

/// A text with the characters Excel writes by their number, "_x000D_" for a carriage return, as
/// themselves.
fn unescaped(text: &str) -> Cow<'_, str> {
    if !text.contains("_x") {
        return text.into();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("_x") {
        let (before, code) = rest.split_at(at);
        out.push_str(before);
        let digits = code.get(2..6).filter(|d| code.get(6..7) == Some("_") && d.bytes().all(|b| b.is_ascii_hexdigit()));
        match digits.and_then(|d| u32::from_str_radix(d, 16).ok()).and_then(char::from_u32) {
            Some(c) => {
                out.push(c);
                rest = code.get(7..).unwrap_or("");
            }
            None => {
                out.push_str("_x");
                rest = code.get(2..).unwrap_or("");
            }
        }
    }
    out.push_str(rest);
    out.replace("\r\n", "\n").replace('\r', "\n").into()
}

fn shared_strings(bytes: &[u8], memory: &mut Memory) -> Result<Vec<Arc<str>>, Refused> {
    let mut out: Vec<Arc<str>> = Vec::new();
    let mut current = String::new();
    let (mut in_t, mut phonetic) = (false, 0);
    stream(bytes, memory, |piece, memory| {
        match piece {
            Piece::Open("si", _) => current.clear(),
            Piece::Open("t", _) => in_t = true,
            Piece::Open("rPh", _) => phonetic += 1,
            Piece::Close("rPh") => phonetic -= 1,
            Piece::Close("t") => in_t = false,
            Piece::Close("si") => {
                memory.hold(TEXT_BYTES + current.len())?;
                out.push(unescaped(&current).into());
            }
            Piece::Text(t) if in_t && phonetic == 0 => add(&mut current, t),
            _ => {}
        }
        Ok(())
    })?;
    Ok(out)
}

/// The colours a workbook numbers rather than writes, as Excel has them.
const INDEXED: [u32; 64] = [
    0x000000, 0xFFFFFF, 0xFF0000, 0x00FF00, 0x0000FF, 0xFFFF00, 0xFF00FF, 0x00FFFF, 0x000000, 0xFFFFFF, 0xFF0000, 0x00FF00, 0x0000FF, 0xFFFF00,
    0xFF00FF, 0x00FFFF, 0x800000, 0x008000, 0x000080, 0x808000, 0x800080, 0x008080, 0xC0C0C0, 0x808080, 0x9999FF, 0x993366, 0xFFFFCC, 0xCCFFFF,
    0x660066, 0xFF8080, 0x0066CC, 0xCCCCFF, 0x000080, 0xFF00FF, 0xFFFF00, 0x00FFFF, 0x800080, 0x800000, 0x008080, 0x0000FF, 0x00CCFF, 0xCCFFFF,
    0xCCFFCC, 0xFFFF99, 0x99CCFF, 0xFF99CC, 0xCC99FF, 0xFFCC99, 0x3366FF, 0x33CCCC, 0x99CC00, 0xFFCC00, 0xFF9900, 0xFF6600, 0x666699, 0x969696,
    0x003366, 0x339966, 0x003300, 0x333300, 0x993300, 0x993366, 0x333399, 0x333333,
];

fn color_of(node: Option<&Node>, theme: &Theme) -> Option<String> {
    let node = node?;
    let rgb = if let Some(rgb) = node.attr("rgb") {
        color::hex(rgb)?
    } else if let Some(at) = node.num("theme") {
        let names = ["lt1", "dk1", "lt2", "dk2", "accent1", "accent2", "accent3", "accent4", "accent5", "accent6", "hlink", "folHlink"];
        *theme.colors.get(*names.get(at as usize)?)?
    } else {
        let value = *INDEXED.get(node.num("indexed")? as usize)?;
        color::hex(&format!("{value:06x}"))?
    };
    let tint = node.num("tint").unwrap_or(0.0).clamp(-1.0, 1.0);
    let rgb = if tint < 0.0 {
        color::lightness(rgb, 1.0 + tint, 0.0)
    } else if tint > 0.0 {
        color::lightness(rgb, 1.0 - tint, tint)
    } else {
        rgb
    };
    Some(color::css(rgb, 1.0))
}

fn built_in_format(id: u32) -> &'static str {
    match id {
        1 => "0",
        2 => "0.00",
        3 => "#,##0",
        4 => "#,##0.00",
        9 => "0%",
        10 => "0.00%",
        11 => "0.00E+00",
        12 => "# ?/?",
        13 => "# ??/??",
        14 | 34..=36 | 50..=58 => "yyyy-mm-dd",
        15 => "d-mmm-yy",
        16 => "d-mmm",
        17 => "mmm-yy",
        18 => "h:mm AM/PM",
        19 => "h:mm:ss AM/PM",
        20 => "h:mm",
        21 => "h:mm:ss",
        22 => "yyyy-mm-dd h:mm",
        27 | 31 => "yyyy\"년\" mm\"월\" dd\"일\"",
        28 | 29 => "mm-dd",
        30 => "mm-dd-yy",
        32 => "h\"시\" mm\"분\"",
        33 => "h\"시\" mm\"분\" ss\"초\"",
        37 => "#,##0 ;(#,##0)",
        38 => "#,##0 ;[Red](#,##0)",
        39 => "#,##0.00 ;(#,##0.00)",
        40 => "#,##0.00 ;[Red](#,##0.00)",
        41 | 42 => "#,##0",
        43 | 44 => "#,##0.00",
        45 => "mm:ss",
        46 => "[h]:mm:ss",
        47 => "mm:ss.0",
        48 => "##0.0E+0",
        49 => "@",
        _ => "General",
    }
}

fn styles(root: &Node, theme: &Theme, budget: &mut Budget) -> Vec<Value> {
    let list = |name: &str| root.child(name).map(|n| n.elements().take(STYLES_MAX).collect::<Vec<_>>()).unwrap_or_default();
    let custom: HashMap<u32, String> = list("numFmts")
        .iter()
        .filter_map(|f| Some((f.num("numFmtId")? as u32, f.attr("formatCode")?.chars().take(255).collect())))
        .collect();
    // Each read once, however many cell styles name it.
    let read = |name: &str, one: fn(&Node, &Theme) -> Map<String, Value>| list(name).iter().map(|n| one(n, theme)).collect::<Vec<_>>();
    let (fonts, fills, borders) = (read("fonts", font_style), read("fills", fill_style), read("borders", border_style));
    let mut out = Vec::new();
    for xf in list("cellXfs") {
        let mut style = Map::new();
        let id = xf.num("numFmtId").unwrap_or(0.0) as u32;
        style.insert("fmt".into(), custom.get(&id).cloned().unwrap_or_else(|| built_in_format(id).into()).into());
        for (from, name) in [(&fonts, "fontId"), (&fills, "fillId"), (&borders, "borderId")] {
            let named = from.get(xf.num(name).unwrap_or(0.0) as usize);
            style.extend(named.into_iter().flatten().map(|(k, v)| (k.clone(), v.clone())));
        }
        if let Some(a) = xf.child("alignment") {
            if let Some(h) = a.attr("horizontal") {
                style.insert("align".into(), h.into());
            }
            if let Some(v) = a.attr("vertical") {
                style.insert("valign".into(), v.into());
            }
            if a.on("wrapText") {
                style.insert("wrap".into(), true.into());
            }
            if let Some(indent) = a.num("indent") {
                style.insert("indent".into(), indent.clamp(0.0, 20.0).into());
            }
        }
        if !budget.put(&mut out, Value::Object(style)) {
            break;
        }
    }
    out
}

fn font_style(font: &Node, theme: &Theme) -> Map<String, Value> {
    let mut style = Map::new();
    for (tag, key) in [("b", "b"), ("i", "i"), ("u", "u"), ("strike", "s")] {
        if font.child(tag).is_some_and(|n| !matches!(n.attr("val"), Some("0" | "false" | "none"))) {
            style.insert(key.into(), true.into());
        }
    }
    if let Some(size) = font.child("sz").and_then(|n| n.num("val")) {
        style.insert("size".into(), size.clamp(1.0, 200.0).into());
    }
    // Black is the text colour of the page, whatever the theme of the page is.
    if let Some(color) = color_of(font.child("color"), theme).filter(|c| c != "#000000") {
        style.insert("color".into(), color.into());
    }
    if let Some(name) = font.child("name").and_then(|n| n.attr("val")) {
        style.insert("font".into(), face(name).into());
    }
    style
}

fn fill_style(fill: &Node, theme: &Theme) -> Map<String, Value> {
    let pattern = fill.child("patternFill");
    let bg = match pattern.and_then(|p| p.attr("patternType")) {
        Some("none") | None => None,
        _ => color_of(pattern.and_then(|p| p.child("fgColor")), theme),
    };
    let bg = bg.or_else(|| color_of(fill.path(&["gradientFill", "stop", "color"]), theme));
    bg.map(|bg| ("bg".to_string(), bg.into())).into_iter().collect()
}

fn border_style(border: &Node, theme: &Theme) -> Map<String, Value> {
    let mut style = Map::new();
    for (tag, key) in [("left", "left"), ("right", "right"), ("top", "top"), ("bottom", "bottom"), ("start", "left"), ("end", "right")] {
        let Some(side) = border.child(tag) else { continue };
        let Some(kind) = side.attr("style").filter(|s| *s != "none") else { continue };
        let (width, line) = match kind {
            "medium" => (2, "solid"),
            "thick" => (3, "solid"),
            "double" => (3, "double"),
            "dotted" | "hair" => (1, "dotted"),
            k if k.starts_with("medium") => (2, "dashed"),
            k if k.contains("ash") => (1, "dashed"),
            _ => (1, "solid"),
        };
        style.insert(key.into(), json!([width, color_of(side.child("color"), theme), line]));
    }
    style
}

/// The cell being read.
#[derive(Default)]
struct Reading {
    row: u32,
    col: u32,
    style: u32,
    kind: String,
    value: String,
    formula: String,
    inline: String,
    held: bool,
}

/// Column widths are written in digits of the default font, seven pixels each here.
fn column_px(width: f64) -> f64 {
    (width.clamp(0.0, 255.0) * 7.0 + 5.0).round()
}

/// Reads a sheet. What no longer fits in the memory of the file is left out, and said so.
fn sheet(bytes: &[u8], shared: &[Arc<str>], memory: &mut Memory, budget: &mut Budget) -> Result<(Sheet, Map<String, Value>), Refused> {
    let mut out = Sheet::default();
    let mut meta = Map::new();
    let (mut widths, mut heights, mut merges) = (Vec::new(), Vec::new(), Vec::new());
    let (mut rows, mut cols) = (0u32, 0u32);
    let mut next_row = 0u32;
    let mut cell = Reading::default();
    let mut into: Option<fn(&mut Reading) -> &mut String> = None;
    let (mut in_cell, mut in_is) = (false, false);
    let read = stream(bytes, memory, |piece, memory| {
        match piece {
            Piece::Open(name, e) => match name {
                "row" => {
                    let row = attr(e, "r").and_then(|r| r.parse::<u32>().ok()).and_then(|r| r.checked_sub(1)).unwrap_or(next_row);
                    if row >= ROWS_MAX {
                        // Nothing under a row past the sheet is kept.
                        cell.row = ROWS_MAX;
                        return Ok(());
                    }
                    cell.row = row;
                    cell.col = u32::MAX;
                    next_row = row + 1;
                    let hidden = attr(e, "hidden").is_some_and(|h| h == "1" || h == "true");
                    let height = attr(e, "ht").and_then(|h| h.parse::<f64>().ok()).filter(|_| attr(e, "customHeight").is_some_and(|c| c == "1" || c == "true"));
                    let height = if hidden { Some(0.0) } else { height.map(|h| (h.clamp(0.0, 409.0) * 4.0 / 3.0 * 100.0).round() / 100.0) };
                    match height {
                        Some(height) if heights.len() < HEIGHTS_MAX => {
                            budget.put(&mut heights, json!([row, height]));
                        }
                        Some(_) => budget.cut(),
                        None => {}
                    }
                }
                "c" => {
                    let at = attr(e, "r").and_then(|r| place(&r));
                    match at {
                        Some((row, col)) => (cell.row, cell.col) = (row, col),
                        None => cell.col = cell.col.wrapping_add(1),
                    }
                    in_cell = cell.row < ROWS_MAX && cell.col < COLS_MAX && (at.is_some() || attr(e, "r").is_none());
                    cell.style = attr(e, "s").and_then(|s| s.parse().ok()).unwrap_or(0);
                    cell.kind = attr(e, "t").unwrap_or_default();
                    cell.value.clear();
                    cell.formula.clear();
                    cell.inline.clear();
                    cell.held = false;
                }
                "v" if in_cell => {
                    cell.held = true;
                    into = Some(|c| &mut c.value);
                }
                "f" if in_cell => into = Some(|c| &mut c.formula),
                "is" if in_cell => in_is = true,
                "t" if in_is => {
                    cell.held = true;
                    into = Some(|c| &mut c.inline);
                }
                "col" => {
                    let number = |key: &str| attr(e, key).and_then(|v| v.parse::<f64>().ok());
                    if let (Some(min), Some(max)) = (number("min"), number("max")) {
                        let hidden = attr(e, "hidden").is_some_and(|h| h == "1" || h == "true");
                        let width = if hidden { Some(0.0) } else { number("width").map(column_px) };
                        if let Some(width) = width.filter(|_| widths.len() < WIDTHS_MAX) {
                            let clamp = |v: f64| (v.clamp(1.0, f64::from(COLS_MAX)) as u32) - 1;
                            budget.put(&mut widths, json!([clamp(min), clamp(max), width]));
                        }
                    }
                }
                "sheetFormatPr" => {
                    if let Some(h) = attr(e, "defaultRowHeight").and_then(|v| v.parse::<f64>().ok()) {
                        meta.insert("rowHeight".into(), (h.clamp(1.0, 409.0) * 4.0 / 3.0).round().into());
                    }
                    if let Some(w) = attr(e, "defaultColWidth").and_then(|v| v.parse::<f64>().ok()) {
                        meta.insert("colWidth".into(), column_px(w).into());
                    }
                }
                "sheetView" => {
                    if attr(e, "showGridLines").is_some_and(|v| v == "0" || v == "false") {
                        meta.insert("noGrid".into(), true.into());
                    }
                }
                "pane" => {
                    if attr(e, "state").is_some_and(|s| s.starts_with("frozen")) {
                        let split = |key: &str, max: f64| attr(e, key).and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0).clamp(0.0, max) as u32;
                        meta.insert("frozen".into(), json!([split("ySplit", 100.0), split("xSplit", 50.0)]));
                    }
                }
                "mergeCell" => {
                    let range = attr(e, "ref").and_then(|r| {
                        let (a, b) = r.split_once(':')?;
                        Some((place(a)?, place(b)?))
                    });
                    if let Some(((r1, c1), (r2, c2))) = range.filter(|_| merges.len() < MERGES_MAX) {
                        budget.put(&mut merges, json!([r1.min(r2), c1.min(c2), r1.max(r2), c1.max(c2)]));
                    }
                }
                "conditionalFormatting" => {
                    meta.insert("conditional".into(), true.into());
                }
                "tablePart" => {
                    meta.insert("tables".into(), true.into());
                }
                _ => {}
            },
            Piece::Text(t) => {
                if let Some(into) = into {
                    add(into(&mut cell), t);
                }
            }
            Piece::Close(name) => match name {
                "v" | "f" | "t" => into = None,
                "is" => in_is = false,
                "c" if in_cell => {
                    in_cell = false;
                    let mut own = |text: &str| -> Result<Arc<str>, Refused> {
                        memory.hold(TEXT_BYTES + text.len())?;
                        Ok(text.into())
                    };
                    let value = if !cell.held {
                        if cell.formula.is_empty() {
                            Cell::Empty
                        } else {
                            Cell::Formula(own(&format!("={}", cell.formula))?)
                        }
                    } else {
                        match cell.kind.as_str() {
                            "s" => cell.value.trim().parse::<usize>().ok().and_then(|i| shared.get(i)).map_or(Cell::Empty, |s| Cell::Text(s.clone())),
                            "inlineStr" => Cell::Text(own(&unescaped(&cell.inline))?),
                            "str" | "d" => Cell::Text(own(&unescaped(&cell.value))?),
                            "b" => Cell::Bool(cell.value.trim() == "1"),
                            "e" => Cell::Error(own(&cell.value)?),
                            _ => match cell.value.trim().parse::<f64>() {
                                Ok(n) if n.is_finite() => Cell::Number(n),
                                _ => Cell::Text(own(&cell.value)?),
                            },
                        }
                    };
                    // A cell with nothing in it matters only for how it looks.
                    if !matches!(value, Cell::Empty) || cell.style != 0 {
                        rows = rows.max(cell.row + 1);
                        cols = cols.max(cell.col + 1);
                        let row = out.rows.entry(cell.row).or_default();
                        let before = row.capacity();
                        row.push((cell.col, cell.style, value));
                        let grown = (row.capacity() - before) * std::mem::size_of::<(u32, u32, Cell)>();
                        memory.hold(grown + if before == 0 { ROW_BYTES } else { 0 })?;
                    }
                }
                _ => {}
            },
        }
        Ok(())
    });
    match read {
        Err(Refused::TooLarge) => budget.cut(),
        read => read?,
    }
    for held in out.rows.values_mut() {
        held.sort_by_key(|c| c.0);
        // A cell written twice is what was written last, so a row has no more cells than columns.
        held.dedup_by(|later, kept| {
            let same = later.0 == kept.0;
            if same {
                std::mem::swap(later, kept);
            }
            same
        });
        held.shrink_to_fit();
    }
    meta.insert("rows".into(), rows.into());
    meta.insert("cols".into(), cols.into());
    meta.insert("widths".into(), widths.into());
    meta.insert("heights".into(), heights.into());
    meta.insert("merges".into(), merges.into());
    Ok((out, meta))
}

/// Where a sheet's pictures and charts hang, so their places can be marked.
fn drawings(package: &mut Package, part: &str, known: &mut HashMap<String, Vec<Value>>, budget: &mut Budget) -> Result<Vec<Value>, Refused> {
    let mut out = Vec::new();
    let rels = package.rels(part)?;
    for rel in rels.values().filter(|r| r.kind == "drawing" && !r.external).take(4) {
        if !known.contains_key(&rel.target) {
            let marks = package.xml(&rel.target)?.map(|root| anchors(&root)).unwrap_or_default();
            known.insert(rel.target.clone(), marks);
        }
        for mark in known.get(&rel.target).into_iter().flatten() {
            budget.put(&mut out, mark.clone());
        }
    }
    Ok(out)
}

fn anchors(root: &Node) -> Vec<Value> {
    root.elements()
        .take(DRAWINGS_MAX)
        .map(|anchor| {
            let number = |key: &str| anchor.path(&["from", key]).map(|n| n.all_text()).and_then(|t| t.trim().parse::<u32>().ok()).unwrap_or(0);
            let kind = if anchor.find("chart").is_some() {
                "chart"
            } else if anchor.find("pic").is_some() {
                "picture"
            } else {
                "drawing"
            };
            json!([number("row").min(ROWS_MAX - 1), number("col").min(COLS_MAX - 1), kind])
        })
        .collect()
}

pub(super) fn read(package: &mut Package) -> Result<Book, Refused> {
    let main = package.main("xl/workbook.xml")?;
    let workbook = package.need(&main)?;
    let rels = package.rels(&main)?;
    let target = |kind: &str| rels.values().find(|r| r.kind == kind && !r.external).map(|r| r.target.clone());
    let mut budget = package.budget();
    let shared = match package.bytes(&target("sharedStrings").unwrap_or_else(|| "xl/sharedStrings.xml".into()))? {
        Some(bytes) => shared_strings(&bytes, &mut package.memory)?,
        None => Vec::new(),
    };
    let theme = match package.xml(&target("theme").unwrap_or_else(|| "xl/theme/theme1.xml".into()))? {
        Some(root) => Theme::read(&root),
        None => Theme::default(),
    };
    let styles = match package.xml(&target("styles").unwrap_or_else(|| "xl/styles.xml".into()))? {
        Some(root) => styles(&root, &theme, &mut budget),
        None => Vec::new(),
    };
    let mut sheets = Vec::new();
    let mut metas = Vec::new();
    let mut known = HashMap::new();
    let listed = || workbook.child("sheets").into_iter().flat_map(|s| s.children("sheet"));
    if listed().nth(SHEETS_MAX).is_some() {
        budget.cut();
    }
    for entry in listed().take(SHEETS_MAX) {
        let Some(rel) = entry.attr("r:id").and_then(|id| rels.get(id)).filter(|r| !r.external) else { continue };
        // A chart sheet or a macro sheet has no cells to show.
        let (held, mut meta) = if rel.kind == "worksheet" {
            let bytes = match package.bytes(&rel.target) {
                // The sheets before it are there to show.
                Err(Refused::TooLarge) if !sheets.is_empty() => {
                    budget.cut();
                    break;
                }
                bytes => bytes?.ok_or(Refused::Broken)?,
            };
            let (held, mut meta) = sheet(&bytes, &shared, &mut package.memory, &mut budget)?;
            drop(bytes);
            let marks = match drawings(package, &rel.target, &mut known, &mut budget) {
                Err(Refused::TooLarge) => {
                    budget.cut();
                    Vec::new()
                }
                marks => marks?,
            };
            if !marks.is_empty() {
                meta.insert("drawings".into(), marks.into());
            }
            (held, meta)
        } else {
            let mut meta = Map::new();
            meta.insert("mark".into(), rel.kind.clone().into());
            (Sheet::default(), meta)
        };
        meta.insert("name".into(), entry.attr("name").unwrap_or("").into());
        if entry.attr("state").is_some_and(|s| s != "visible") {
            meta.insert("hidden".into(), true.into());
        }
        sheets.push(held);
        metas.push(Value::Object(meta));
    }
    if sheets.is_empty() {
        return Err(Refused::Broken);
    }
    let date1904 = workbook.child("workbookPr").is_some_and(|p| p.on("date1904"));
    let bytes = package.memory.used + budget.used;
    Ok(Book {
        meta: with(with(json!({"type": "book", "date1904": date1904, "truncated": budget.partial()}), "sheets", metas), "styles", styles),
        sheets,
        bytes,
    })
}
