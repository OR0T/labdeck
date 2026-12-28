//! Hangul documents (hwpx): the sections' paragraphs and tables with the shapes the header
//! names, the page, headers and footers, notes, pictures, and equations as their script.

use std::collections::HashMap;

use serde_json::{json, Map, Value};

use super::budget::{object, weigh, Budget};
use super::color;
use super::docx::{face, numeral, with};
use super::package::{drawable, Package};
use super::xml::Node;
use super::Refused;

const SECTIONS_MAX: usize = 100;

/// HWPUNIT (1/7200 inch) to CSS pixels.
fn px(units: f64) -> f64 {
    (units / 75.0 * 100.0).round() / 100.0
}

#[derive(Default, Clone)]
struct CharShape {
    run: Map<String, Value>,
    size: f64,
}

#[derive(Default, Clone)]
struct ParaShape {
    align: Option<&'static str>,
    left: Option<f64>,
    indent: Option<f64>,
    before: Option<f64>,
    after: Option<f64>,
    line: Option<f64>,
    heading: Option<(String, String, usize)>,
}

struct Reader {
    chars: HashMap<String, CharShape>,
    paras: HashMap<String, ParaShape>,
    fills: HashMap<String, String>,
    numberings: HashMap<String, HashMap<usize, (u64, String, String)>>,
    bullets: HashMap<String, String>,
    counters: HashMap<String, Vec<u64>>,
    media: HashMap<String, String>,
    outline: String,
    notes: Vec<Value>,
    header: Option<Vec<Value>>,
    footer: Option<Vec<Value>>,
    page: Option<Value>,
    budget: Budget,
}

fn colored(value: Option<&str>) -> Option<String> {
    let value = value?.strip_prefix('#')?;
    color::hex(value).map(|c| color::css(c, 1.0))
}

/// The name `numeral` has for a kind of number.
fn numbered(format: Option<&str>) -> &'static str {
    match format {
        Some("CIRCLED_DIGIT") => "decimalEnclosedCircle",
        Some("ROMAN_CAPITAL") => "upperRoman",
        Some("ROMAN_SMALL") => "lowerRoman",
        Some("LATIN_CAPITAL") => "upperLetter",
        Some("LATIN_SMALL") => "lowerLetter",
        Some("HANGUL_SYLLABLE") => "ganada",
        Some("HANGUL_JAMO") => "chosung",
        _ => "decimal",
    }
}

const SHAPES: [&str; 9] = ["rect", "ellipse", "polygon", "container", "arc", "curve", "line", "connectLine", "textart"];

impl Reader {
    fn new(budget: Budget) -> Reader {
        Reader {
            chars: HashMap::new(),
            paras: HashMap::new(),
            fills: HashMap::new(),
            numberings: HashMap::new(),
            bullets: HashMap::new(),
            counters: HashMap::new(),
            media: HashMap::new(),
            outline: String::new(),
            notes: Vec::new(),
            header: None,
            footer: None,
            page: None,
            budget,
        }
    }

    fn read_head(&mut self, head: &Node) {
        let Some(list) = head.child("refList") else { return };
        let mut fonts: HashMap<&str, String> = HashMap::new();
        if let Some(faces) = list.child("fontfaces") {
            if let Some(hangul) = faces.children("fontface").find(|f| f.attr("lang") == Some("HANGUL")) {
                for font in hangul.children("font").take(2000) {
                    if let (Some(id), Some(name)) = (font.attr("id"), font.attr("face")) {
                        fonts.insert(id, face(name));
                    }
                }
            }
        }
        for c in list.child("charProperties").into_iter().flat_map(Node::elements).take(5000) {
            let Some(id) = c.attr("id") else { continue };
            let mut run = Map::new();
            let size = c.num("height").map_or(10.0, |h| (h / 100.0).clamp(1.0, 400.0));
            run.insert("size".into(), size.into());
            if let Some(color) = colored(c.attr("textColor")).filter(|c| c != "#000000") {
                run.insert("color".into(), color.into());
            }
            if let Some(bg) = colored(c.attr("shadeColor")) {
                run.insert("bg".into(), bg.into());
            }
            if let Some(name) = c.child("fontRef").and_then(|f| f.attr("hangul")).and_then(|i| fonts.get(i)) {
                run.insert("east".into(), name.clone().into());
            }
            for (tag, key) in [("bold", "b"), ("italic", "i"), ("supscript", "sup"), ("subscript", "sub")] {
                if c.child(tag).is_some() {
                    run.insert(key.into(), true.into());
                }
            }
            if c.child("underline").is_some_and(|u| u.attr("type") != Some("NONE")) {
                run.insert("u".into(), true.into());
            }
            if c.child("strikeout").is_some_and(|s| !matches!(s.attr("shape"), Some("NONE" | "3D"))) {
                run.insert("s".into(), true.into());
            }
            self.chars.insert(id.to_string(), CharShape { run, size });
        }
        for p in list.child("paraProperties").into_iter().flat_map(Node::elements).take(5000) {
            let Some(id) = p.attr("id") else { continue };
            let mut shape = ParaShape {
                align: p.child("align").and_then(|a| a.attr("horizontal")).map(|a| match a {
                    "CENTER" => "center",
                    "RIGHT" => "right",
                    "LEFT" => "left",
                    _ => "justify",
                }),
                ..ParaShape::default()
            };
            if let Some(margin) = p.find("margin") {
                let of = |name: &str| margin.child(name).and_then(|n| n.num("value")).filter(|v| *v != 0.0).map(px);
                shape.left = of("left");
                shape.indent = of("intent");
                shape.before = of("prev");
                shape.after = of("next");
            }
            if let Some(line) = p.find("lineSpacing").filter(|l| l.attr("type") == Some("PERCENT")) {
                shape.line = line.num("value").map(|v| (v / 100.0).clamp(0.5, 5.0));
            }
            if let Some(h) = p.child("heading") {
                let kind = h.attr("type").unwrap_or("NONE");
                if kind != "NONE" {
                    let level = h.num("level").unwrap_or(0.0).clamp(0.0, 9.0) as usize;
                    shape.heading = Some((kind.to_string(), h.attr("idRef").unwrap_or("0").to_string(), level));
                }
            }
            self.paras.insert(id.to_string(), shape);
        }
        for fill in list.child("borderFills").into_iter().flat_map(Node::elements).take(5000) {
            let color = colored(fill.find("winBrush").and_then(|b| b.attr("faceColor")));
            if let (Some(id), Some(color)) = (fill.attr("id"), color) {
                self.fills.insert(id.to_string(), color);
            }
        }
        for numbering in list.child("numberings").into_iter().flat_map(Node::elements).take(1000) {
            let Some(id) = numbering.attr("id") else { continue };
            let levels = numbering
                .children("paraHead")
                .take(10)
                .map(|h| {
                    let level = (h.num("level").unwrap_or(1.0).clamp(1.0, 10.0) as usize) - 1;
                    let start = h.num("start").unwrap_or(1.0) as u64;
                    let format = h.attr("numFormat").unwrap_or("DIGIT").to_string();
                    (level, (start, format, h.all_text().chars().take(40).collect()))
                })
                .collect();
            self.numberings.insert(id.to_string(), levels);
        }
        for bullet in list.child("bullets").into_iter().flat_map(Node::elements).take(1000) {
            if let (Some(id), Some(c)) = (bullet.attr("id"), bullet.attr("char")) {
                let c = c.chars().next().filter(|c| !('\u{e000}'..='\u{f8ff}').contains(c)).unwrap_or('•');
                self.bullets.insert(id.to_string(), c.to_string());
            }
        }
    }

    fn label(&mut self, kind: &str, id: &str, level: usize) -> Option<String> {
        if kind == "BULLET" {
            return Some(self.bullets.get(id).cloned().unwrap_or_else(|| "•".into()));
        }
        let id = if kind == "OUTLINE" { self.outline.clone() } else { id.to_string() };
        let levels = self.numberings.get(&id)?;
        let counts = self.counters.entry(id).or_default();
        while counts.len() <= level {
            let l = counts.len();
            counts.push(levels.get(&l).map_or(1, |l| l.0).saturating_sub(1));
        }
        counts.truncate(level + 1);
        if let Some(c) = counts.get_mut(level) {
            *c = c.saturating_add(1);
        }
        let mut label = levels.get(&level)?.2.clone();
        for l in 0..=level {
            let format = numbered(levels.get(&l).map(|l| l.1.as_str()));
            label = label.replacen(&format!("^{}", l + 1), &numeral(counts.get(l).copied().unwrap_or(1), format), 1);
        }
        Some(label)
    }

    /// The paragraphs of a sublist, or of a section.
    fn paragraphs(&mut self, holder: &Node, out: &mut Vec<Value>, depth: usize) {
        for p in holder.children("p") {
            self.paragraph(p, out, depth);
        }
    }

    fn paragraph(&mut self, p: &Node, out: &mut Vec<Value>, depth: usize) {
        if depth > 8 || !self.budget.goes_on() {
            return;
        }
        if p.attr("pageBreak") == Some("1") {
            self.budget.put(out, json!({"t": "break"}));
        }
        let shape = p.attr("paraPrIDRef").and_then(|id| self.paras.get(id)).cloned().unwrap_or_default();
        let mut runs = Vec::new();
        let mut after = Vec::new();
        let mut size = None;
        for run in p.children("run") {
            let chars = run.attr("charPrIDRef").and_then(|id| self.chars.get(id)).cloned().unwrap_or_default();
            if size.is_none() && chars.size > 0.0 {
                size = Some(chars.size);
            }
            for item in run.elements() {
                if !self.budget.goes_on() {
                    break;
                }
                self.item(item, &chars, &mut runs, &mut after, depth);
            }
        }
        let text = runs.iter().any(|r: &Value| r.get("k").and_then(Value::as_str) != Some("br"));
        let mut block = Map::new();
        block.insert("t".into(), "p".into());
        if let Some(align) = shape.align {
            block.insert("align".into(), align.into());
        }
        for (key, value) in [("ml", shape.left), ("indent", shape.indent), ("before", shape.before), ("after", shape.after), ("line", shape.line), ("size", size)] {
            if let Some(value) = value {
                block.insert(key.into(), value.into());
            }
        }
        if let Some((kind, id, level)) = &shape.heading {
            if kind == "OUTLINE" && *level < 6 {
                block.insert("level".into(), (level + 1).into());
            }
            if text {
                if let Some(label) = self.label(kind, id, *level) {
                    block.insert("list".into(), label.into());
                    block.insert("listLevel".into(), (*level).into());
                }
            }
        }
        // The runs are paid for; what holds them goes in even when it spends the last.
        self.budget.charge(object(&block));
        block.insert("runs".into(), runs.into());
        // A paragraph that only holds a table or a drawn box gives nothing of its own.
        if text || after.is_empty() {
            out.push(Value::Object(block));
        }
        out.append(&mut after);
    }

    /// One thing in a run, with the caption it has.
    fn item(&mut self, node: &Node, chars: &CharShape, runs: &mut Vec<Value>, after: &mut Vec<Value>, depth: usize) {
        let caption = node.child("caption");
        let list = caption.and_then(|c| c.child("subList"));
        let above = caption.is_some_and(|c| c.attr("side") == Some("TOP"));
        if let Some(list) = list.filter(|_| above) {
            self.paragraphs(list, after, depth + 1);
        }
        self.thing(node, chars, runs, after, depth);
        if let Some(list) = list.filter(|_| !above) {
            self.paragraphs(list, after, depth + 1);
        }
    }

    /// The text and the pictures in a drawn shape; a group has several.
    fn shape(&mut self, node: &Node, chars: &CharShape, runs: &mut Vec<Value>, after: &mut Vec<Value>, depth: usize) {
        for kid in node.elements() {
            match kid.name.as_str() {
                "subList" => self.paragraphs(kid, after, depth + 1),
                "pic" => self.item(kid, chars, runs, after, depth),
                name if name == "drawText" || SHAPES.contains(&name) => self.shape(kid, chars, runs, after, depth),
                _ => {}
            }
        }
    }

    fn thing(&mut self, node: &Node, chars: &CharShape, runs: &mut Vec<Value>, after: &mut Vec<Value>, depth: usize) {
        let text = |t: &str| {
            let mut run = chars.run.clone();
            run.insert("k".into(), "text".into());
            run.insert("text".into(), t.into());
            Value::Object(run)
        };
        match node.name.as_str() {
            "t" => {
                for kid in &node.kids {
                    let run = match kid.name.as_str() {
                        "#" => text(&kid.text),
                        "tab" => json!({"k": "tab"}),
                        "lineBreak" => json!({"k": "br"}),
                        "nbSpace" => text("\u{a0}"),
                        "fwSpace" => text("\u{3000}"),
                        "hyphen" => text("\u{ad}"),
                        _ => continue,
                    };
                    if !self.budget.put(runs, run) {
                        break;
                    }
                }
            }
            "secPr" => self.section(node),
            "tbl" => self.table(node, after, depth),
            "equation" => {
                let script = node.child("script").map(Node::all_text).unwrap_or_default();
                self.budget.put(runs, json!({"k": "eq", "text": script}));
            }
            "pic" => {
                let size = node.child("sz").or_else(|| node.child("curSz"));
                let (w, h) = (size.and_then(|s| s.num("width")).map(px), size.and_then(|s| s.num("height")).map(px));
                let part = node.find("img").and_then(|i| i.attr("binaryItemIDRef")).and_then(|id| self.media.get(id));
                let run = match part.filter(|p| drawable(p)) {
                    Some(part) => json!({"k": "img", "part": part, "w": w, "h": h}),
                    None => json!({"k": "mark", "label": "picture", "w": w, "h": h}),
                };
                self.budget.put(runs, run);
            }
            "ctrl" => {
                for ctrl in node.elements() {
                    match ctrl.name.as_str() {
                        // The first of a section is the one shown.
                        "header" if self.header.is_some() => {}
                        "footer" if self.footer.is_some() => {}
                        "header" | "footer" => {
                            let mut blocks = Vec::new();
                            if let Some(list) = ctrl.child("subList") {
                                self.paragraphs(list, &mut blocks, depth + 1);
                            }
                            let slot = if ctrl.name == "header" { &mut self.header } else { &mut self.footer };
                            slot.get_or_insert(blocks);
                        }
                        "footNote" | "endNote" => {
                            let mut blocks = Vec::new();
                            if let Some(list) = ctrl.child("subList") {
                                self.paragraphs(list, &mut blocks, depth + 1);
                            }
                            let n = self.notes.len() + 1;
                            let note = json!({"n": n});
                            self.budget.charge(weigh(&note));
                            self.notes.push(with(note, "blocks", blocks));
                            self.budget.put(runs, json!({"k": "note", "n": n}));
                        }
                        // The number in a caption. A note's is shown with the note, a page's nowhere.
                        "autoNum" if matches!(ctrl.attr("numType"), Some("TABLE" | "PICTURE" | "EQUATION")) => {
                            let format = ctrl.child("autoNumFormat");
                            let written = |key: &str| format.and_then(|f| f.attr(key)).unwrap_or("");
                            let n = numeral(ctrl.num("num").unwrap_or(1.0) as u64, numbered(format.and_then(|f| f.attr("type"))));
                            self.budget.put(runs, text(&format!("{}{n}{}", written("prefixChar"), written("suffixChar"))));
                        }
                        _ => {}
                    }
                }
            }
            "chart" => {
                self.budget.put(runs, json!({"k": "mark", "label": "chart"}));
            }
            "ole" | "video" => {
                self.budget.put(runs, json!({"k": "mark", "label": "object"}));
            }
            name if SHAPES.contains(&name) => {
                let before = (runs.len(), after.len());
                self.shape(node, chars, runs, after, depth);
                if (runs.len(), after.len()) == before {
                    self.budget.put(runs, json!({"k": "mark", "label": "drawing"}));
                }
            }
            _ => {}
        }
    }

    fn section(&mut self, sec: &Node) {
        if let Some(id) = sec.attr("outlineShapeIDRef") {
            self.outline = id.to_string();
        }
        let Some(page) = sec.child("pagePr") else { return };
        let margin = page.child("margin");
        let m = |key: &str| margin.and_then(|m| m.num(key)).unwrap_or(0.0).clamp(0.0, 1e6);
        let size = |key: &str, other: f64| px(page.num(key).filter(|v| (1000.0..1e6).contains(v)).unwrap_or(other));
        // Text starts under the header's band, which lies inside the top margin's edge.
        self.page = Some(json!({
            "width": size("width", 59528.0),
            "height": size("height", 84189.0),
            "left": px(m("left")), "right": px(m("right")),
            "top": px(m("top") + m("header")), "bottom": px(m("bottom") + m("footer")),
        }));
    }

    fn table(&mut self, tbl: &Node, out: &mut Vec<Value>, depth: usize) {
        if depth > 8 {
            self.budget.put(out, json!({"t": "p", "runs": [{"k": "mark", "label": "table"}]}));
            return;
        }
        let mut widths: Vec<f64> = Vec::new();
        let mut rows = Vec::new();
        for tr in tbl.children("tr") {
            if !self.budget.goes_on() {
                break;
            }
            let mut cells = Vec::new();
            let mut header = false;
            for tc in tr.children("tc") {
                if !self.budget.goes_on() {
                    break;
                }
                header |= tc.attr("header") == Some("1");
                let span = |key: &str| tc.child("cellSpan").and_then(|s| s.num(key)).unwrap_or(1.0).clamp(1.0, 1000.0) as usize;
                let colspan = span("colSpan");
                let column = tc.child("cellAddr").and_then(|a| a.num("colAddr")).unwrap_or(0.0).clamp(0.0, 200.0) as usize;
                if colspan == 1 {
                    if widths.len() <= column {
                        widths.resize(column + 1, 0.0);
                    }
                    if let (Some(slot), Some(w)) = (widths.get_mut(column), tc.child("cellSz").and_then(|s| s.num("width"))) {
                        *slot = px(w);
                    }
                }
                let mut blocks = Vec::new();
                let list = tc.child("subList");
                if let Some(list) = list {
                    self.paragraphs(list, &mut blocks, depth + 1);
                }
                let valign = list.and_then(|l| l.attr("vertAlign")).map(|v| match v {
                    "CENTER" => "middle",
                    "BOTTOM" => "bottom",
                    _ => "top",
                });
                let bg = tc.attr("borderFillIDRef").and_then(|id| self.fills.get(id));
                let cell = json!({"colspan": colspan, "rowspan": span("rowSpan"), "bg": bg, "valign": valign});
                self.budget.charge(weigh(&cell));
                cells.push(with(cell, "blocks", blocks));
            }
            let row = json!({"header": header});
            self.budget.charge(weigh(&row));
            rows.push(with(row, "cells", cells));
        }
        let table = json!({"t": "table", "widths": widths});
        self.budget.charge(weigh(&table));
        out.push(with(table, "rows", rows));
    }
}

pub fn read(package: &mut Package) -> Result<Value, Refused> {
    if let Some(manifest) = package.xml("META-INF/manifest.xml")? {
        if manifest.find("encryption-data").is_some() {
            return Err(Refused::Encrypted);
        }
    }
    let mut reader = Reader::new(package.budget());
    if let Some(head) = package.xml("Contents/header.xml")? {
        reader.read_head(&head);
    }
    if let Some(content) = package.xml("Contents/content.hpf")? {
        for item in content.child("manifest").into_iter().flat_map(Node::elements).take(5000) {
            if let (Some(id), Some(href)) = (item.attr("id"), item.attr("href")) {
                // Only an entry of the zip: from the root, or from Contents/.
                let inner = format!("Contents/{href}");
                if package.has(href) {
                    reader.media.insert(id.to_string(), href.to_string());
                } else if package.has(&inner) {
                    reader.media.insert(id.to_string(), inner);
                }
            }
        }
    }
    // Each under the name it has in the zip: "section1" and "section01" are two entries.
    let mut parts: Vec<(u32, String)> = package
        .names()
        .filter_map(|n| Some((n.strip_prefix("Contents/section")?.strip_suffix(".xml")?.parse().ok()?, n.to_string())))
        .collect();
    parts.sort_unstable();
    if parts.is_empty() {
        return Err(Refused::Broken);
    }
    if parts.len() > SECTIONS_MAX {
        reader.budget.cut();
    }
    let mut sections = Vec::new();
    for (_, part) in parts.into_iter().take(SECTIONS_MAX) {
        if !reader.budget.goes_on() {
            break;
        }
        let root = match package.need(&part) {
            Err(Refused::TooLarge) if !sections.is_empty() => {
                reader.budget.cut();
                break;
            }
            read => read?,
        };
        let mut blocks = Vec::new();
        reader.paragraphs(&root, &mut blocks, 0);
        let page = reader.page.clone().unwrap_or_else(|| {
            json!({"width": px(59528.0), "height": px(84189.0), "left": px(8504.0), "right": px(8504.0), "top": px(9920.0), "bottom": px(8504.0)})
        });
        let section = with(with(json!({"page": page}), "header", reader.header.take()), "footer", reader.footer.take());
        sections.push(with(section, "blocks", blocks));
    }
    let doc = json!({"type": "doc", "size": 10.0, "truncated": reader.budget.partial()});
    Ok(with(with(doc, "sections", sections), "notes", reader.notes))
}
