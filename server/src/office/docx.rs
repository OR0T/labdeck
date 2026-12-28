//! Word documents: the body's paragraphs and tables with what their styles and numbering say,
//! each section's page, header and footer, and the notes.

use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

use serde_json::{json, Map, Value};

use super::budget::{object, weigh, Budget};
use super::color::{self, Theme};
use super::package::{drawable, Package, Rels};
use super::xml::Node;
use super::Refused;

const SECTIONS_MAX: usize = 100;
/// What a page break inside a paragraph adds: the paragraph's own look, written out again.
const SPLIT_BYTES: usize = 4096;

/// Run properties laid over one another: style, then direct formatting.
#[derive(Clone, Default)]
struct RunLook {
    flags: BTreeMap<&'static str, bool>,
    size: Option<f64>,
    color: Option<String>,
    bg: Option<String>,
    font: Option<String>,
    east: Option<String>,
    vert: Option<&'static str>,
}

#[derive(Clone, Default)]
struct ParaLook {
    align: Option<&'static str>,
    left: Option<f64>,
    first: Option<f64>,
    before: Option<f64>,
    after: Option<f64>,
    line: Option<f64>,
    level: Option<u8>,
    num: Option<(String, usize)>,
}

#[derive(Default)]
struct Style {
    name: String,
    based: Option<String>,
    para: ParaLook,
    run: RunLook,
}

struct Level {
    start: u64,
    format: String,
    text: String,
    para: ParaLook,
    font: Option<String>,
}

/// A part with notes, and where in it each id stands.
type NotePart = (Rc<Node>, HashMap<String, usize>);

struct Reader {
    styles: HashMap<String, Style>,
    default_para: ParaLook,
    default_run: RunLook,
    default_style: Option<String>,
    abstracts: HashMap<String, HashMap<usize, Level>>,
    nums: HashMap<String, (String, HashMap<usize, u64>)>,
    counters: HashMap<String, Vec<u64>>,
    theme: Theme,
    rels: Rc<Rels>,
    notes: HashMap<String, (usize, Value)>,
    note_parts: HashMap<&'static str, NotePart>,
    note_order: Vec<String>,
    /// For each open field, whether its instruction is still being read.
    field: Vec<bool>,
    budget: Budget,
    in_note: bool,
}

/// Twips to CSS pixels.
fn px(twips: f64) -> f64 {
    (twips / 15.0 * 100.0).round() / 100.0
}

fn val<'a>(node: &'a Node, name: &str) -> Option<&'a str> {
    node.child(name)?.attr("val")
}

fn toggle(node: &Node, name: &str) -> Option<bool> {
    let child = node.child(name)?;
    Some(!matches!(child.attr("val"), Some("0" | "false" | "none" | "off")))
}

/// A font name safe to put in a style, and short.
pub fn face(name: &str) -> String {
    name.chars().filter(|c| !matches!(c, '"' | '\'' | '\\' | ';' | '{' | '}' | '<' | '>')).take(64).collect()
}

impl Reader {
    fn new(rels: Rc<Rels>, budget: Budget) -> Reader {
        Reader {
            styles: HashMap::new(),
            default_para: ParaLook::default(),
            default_run: RunLook::default(),
            default_style: None,
            abstracts: HashMap::new(),
            nums: HashMap::new(),
            counters: HashMap::new(),
            theme: Theme::default(),
            rels,
            notes: HashMap::new(),
            note_parts: HashMap::new(),
            note_order: Vec::new(),
            field: Vec::new(),
            budget,
            in_note: false,
        }
    }

    fn run_look(&self, look: &mut RunLook, rpr: &Node) {
        for (tag, key) in [("b", "b"), ("i", "i"), ("u", "u"), ("strike", "s"), ("caps", "caps"), ("vanish", "hidden")] {
            if let Some(v) = toggle(rpr, tag) {
                look.flags.insert(key, v);
            }
        }
        if let Some(v) = val(rpr, "sz").and_then(|v| v.parse::<f64>().ok()) {
            look.size = Some(v / 2.0);
        }
        if let Some(c) = rpr.child("color") {
            let themed = c.attr("themeColor").and_then(|n| {
                let n = match n {
                    "text1" | "dark1" => "dk1",
                    "text2" | "dark2" => "dk2",
                    "background1" | "light1" => "lt1",
                    "background2" | "light2" => "lt2",
                    "hyperlink" => "hlink",
                    other => other,
                };
                self.theme.colors.get(n).map(|c| color::css(*c, 1.0))
            });
            look.color = c.attr("val").and_then(color::hex).map(|c| color::css(c, 1.0)).or(themed);
        }
        if let Some(h) = val(rpr, "highlight") {
            look.bg = highlight(h);
        }
        if let Some(fill) = rpr.child("shd").and_then(|s| s.attr("fill")).and_then(color::hex) {
            look.bg = Some(color::css(fill, 1.0));
        }
        if let Some(f) = rpr.child("rFonts") {
            let themed = |key: &str, at: usize| {
                let name = f.attr(key)?;
                let pair = if name.starts_with("major") { &self.theme.major } else { &self.theme.minor };
                pair.get(at).cloned()
            };
            if let Some(name) = f.attr("ascii").map(str::to_string).or_else(|| themed("asciiTheme", 0)) {
                look.font = Some(face(&name));
            }
            if let Some(name) = f.attr("eastAsia").map(str::to_string).or_else(|| themed("eastAsiaTheme", 1)) {
                look.east = Some(face(&name));
            }
        }
        match val(rpr, "vertAlign") {
            Some("superscript") => look.vert = Some("sup"),
            Some("subscript") => look.vert = Some("sub"),
            Some(_) => look.vert = None,
            None => {}
        }
    }

    fn para_look(look: &mut ParaLook, ppr: &Node) {
        if let Some(a) = val(ppr, "jc") {
            look.align = Some(match a {
                "center" => "center",
                "right" | "end" => "right",
                "both" | "distribute" => "justify",
                _ => "left",
            });
        }
        if let Some(ind) = ppr.child("ind") {
            if let Some(v) = ind.num("left").or_else(|| ind.num("start")) {
                look.left = Some(px(v));
            }
            if let Some(v) = ind.num("firstLine") {
                look.first = Some(px(v));
            }
            if let Some(v) = ind.num("hanging") {
                look.first = Some(-px(v));
            }
        }
        if let Some(s) = ppr.child("spacing") {
            if let Some(v) = s.num("before") {
                look.before = Some(px(v));
            }
            if let Some(v) = s.num("after") {
                look.after = Some(px(v));
            }
            if let Some(v) = s.num("line") {
                if matches!(s.attr("lineRule"), None | Some("auto")) {
                    look.line = Some((v / 240.0 * 100.0).round() / 100.0);
                }
            }
        }
        if let Some(v) = val(ppr, "outlineLvl").and_then(|v| v.parse::<u8>().ok()) {
            look.level = (v < 6).then(|| v + 1);
        }
        if let Some(num) = ppr.child("numPr") {
            let level = val(num, "ilvl").and_then(|v| v.parse().ok()).unwrap_or(0usize).min(8);
            if let Some(id) = val(num, "numId") {
                look.num = Some((id.to_string(), level));
            } else if let Some((_, l)) = &mut look.num {
                *l = level;
            }
        }
    }

    fn read_styles(&mut self, root: &Node) {
        if let Some(rpr) = root.path(&["docDefaults", "rPrDefault", "rPr"]) {
            let mut look = RunLook::default();
            self.run_look(&mut look, rpr);
            self.default_run = look;
        }
        if let Some(ppr) = root.path(&["docDefaults", "pPrDefault", "pPr"]) {
            Self::para_look(&mut self.default_para, ppr);
        }
        for node in root.children("style").take(5000) {
            let Some(id) = node.attr("styleId") else { continue };
            let mut style = Style {
                name: val(node, "name").unwrap_or("").to_ascii_lowercase(),
                based: val(node, "basedOn").map(str::to_string),
                ..Style::default()
            };
            if let Some(ppr) = node.child("pPr") {
                Self::para_look(&mut style.para, ppr);
            }
            if let Some(rpr) = node.child("rPr") {
                self.run_look(&mut style.run, rpr);
            }
            if node.attr("type") == Some("paragraph") && node.on("default") {
                self.default_style = Some(id.to_string());
            }
            self.styles.insert(id.to_string(), style);
        }
    }

    /// A style and what it is based on, the base first.
    fn chain(&self, id: Option<&str>) -> Vec<&Style> {
        let mut out = Vec::new();
        let mut next = id;
        while let Some(style) = next.and_then(|id| self.styles.get(id)) {
            out.push(style);
            next = style.based.as_deref();
            if out.len() > 16 {
                break;
            }
        }
        out.reverse();
        out
    }

    fn read_numbering(&mut self, root: &Node) {
        for a in root.children("abstractNum").take(2000) {
            let Some(id) = a.attr("abstractNumId") else { continue };
            let levels = a
                .children("lvl")
                .take(9)
                .map(|l| {
                    let mut para = ParaLook::default();
                    if let Some(ppr) = l.child("pPr") {
                        Self::para_look(&mut para, ppr);
                    }
                    let level = Level {
                        start: val(l, "start").and_then(|v| v.parse().ok()).unwrap_or(1),
                        format: val(l, "numFmt").unwrap_or("decimal").to_string(),
                        text: val(l, "lvlText").unwrap_or("").chars().take(40).collect(),
                        font: l.child("rPr").and_then(|r| r.child("rFonts")).and_then(|f| f.attr("ascii")).map(str::to_string),
                        para,
                    };
                    (l.num("ilvl").unwrap_or(0.0) as usize, level)
                })
                .collect();
            self.abstracts.insert(id.to_string(), levels);
        }
        for num in root.children("num").take(5000) {
            let (Some(id), Some(of)) = (num.attr("numId"), val(num, "abstractNumId")) else { continue };
            let starts = num
                .children("lvlOverride")
                .take(9)
                .filter_map(|o| Some((o.num("ilvl")? as usize, val(o, "startOverride")?.parse().ok()?)))
                .collect();
            self.nums.insert(id.to_string(), (of.to_string(), starts));
        }
    }

    /// The label of the next item of a list, and the level's indents.
    fn number(&mut self, num: &str, level: usize) -> Option<(String, ParaLook)> {
        let (of, starts) = self.nums.get(num)?;
        let levels = self.abstracts.get(of)?;
        let this = levels.get(&level)?;
        let start = |l: usize| starts.get(&l).copied().or_else(|| levels.get(&l).map(|l| l.start)).unwrap_or(1);
        let counts = self.counters.entry(if starts.is_empty() { of.clone() } else { format!("n{num}") }).or_default();
        while counts.len() <= level {
            let l = counts.len();
            counts.push(start(l).saturating_sub(1));
        }
        counts.truncate(level + 1);
        if let Some(c) = counts.get_mut(level) {
            *c = c.saturating_add(1);
        }
        let label = if this.format == "bullet" {
            match this.text.as_str() {
                "o" => "◦".into(),
                text => super::bullet(text, this.font.as_deref()),
            }
        } else if this.format == "none" {
            String::new()
        } else {
            let mut label = this.text.clone();
            for l in 0..=level {
                let format = levels.get(&l).map_or("decimal", |l| l.format.as_str());
                let count = counts.get(l).copied().unwrap_or(1);
                label = label.replacen(&format!("%{}", l + 1), &numeral(count, format), 1);
            }
            label
        };
        Some((label, this.para.clone()))
    }

    fn blocks(&mut self, holder: &Node, out: &mut Vec<Value>, depth: usize) {
        for node in holder.elements() {
            match node.name.as_str() {
                "p" => self.paragraph(node, out, depth),
                "tbl" => self.table(node, out, depth),
                "sdt" | "sdtContent" | "customXml" | "ins" | "moveTo" | "smartTag" => self.blocks(node, out, depth),
                "altChunk" => {
                    self.budget.put(out, json!({"t": "p", "runs": [{"k": "mark", "label": "object"}]}));
                }
                _ => {}
            }
        }
    }

    fn paragraph(&mut self, p: &Node, out: &mut Vec<Value>, depth: usize) {
        if !self.budget.goes_on() {
            return;
        }
        let ppr = p.child("pPr");
        let style_id = ppr.and_then(|p| val(p, "pStyle")).map(str::to_string).or_else(|| self.default_style.clone());
        let mut para = self.default_para.clone();
        let mut run = self.default_run.clone();
        let mut heading = None;
        for style in self.chain(style_id.as_deref()) {
            overlay_para(&mut para, &style.para);
            overlay_run(&mut run, &style.run);
            if let Some(n) = style.name.strip_prefix("heading ").and_then(|n| n.parse::<u8>().ok()) {
                heading = Some(n.clamp(1, 6));
            } else if style.name == "title" {
                heading = Some(1);
            }
        }
        if let Some(ppr) = ppr {
            Self::para_look(&mut para, ppr);
        }
        let mut list = None;
        if let Some((num, level)) = para.num.clone() {
            if let Some((label, indents)) = self.number(&num, level) {
                if ppr.and_then(|p| p.child("ind")).is_none() {
                    para.left = indents.left.or(para.left);
                    para.first = indents.first.or(para.first);
                }
                list = Some((label, level));
            }
        }
        if ppr.and_then(|p| toggle(p, "pageBreakBefore")) == Some(true) {
            self.budget.put(out, json!({"t": "break"}));
        }
        let mut runs = Vec::new();
        let mut after = Vec::new();
        self.runs(p, &run, None, &mut runs, &mut after, depth);
        let mut block = Map::new();
        block.insert("t".into(), "p".into());
        if let Some(level) = para.level.or(heading) {
            block.insert("level".into(), level.into());
        }
        if let Some(align) = para.align {
            block.insert("align".into(), align.into());
        }
        for (key, value) in [("ml", para.left), ("indent", para.first), ("before", para.before), ("after", para.after), ("line", para.line)] {
            if let Some(value) = value {
                block.insert(key.into(), value.into());
            }
        }
        if let Some((label, level)) = list {
            block.insert("list".into(), label.into());
            block.insert("listLevel".into(), level.into());
        }
        if let Some(size) = run.size {
            block.insert("size".into(), size.into());
        }
        // The runs are paid for. What holds them goes in even when it spends the last of the
        // budget, so that a paragraph cut short is still seen.
        self.budget.charge(object(&block));
        block.insert("runs".into(), runs.into());
        out.push(Value::Object(block));
        out.append(&mut after);
        if depth == 0 && ppr.and_then(|p| p.child("sectPr")).is_some() {
            self.budget.put(out, json!({"t": "section"}));
        }
    }

    /// The runs of a paragraph, or of what stands in one. `after` takes the blocks of text boxes.
    fn runs(&mut self, holder: &Node, base: &RunLook, href: Option<&str>, runs: &mut Vec<Value>, after: &mut Vec<Value>, depth: usize) {
        for node in holder.elements() {
            match node.name.as_str() {
                "r" => self.run(node, base, href, runs, after, depth),
                "hyperlink" => {
                    let link = node.attr("r:id").and_then(|id| self.rels.get(id)).filter(|r| r.external).and_then(|r| web_link(&r.target));
                    self.runs(node, base, link.as_deref(), runs, after, depth);
                }
                "ins" | "moveTo" | "smartTag" | "sdt" | "sdtContent" | "fldSimple" | "customXml" | "dir" | "bdo" => {
                    self.runs(node, base, href, runs, after, depth);
                }
                "oMath" | "oMathPara" => {
                    self.budget.put(runs, json!({"k": "eq", "text": node.all_text()}));
                }
                _ => {}
            }
        }
    }

    fn run(&mut self, node: &Node, base: &RunLook, href: Option<&str>, runs: &mut Vec<Value>, after: &mut Vec<Value>, depth: usize) {
        if !self.budget.goes_on() {
            return;
        }
        let mut look = base.clone();
        if let Some(rpr) = node.child("rPr") {
            for style in self.chain(val(rpr, "rStyle")) {
                overlay_run(&mut look, &style.run);
            }
            self.run_look(&mut look, rpr);
        }
        if look.flags.get("hidden") == Some(&true) {
            return;
        }
        for piece in node.elements() {
            if piece.name == "fldChar" {
                match piece.attr("fldCharType") {
                    Some("begin") => self.field.push(true),
                    Some("separate") => {
                        if let Some(f) = self.field.last_mut() {
                            *f = false;
                        }
                    }
                    Some("end") => {
                        self.field.pop();
                    }
                    _ => {}
                }
                continue;
            }
            // Of a field in the instruction of another, not even the result is part of the text.
            if self.field.contains(&true) {
                continue;
            }
            let run = match piece.name.as_str() {
                "t" => text_run(&piece.all_text(), &look, href),
                "tab" => json!({"k": "tab"}),
                "br" | "cr" if piece.attr("type") == Some("page") => {
                    self.budget.charge(SPLIT_BYTES);
                    json!({"k": "pagebreak"})
                }
                "br" | "cr" => json!({"k": "br"}),
                "noBreakHyphen" => text_run("\u{2011}", &look, href),
                "sym" => {
                    let c = piece.attr("char").and_then(|c| u32::from_str_radix(c, 16).ok()).and_then(char::from_u32);
                    let c = c.filter(|c| !('\u{e000}'..'\u{f900}').contains(c)).unwrap_or('•');
                    text_run(c.encode_utf8(&mut [0; 4]), &look, href)
                }
                "footnoteReference" | "endnoteReference" => match self.note(&piece.name, piece.attr("id"), depth) {
                    Some(n) => json!({"k": "note", "n": n}),
                    None => continue,
                },
                "drawing" | "pict" | "object" => match self.drawing(piece, after, depth) {
                    Some(run) => run,
                    None => continue,
                },
                _ => continue,
            };
            if !self.budget.put(runs, run) {
                break;
            }
        }
    }

    /// The run a drawing leaves; a text box or a group leaves none and gives its blocks to `after`.
    fn drawing(&mut self, node: &Node, after: &mut Vec<Value>, depth: usize) -> Option<Value> {
        let mut pieces = Vec::new();
        drawn(node, &mut pieces);
        if pieces.len() > 1 || pieces.iter().any(|p| p.name == "txbxContent") {
            for piece in pieces {
                if !self.budget.goes_on() {
                    break;
                }
                if piece.name != "txbxContent" {
                    // Its size is in the measure of the group, so it is shown in its own.
                    let run = self.picture(piece, None, None, "");
                    self.budget.put(after, json!({"t": "p", "runs": [run]}));
                } else if depth < 4 {
                    self.blocks(piece, after, depth + 1);
                }
            }
            return None;
        }
        let extent = node.find("extent");
        let emu = |key: &str| extent.and_then(|e| e.num(key)).map(|v| (v / 9525.0 * 100.0).round() / 100.0);
        let alt = node.find("docPr").and_then(|d| d.attr("descr")).unwrap_or("").chars().take(300).collect::<String>();
        let (mut width, mut height) = (emu("cx"), emu("cy"));
        // An old VML picture says its size in its style, in points.
        if let Some(style) = node.find("shape").and_then(|s| s.attr("style")) {
            for (key, value) in style.split(';').filter_map(|rule| rule.split_once(':')) {
                let value = value.trim().strip_suffix("pt").and_then(|v| v.parse::<f64>().ok()).map(|v| (v * 4.0 / 3.0).round());
                match key.trim() {
                    "width" => width = width.or(value),
                    "height" => height = height.or(value),
                    _ => {}
                }
            }
        }
        Some(self.picture(node, width, height, &alt))
    }

    /// The picture in a drawing, or the mark of what is not drawn.
    fn picture(&self, node: &Node, width: Option<f64>, height: Option<f64>, alt: &str) -> Value {
        let picture = node
            .find("blip")
            .and_then(|b| b.attr("r:embed").or_else(|| b.attr("r:link")))
            .or_else(|| node.find("imagedata").and_then(|i| i.attr("r:id")));
        let label = match picture.map(|id| self.rels.get(id)) {
            Some(Some(rel)) if rel.external => "linked",
            Some(Some(rel)) if drawable(&rel.target) => {
                return json!({"k": "img", "part": rel.target, "w": width, "h": height, "alt": alt});
            }
            Some(_) => "picture",
            None if node.find("chart").is_some() => "chart",
            None if node.find("relIds").is_some() => "diagram",
            None if node.name == "object" => "object",
            None => "drawing",
        };
        json!({"k": "mark", "label": label, "w": width, "h": height, "alt": alt})
    }

    /// The number a note reference shows, reading the note the first time.
    fn note(&mut self, tag: &str, id: Option<&str>, depth: usize) -> Option<usize> {
        if self.in_note {
            return None;
        }
        let kind = if tag == "footnoteReference" { "footnote" } else { "endnote" };
        let key = format!("{kind}{}", id?);
        if let Some((n, _)) = self.notes.get(&key) {
            return Some(*n);
        }
        let (root, places) = self.note_parts.get(kind)?;
        let at = *places.get(id?)?;
        let root = root.clone();
        let note = root.kids.get(at)?;
        let mut blocks = Vec::new();
        self.in_note = true;
        self.blocks(note, &mut blocks, depth + 1);
        self.in_note = false;
        let n = self.note_order.len() + 1;
        self.note_order.push(key.clone());
        let note = json!({"n": n});
        self.budget.charge(weigh(&note));
        self.notes.insert(key, (n, with(note, "blocks", blocks)));
        Some(n)
    }

    fn table(&mut self, tbl: &Node, out: &mut Vec<Value>, depth: usize) {
        if depth > 8 {
            self.budget.put(out, json!({"t": "p", "runs": [{"k": "mark", "label": "table"}]}));
            return;
        }
        if !self.budget.goes_on() {
            return;
        }
        let widths: Vec<f64> = tbl.child("tblGrid").map(|g| g.children("gridCol").take(200).map(|c| px(c.num("w").unwrap_or(0.0))).collect()).unwrap_or_default();
        let borderless = tbl
            .path(&["tblPr", "tblBorders"])
            .is_some_and(|b| b.elements().all(|e| matches!(e.attr("val"), Some("nil" | "none"))));
        // For each grid column, the row and cell a vertical merge started at.
        let mut open: HashMap<usize, (usize, usize)> = HashMap::new();
        let mut rows: Vec<(bool, Vec<Value>)> = Vec::new();
        let mut list = Vec::new();
        flatten(tbl, "tr", &mut list, 0);
        for tr in list {
            if !self.budget.goes_on() {
                break;
            }
            let header = tr.child("trPr").and_then(|p| toggle(p, "tblHeader")) == Some(true);
            let mut column = tr.path(&["trPr", "gridBefore"]).and_then(|g| g.num("val")).unwrap_or(0.0).clamp(0.0, 200.0) as usize;
            let mut cells = Vec::new();
            let mut tcs = Vec::new();
            flatten(tr, "tc", &mut tcs, 0);
            for tc in tcs {
                if !self.budget.goes_on() {
                    break;
                }
                let tcpr = tc.child("tcPr");
                let span = tcpr.and_then(|p| val(p, "gridSpan")).and_then(|v| v.parse::<usize>().ok()).unwrap_or(1).clamp(1, 200);
                let merge = tcpr.and_then(|p| p.child("vMerge")).map(|m| m.attr("val") == Some("restart"));
                if merge == Some(false) {
                    let above = open.get(&column).and_then(|(r, c)| rows.get_mut(*r)?.1.get_mut(*c));
                    if let Some(rowspan) = above.and_then(|cell| cell.get_mut("rowspan")) {
                        *rowspan = (rowspan.as_u64().unwrap_or(1) + 1).into();
                        column = column.saturating_add(span);
                        continue;
                    }
                }
                if merge == Some(true) {
                    open.insert(column, (rows.len(), cells.len()));
                } else {
                    open.remove(&column);
                }
                let mut blocks = Vec::new();
                self.blocks(tc, &mut blocks, depth + 1);
                let bg = tcpr.and_then(|p| p.child("shd")).and_then(|s| s.attr("fill")).and_then(color::hex).map(|c| color::css(c, 1.0));
                let valign = tcpr.and_then(|p| val(p, "vAlign")).map(|v| match v {
                    "center" => "middle",
                    "bottom" => "bottom",
                    _ => "top",
                });
                let cell = json!({"colspan": span, "rowspan": 1, "bg": bg, "valign": valign});
                self.budget.charge(weigh(&cell));
                cells.push(with(cell, "blocks", blocks));
                column = column.saturating_add(span);
            }
            self.budget.charge(weigh(&json!({"header": header})));
            rows.push((header, cells));
        }
        let align = tbl.path(&["tblPr", "jc"]).and_then(|j| j.attr("val"));
        let table = json!({"t": "table", "widths": widths, "align": align, "borderless": borderless});
        self.budget.charge(weigh(&table));
        let rows = rows.into_iter().map(|(header, cells)| with(json!({"header": header}), "cells", cells)).collect::<Vec<_>>();
        out.push(with(table, "rows", rows));
    }
}

/// An object with something large that is already paid for put in it. `json!` would copy it: it
/// makes a value of a reference to what it is given.
pub fn with(mut value: Value, key: &str, large: impl Into<Value>) -> Value {
    if let Some(object) = value.as_object_mut() {
        object.insert(key.into(), large.into());
    }
    value
}

/// The rows of a table or cells of a row, through the wrappers that may stand between.
fn flatten<'a>(holder: &'a Node, name: &str, out: &mut Vec<&'a Node>, depth: usize) {
    for node in holder.elements() {
        if node.name == name {
            out.push(node);
        } else if depth < 8 && matches!(node.name.as_str(), "sdt" | "sdtContent" | "customXml" | "ins") {
            flatten(node, name, out, depth + 1);
        }
    }
}

/// The text boxes and the pictures of a drawing, in order: a group has several.
fn drawn<'a>(node: &'a Node, out: &mut Vec<&'a Node>) {
    for kid in node.elements() {
        if kid.name == "txbxContent" || kid.child("blip").is_some() || kid.child("imagedata").is_some() {
            out.push(kid);
        } else {
            drawn(kid, out);
        }
    }
}

fn overlay_run(look: &mut RunLook, over: &RunLook) {
    look.flags.extend(over.flags.iter().map(|(k, v)| (*k, *v)));
    look.size = over.size.or(look.size);
    look.color = over.color.clone().or_else(|| look.color.take());
    look.bg = over.bg.clone().or_else(|| look.bg.take());
    look.font = over.font.clone().or_else(|| look.font.take());
    look.east = over.east.clone().or_else(|| look.east.take());
    look.vert = over.vert.or(look.vert);
}

fn overlay_para(look: &mut ParaLook, over: &ParaLook) {
    look.align = over.align.or(look.align);
    look.left = over.left.or(look.left);
    look.first = over.first.or(look.first);
    look.before = over.before.or(look.before);
    look.after = over.after.or(look.after);
    look.line = over.line.or(look.line);
    look.level = over.level.or(look.level);
    look.num = over.num.clone().or_else(|| look.num.take());
}

fn highlight(name: &str) -> Option<String> {
    let hex = match name {
        "yellow" => "#ffff00",
        "green" => "#00ff00",
        "cyan" => "#00ffff",
        "magenta" => "#ff00ff",
        "blue" => "#0000ff",
        "red" => "#ff0000",
        "darkBlue" => "#000080",
        "darkCyan" => "#008080",
        "darkGreen" => "#008000",
        "darkMagenta" => "#800080",
        "darkRed" => "#800000",
        "darkYellow" => "#808000",
        "darkGray" => "#808080",
        "lightGray" => "#c0c0c0",
        "black" => "#000000",
        _ => return None,
    };
    Some(hex.to_string())
}

fn text_run(text: &str, look: &RunLook, href: Option<&str>) -> Value {
    let mut run = Map::new();
    run.insert("k".into(), "text".into());
    let text = if look.flags.get("caps") == Some(&true) { text.to_uppercase() } else { text.to_string() };
    run.insert("text".into(), text.into());
    for key in ["b", "i", "u", "s"] {
        if look.flags.get(key) == Some(&true) {
            run.insert(key.into(), true.into());
        }
    }
    if let Some(size) = look.size {
        run.insert("size".into(), size.into());
    }
    for (key, value) in [("color", &look.color), ("bg", &look.bg), ("font", &look.font), ("east", &look.east)] {
        if let Some(value) = value {
            run.insert(key.into(), value.clone().into());
        }
    }
    if let Some(vert) = look.vert {
        run.insert(vert.into(), true.into());
    }
    if let Some(href) = href {
        run.insert("href".into(), href.into());
    }
    Value::Object(run)
}

/// The address of a link a reader may follow: the web and mail, nothing else.
pub fn web_link(target: &str) -> Option<String> {
    let target = target.trim();
    let lower = target.to_ascii_lowercase();
    (["http://", "https://", "mailto:"].iter().any(|p| lower.starts_with(p)) && target.len() < 2000).then(|| target.to_string())
}

/// A count written as a list level asks.
pub fn numeral(n: u64, format: &str) -> String {
    const GANADA: [&str; 14] = ["가", "나", "다", "라", "마", "바", "사", "아", "자", "차", "카", "타", "파", "하"];
    const CHOSUNG: [&str; 14] = ["ㄱ", "ㄴ", "ㄷ", "ㄹ", "ㅁ", "ㅂ", "ㅅ", "ㅇ", "ㅈ", "ㅊ", "ㅋ", "ㅌ", "ㅍ", "ㅎ"];
    let cycle = |set: &[&str; 14]| set.get((n.max(1) - 1) as usize % 14).copied().unwrap_or("").to_string();
    let letters = |a: u8| {
        let n = n.max(1) - 1;
        std::iter::repeat_n(char::from(a + (n % 26) as u8), (n / 26 + 1).min(4) as usize).collect::<String>()
    };
    let roman = || {
        let mut n = n.min(3999);
        let mut out = String::new();
        for (v, s) in [(1000, "m"), (900, "cm"), (500, "d"), (400, "cd"), (100, "c"), (90, "xc"), (50, "l"), (40, "xl"), (10, "x"), (9, "ix"), (5, "v"), (4, "iv"), (1, "i")] {
            while n >= v {
                out.push_str(s);
                n -= v;
            }
        }
        out
    };
    match format {
        "lowerLetter" => letters(b'a'),
        "upperLetter" => letters(b'A'),
        "lowerRoman" => roman(),
        "upperRoman" => roman().to_uppercase(),
        "ganada" => cycle(&GANADA),
        "chosung" => cycle(&CHOSUNG),
        "decimalEnclosedCircle" | "decimalEnclosedCircleChinese" if (1..=20).contains(&n) => {
            char::from_u32(0x245F + n as u32).map(String::from).unwrap_or_default()
        }
        "decimalZero" => format!("{n:02}"),
        _ => n.to_string(),
    }
}

/// Splits the blocks at page breaks written inside paragraphs.
fn split_page_breaks(blocks: Vec<Value>) -> Vec<Value> {
    let mut out = Vec::with_capacity(blocks.len());
    for mut block in blocks {
        let breaks = block.get("runs").and_then(Value::as_array).is_some_and(|r| r.iter().any(is_page_break));
        if !breaks {
            out.push(block);
            continue;
        }
        let runs = match block.get_mut("runs").map(Value::take) {
            Some(Value::Array(runs)) => runs,
            _ => Vec::new(),
        };
        let mut piece = Vec::new();
        for run in runs.into_iter().map(Some).chain([None]) {
            let at_break = run.as_ref().is_none_or(is_page_break);
            if let Some(run) = run.as_ref().filter(|r| !is_page_break(r)) {
                piece.push(run.clone());
                continue;
            }
            if at_break && !piece.is_empty() {
                let mut part = block.as_object().cloned().unwrap_or_default();
                part.insert("runs".into(), std::mem::take(&mut piece).into());
                out.push(Value::Object(part));
                // A label belongs to the first piece only.
                if let Some(o) = block.as_object_mut() {
                    o.remove("list");
                }
            }
            if run.is_some() {
                out.push(json!({"t": "break"}));
            }
        }
    }
    out
}

fn is_page_break(run: &Value) -> bool {
    run.get("k").and_then(Value::as_str) == Some("pagebreak")
}

pub fn read(package: &mut Package) -> Result<Value, Refused> {
    let main = package.main("word/document.xml")?;
    let document = package.need(&main)?;
    let body = document.child("body").ok_or(Refused::Broken)?;
    let main_rels = package.rels(&main)?;
    let part = |kind: &str, usual: &str| main_rels.values().find(|r| r.kind == kind && !r.external).map_or_else(|| usual.to_string(), |r| r.target.clone());
    let mut reader = Reader::new(main_rels.clone(), package.budget());
    if let Some(theme) = package.xml(&part("theme", "word/theme/theme1.xml"))? {
        reader.theme = Theme::read(&theme);
    }
    if let Some(styles) = package.xml(&part("styles", "word/styles.xml"))? {
        reader.read_styles(&styles);
    }
    if let Some(numbering) = package.xml(&part("numbering", "word/numbering.xml"))? {
        reader.read_numbering(&numbering);
    }
    for (kind, name) in [("footnote", "word/footnotes.xml"), ("endnote", "word/endnotes.xml")] {
        if let Some(root) = package.xml(&part(&format!("{kind}s"), name))? {
            let mut places = HashMap::new();
            for (at, id) in root.kids.iter().enumerate().filter(|(_, n)| n.name == kind).filter_map(|(at, n)| Some((at, n.attr("id")?))) {
                places.entry(id.to_string()).or_insert(at);
            }
            reader.note_parts.insert(kind, (root, places));
        }
    }

    // The body in one run, each section closed by the marker its last paragraph leaves.
    let mut blocks = Vec::new();
    reader.blocks(body, &mut blocks, 0);
    let mut paragraphs = Vec::new();
    flatten(body, "p", &mut paragraphs, 0);
    let props: Vec<&Node> = paragraphs.iter().filter_map(|p| p.path(&["pPr", "sectPr"])).collect();
    let last = body.child("sectPr");

    let mut groups = Vec::new();
    let mut current = Vec::new();
    for block in blocks {
        if block.get("t").and_then(Value::as_str) != Some("section") {
            current.push(block);
        } else if groups.len() < SECTIONS_MAX {
            groups.push(std::mem::take(&mut current));
        }
    }
    groups.push(current);

    let count = groups.len();
    let mut sections: Vec<Value> = Vec::new();
    // The part each of the two shows now, and the section it was first written out in.
    let mut shown: HashMap<&str, String> = HashMap::new();
    let mut written: HashMap<(&str, String), usize> = HashMap::new();
    for (i, group) in groups.into_iter().enumerate() {
        let sect = if i + 1 == count { last } else { props.get(i).copied() };
        let size = sect.and_then(|s| s.child("pgSz"));
        let margin = sect.and_then(|s| s.child("pgMar"));
        let m = |key: &str| px(margin.and_then(|m| m.num(key)).unwrap_or(1440.0).abs());
        // A section without a header of its own has the one before it: the page is told only when
        // it changes, so one long header is not written out once a section.
        let (mut header, mut footer) = (None, None);
        for (tag, key, slot) in [("headerReference", "header", &mut header), ("footerReference", "footer", &mut footer)] {
            let id = sect.and_then(|s| {
                let of = |kind: &str| s.children(tag).find(|r| r.attr("type") == Some(kind));
                of("default").or_else(|| of("first")).and_then(|r| r.attr("r:id"))
            });
            let Some(target) = id.and_then(|id| main_rels.get(id)).filter(|r| !r.external).map(|r| r.target.clone()) else { continue };
            if shown.get(key) == Some(&target) {
                continue;
            }
            let before = written.get(&(key, target.clone())).and_then(|at| sections.get(*at)?.get(key));
            if let Some(before) = before {
                if reader.budget.charge(weigh(before)) {
                    *slot = Some(before.clone());
                }
            } else {
                let read = package.rels(&target).and_then(|rels| Ok((rels, package.xml(&target)?)));
                let (rels, root) = match read {
                    Ok(read) => read,
                    // The body is there to show, whatever became of the page's head.
                    Err(Refused::TooLarge) => {
                        reader.budget.cut();
                        continue;
                    }
                    Err(why) => return Err(why),
                };
                let Some(root) = root else { continue };
                reader.rels = rels;
                let mut blocks = Vec::new();
                reader.blocks(&root, &mut blocks, 1);
                *slot = Some(blocks.into());
                written.insert((key, target.clone()), i);
            }
            shown.insert(key, target);
        }
        let section = json!({
            "page": {
                "width": px(size.and_then(|s| s.num("w")).unwrap_or(11906.0)),
                "height": px(size.and_then(|s| s.num("h")).unwrap_or(16838.0)),
                "left": m("left"), "right": m("right"), "top": m("top"), "bottom": m("bottom"),
            },
        });
        sections.push(with(with(with(section, "header", header), "footer", footer), "blocks", split_page_breaks(group)));
    }
    let notes: Vec<Value> = reader.note_order.iter().filter_map(|k| reader.notes.remove(k)).map(|n| n.1).collect();
    let doc = json!({
        "type": "doc",
        "font": reader.default_run.font,
        "east": reader.default_run.east,
        "size": reader.default_run.size.unwrap_or(10.0),
        "truncated": reader.budget.partial(),
    });
    Ok(with(with(doc, "sections", sections), "notes", notes))
}
