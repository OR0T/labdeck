//! Presentations: each slide as a flat list of placed shapes, with what its layout, master and
//! theme give it, its background and notes. What is not drawn is marked where it stands.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use serde_json::{json, Map, Value};

use super::budget::{self, object, weigh, Budget};
use super::chart;
use super::color::{self, Rgb, Theme};
use super::docx::{face, numeral, web_link, with};
use super::package::{drawable, Package, Rels};
use super::xml::Node;
use super::Refused;

const SLIDES_MAX: usize = 500;
const TABLE_ROWS_MAX: usize = 1000;
const TABLE_COLUMNS_MAX: usize = 200;
/// Paths of one drawn geometry, and the steps in all of them.
const PATHS_MAX: usize = 64;
const STEPS_MAX: usize = 20_000;
const GROUP_DEPTH_MAX: usize = 16;

/// EMU to CSS pixels.
fn px(emu: f64) -> f64 {
    (emu.clamp(-1e9, 1e9) / 9525.0 * 100.0).round() / 100.0
}

#[derive(Clone, Copy)]
struct Frame {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    rot: f64,
    flip_h: bool,
    flip_v: bool,
}

fn frame(xfrm: &Node) -> Option<Frame> {
    let off = xfrm.child("off")?;
    let ext = xfrm.child("ext")?;
    Some(Frame {
        x: off.num("x")?,
        y: off.num("y")?,
        w: ext.num("cx")?.max(0.0),
        h: ext.num("cy")?.max(0.0),
        rot: xfrm.num("rot").unwrap_or(0.0) / 60_000.0,
        flip_h: xfrm.on("flipH"),
        flip_v: xfrm.on("flipV"),
    })
}

/// A group's place and the space its children are written in.
#[derive(Clone, Copy)]
struct Group {
    frame: Frame,
    child_x: f64,
    child_y: f64,
    scale_x: f64,
    scale_y: f64,
}

impl Group {
    fn place(&self, f: Frame) -> Frame {
        let g = self.frame;
        let mut x = g.x + (f.x - self.child_x) * self.scale_x;
        let mut y = g.y + (f.y - self.child_y) * self.scale_y;
        let (w, h) = (f.w * self.scale_x, f.h * self.scale_y);
        let (cx, cy) = (g.x + g.w / 2.0, g.y + g.h / 2.0);
        let (mut mx, mut my) = (x + w / 2.0, y + h / 2.0);
        let mut rot = f.rot;
        if g.flip_h {
            mx = 2.0 * cx - mx;
            rot = -rot;
        }
        if g.flip_v {
            my = 2.0 * cy - my;
            rot = -rot;
        }
        if g.rot != 0.0 {
            let (sin, cos) = g.rot.to_radians().sin_cos();
            let (dx, dy) = (mx - cx, my - cy);
            (mx, my) = (cx + dx * cos - dy * sin, cy + dx * sin + dy * cos);
            rot += g.rot;
        }
        (x, y) = (mx - w / 2.0, my - h / 2.0);
        Frame { x, y, w, h, rot, flip_h: f.flip_h ^ g.flip_h, flip_v: f.flip_v ^ g.flip_v }
    }
}

/// A part with shapes: its tree and relationships, and where to find in them what other parts
/// ask for by name.
#[derive(Clone)]
struct Sheet {
    root: Rc<Node>,
    rels: Rc<Rels>,
    places: Rc<Places>,
    links: Rc<Links>,
}

/// The first placeholder of each idx and of each family, as a place among the shapes.
#[derive(Default)]
struct Places {
    idx: HashMap<String, usize>,
    family: HashMap<String, usize>,
}

/// A part of the zip by the kind of its relationship, a diagram's drawing by its file name.
type Links = HashMap<String, String>;

impl Sheet {
    fn tree(&self) -> Option<&Node> {
        self.root.path(&["cSld", "spTree"])
    }

    /// The shape that the placeholder takes after.
    fn matching(&self, ph: &Placeholder, by_idx: bool) -> Option<&Node> {
        let idx = ph.idx.as_ref().filter(|_| by_idx).and_then(|idx| self.places.idx.get(idx));
        let at = idx.or_else(|| self.places.family.get(family(&ph.kind)))?;
        self.tree()?.kids.get(*at)
    }

    fn link(&self, kind: &str) -> Option<String> {
        self.links.get(kind).cloned()
    }
}

struct Master {
    sheet: Sheet,
    theme: Theme,
    map: HashMap<String, String>,
}

struct Context {
    layout: Option<Sheet>,
    master: Option<Rc<Master>>,
    map: HashMap<String, String>,
    number: usize,
    /// What the presentation and the master say of each family and level of text, and the table
    /// styles, each worked out once a slide.
    levels: RefCell<HashMap<(&'static str, usize), Look>>,
    tables: RefCell<HashMap<String, Rc<TableLook>>>,
}

impl Context {
    fn theme(&self) -> &Theme {
        static EMPTY: std::sync::LazyLock<Theme> = std::sync::LazyLock::new(Theme::default);
        self.master.as_ref().map_or(&EMPTY, |m| &m.theme)
    }

    fn color(&self, node: &Node, placeholder: Option<Rgb>) -> Option<String> {
        color::read(node, self.theme(), &self.map, placeholder).map(|(c, a)| color::css(c, a))
    }
}

/// A table style's parts by name (fill, text colour, bold), and whether it rules the cells.
type TableLook = (HashMap<&'static str, (Option<String>, Option<String>, bool)>, bool);

/// What paragraph and run properties say, laid over one another.
#[derive(Clone, Default)]
struct Look {
    align: Option<&'static str>,
    ml: Option<f64>,
    indent: Option<f64>,
    line: Option<f64>,
    line_pt: Option<f64>,
    before: Option<f64>,
    after: Option<f64>,
    bullet: Option<Option<Bullet>>,
    bullet_color: Option<String>,
    bullet_size: Option<f64>,
    size: Option<f64>,
    b: Option<bool>,
    i: Option<bool>,
    u: Option<bool>,
    s: Option<bool>,
    baseline: Option<f64>,
    color: Option<String>,
    highlight: Option<String>,
    font: Option<String>,
    east: Option<String>,
    caps: Option<bool>,
}

#[derive(Clone)]
enum Bullet {
    Char(String),
    Auto(String, u64),
}

impl Look {
    /// A defRPr or rPr.
    fn run(&mut self, rpr: &Node, context: &Context) {
        if let Some(v) = rpr.num("sz") {
            self.size = Some((v / 100.0).clamp(1.0, 1000.0));
        }
        for (key, slot) in [("b", &mut self.b), ("i", &mut self.i)] {
            if rpr.attr(key).is_some() {
                *slot = Some(rpr.on(key));
            }
        }
        if rpr.attr("u").is_some() {
            self.u = Some(rpr.on("u"));
        }
        if let Some(v) = rpr.attr("strike") {
            self.s = Some(v != "noStrike");
        }
        if let Some(v) = rpr.attr("cap") {
            self.caps = Some(v == "all");
        }
        if let Some(v) = rpr.num("baseline") {
            self.baseline = Some(v);
        }
        if let Some(c) = rpr.child("solidFill").and_then(|f| context.color(f, None)) {
            self.color = Some(c);
        } else if let Some(c) = rpr.path(&["gradFill", "gsLst", "gs"]).and_then(|g| context.color(g, None)) {
            self.color = Some(c);
        }
        if let Some(c) = rpr.child("highlight").and_then(|f| context.color(f, None)) {
            self.highlight = Some(c);
        }
        for (tag, slot) in [("latin", &mut self.font), ("ea", &mut self.east)] {
            if let Some(name) = rpr.child(tag).and_then(|f| f.attr("typeface")).filter(|n| !n.is_empty()) {
                *slot = Some(face(&context.theme().font(name)));
            }
        }
    }

    /// A pPr or lvlNpPr, with its defRPr.
    fn para(&mut self, ppr: &Node, context: &Context) {
        if let Some(a) = ppr.attr("algn") {
            self.align = Some(match a {
                "ctr" => "center",
                "r" => "right",
                "just" | "dist" => "justify",
                _ => "left",
            });
        }
        if let Some(v) = ppr.num("marL") {
            self.ml = Some(px(v));
        }
        if let Some(v) = ppr.num("indent") {
            self.indent = Some(px(v));
        }
        if let Some(spacing) = ppr.child("lnSpc") {
            if let Some(v) = spacing.child("spcPct").and_then(|n| n.num("val")) {
                (self.line, self.line_pt) = (Some(v / 100_000.0), None);
            } else if let Some(v) = spacing.child("spcPts").and_then(|n| n.num("val")) {
                (self.line, self.line_pt) = (None, Some(v / 100.0));
            }
        }
        for (tag, slot) in [("spcBef", &mut self.before), ("spcAft", &mut self.after)] {
            if let Some(spacing) = ppr.child(tag) {
                // Points as they are; a share of the line as a negative number of lines.
                if let Some(v) = spacing.child("spcPts").and_then(|n| n.num("val")) {
                    *slot = Some(v / 100.0);
                } else if let Some(v) = spacing.child("spcPct").and_then(|n| n.num("val")) {
                    *slot = Some(-v / 100_000.0);
                }
            }
        }
        if ppr.child("buNone").is_some() {
            self.bullet = Some(None);
        } else if let Some(c) = ppr.child("buChar").and_then(|n| n.attr("char")) {
            let c: String = c.chars().take(1).collect();
            let font = ppr.child("buFont").and_then(|f| f.attr("typeface"));
            self.bullet = Some(Some(Bullet::Char(super::bullet(&c, font))));
        } else if let Some(n) = ppr.child("buAutoNum") {
            let kind = n.attr("type").unwrap_or("arabicPeriod").to_string();
            self.bullet = Some(Some(Bullet::Auto(kind, n.num("startAt").unwrap_or(1.0) as u64)));
        } else if ppr.child("buBlip").is_some() {
            self.bullet = Some(Some(Bullet::Char("•".into())));
        }
        if let Some(c) = ppr.child("buClr").and_then(|f| context.color(f, None)) {
            self.bullet_color = Some(c);
        }
        if let Some(v) = ppr.child("buSzPct").and_then(|n| n.num("val")) {
            self.bullet_size = Some((v / 100_000.0).clamp(0.25, 4.0));
        }
        if let Some(rpr) = ppr.child("defRPr") {
            self.run(rpr, context);
        }
    }

    /// One level of a list style.
    fn level(&mut self, style: &Node, level: usize, context: &Context) {
        if let Some(def) = style.child("defPPr") {
            self.para(def, context);
        }
        if let Some(ppr) = style.child(&format!("lvl{}pPr", level + 1)) {
            self.para(ppr, context);
        }
    }

    fn json(&self, text: &str) -> Map<String, Value> {
        let mut run = Map::new();
        run.insert("k".into(), "text".into());
        let text = if self.caps == Some(true) { text.to_uppercase() } else { text.to_string() };
        run.insert("text".into(), text.into());
        run.insert("size".into(), self.size.unwrap_or(18.0).into());
        for (key, on) in [("b", self.b), ("i", self.i), ("u", self.u), ("s", self.s)] {
            if on == Some(true) {
                run.insert(key.into(), true.into());
            }
        }
        for (key, value) in [("color", &self.color), ("bg", &self.highlight), ("font", &self.font), ("east", &self.east)] {
            if let Some(value) = value {
                run.insert(key.into(), value.clone().into());
            }
        }
        match self.baseline {
            Some(v) if v > 0.0 => run.insert("sup".into(), true.into()),
            Some(v) if v < 0.0 => run.insert("sub".into(), true.into()),
            _ => None,
        };
        run
    }
}

struct Placeholder {
    kind: String,
    idx: Option<String>,
}

fn placeholder(shape: &Node) -> Option<Placeholder> {
    let ph = shape.elements().find(|n| n.name.starts_with("nv"))?.path(&["nvPr", "ph"])?;
    Some(Placeholder { kind: ph.attr("type").unwrap_or("obj").to_string(), idx: ph.attr("idx").map(str::to_string) })
}

fn family(kind: &str) -> &str {
    match kind {
        "ctrTitle" | "title" => "title",
        "body" | "obj" | "subTitle" => "body",
        other => other,
    }
}

struct Reader<'p> {
    package: &'p mut Package,
    presentation: Rc<Node>,
    table_styles: Option<Rc<Node>>,
    /// Where each table style stands among them.
    table_places: HashMap<String, usize>,
    sheets: HashMap<String, Sheet>,
    masters: HashMap<String, Rc<Master>>,
    /// The charts of the slide being read.
    charts: HashMap<String, Option<Value>>,
    budget: Budget,
}

const FILLS: [&str; 6] = ["noFill", "solidFill", "gradFill", "blipFill", "pattFill", "grpFill"];

impl Reader<'_> {
    fn sheet(&mut self, part: &str) -> Result<Sheet, Refused> {
        if let Some(sheet) = self.sheets.get(part) {
            return Ok(sheet.clone());
        }
        let mut sheet = Sheet { root: self.package.need(part)?, rels: self.package.rels(part)?, places: Rc::default(), links: Rc::default() };
        let mut places = Places::default();
        for (at, shape) in sheet.tree().into_iter().flat_map(|t| t.kids.iter().enumerate()) {
            let Some(ph) = placeholder(shape) else { continue };
            places.family.entry(family(&ph.kind).to_string()).or_insert(at);
            if let Some(idx) = ph.idx {
                places.idx.entry(idx).or_insert(at);
            }
        }
        let mut links = Links::new();
        for rel in sheet.rels.values().filter(|r| !r.external) {
            let key = if rel.kind == "diagramDrawing" { rel.target.rsplit('/').next().unwrap_or("") } else { &rel.kind };
            links.entry(key.to_string()).or_insert_with(|| rel.target.clone());
        }
        (sheet.places, sheet.links) = (Rc::new(places), Rc::new(links));
        self.sheets.insert(part.to_string(), sheet.clone());
        Ok(sheet)
    }

    fn master(&mut self, part: &str) -> Result<Rc<Master>, Refused> {
        if let Some(master) = self.masters.get(part) {
            return Ok(master.clone());
        }
        let sheet = self.sheet(part)?;
        let mut theme = Theme::default();
        if let Some(part) = sheet.link("theme") {
            if let Some(root) = self.package.xml(&part)? {
                theme = Theme::read(&root);
            }
        }
        let map = color_map(sheet.root.child("clrMap"));
        let master = Rc::new(Master { sheet, theme, map });
        if self.masters.len() < 64 {
            self.masters.insert(part.to_string(), master.clone());
        }
        Ok(master)
    }

    /// A fill written in `holder`: none when nothing is said, null when it says "no fill".
    fn fill(&self, holder: &Node, rels: &Rels, context: &Context, placeholder: Option<Rgb>) -> Option<Value> {
        let fill = holder.elements().find(|n| FILLS.contains(&n.name.as_str()))?;
        Some(match fill.name.as_str() {
            "solidFill" => json!({"color": context.color(fill, placeholder)?}),
            "gradFill" => {
                let stops: Vec<Value> = fill
                    .child("gsLst")?
                    .children("gs")
                    .take(16)
                    .filter_map(|gs| Some(json!([gs.num("pos")? / 1000.0, context.color(gs, placeholder)?])))
                    .collect();
                let angle = fill.child("lin").and_then(|l| l.num("ang")).map_or(90.0, |a| a / 60_000.0);
                json!({"grad": stops, "angle": angle, "radial": fill.child("path").is_some()})
            }
            "blipFill" => picture(fill, rels)?,
            "pattFill" => json!({"color": fill.child("fgClr").and_then(|c| context.color(c, placeholder))?}),
            _ => Value::Null,
        })
    }

    fn line(&self, ln: &Node, context: &Context) -> Option<Value> {
        if ln.child("noFill").is_some() {
            return Some(Value::Null);
        }
        let color = ln
            .child("solidFill")
            .and_then(|f| context.color(f, None))
            .or_else(|| ln.path(&["gradFill", "gsLst", "gs"]).and_then(|g| context.color(g, None)))?;
        let end = |tag: &str| ln.child(tag).and_then(|e| e.attr("type")).filter(|t| *t != "none");
        Some(json!({
            "color": color,
            "width": px(ln.num("w").unwrap_or(9525.0)),
            "dash": ln.child("prstDash").and_then(|d| d.attr("val")).filter(|d| *d != "solid"),
            "head": end("headEnd"),
            "tail": end("tailEnd"),
        }))
    }

    /// The text of a shape. `chain` is the shape and what it takes after, nearest first.
    fn text(&mut self, chain: &[&Node], ph: Option<&Placeholder>, context: &Context, rels: &Rels, style: Option<&Look>) -> Option<Value> {
        let own = chain.first()?.child("txBody")?;
        let master_style = match ph.map(|p| family(&p.kind)) {
            Some("title") => "titleStyle",
            Some("body") => "bodyStyle",
            _ => "otherStyle",
        };
        let lists: Vec<&Node> = chain.iter().rev().filter_map(|s| s.path(&["txBody", "lstStyle"])).collect();
        let body_pr: Vec<&Node> = chain.iter().filter_map(|s| s.path(&["txBody", "bodyPr"])).collect();
        let attr = |key: &str| body_pr.iter().find_map(|b| b.attr(key));
        let inset = |key: &str, other: f64| px(attr(key).and_then(|v| v.parse().ok()).unwrap_or(other));
        let autofit = body_pr.iter().find_map(|b| b.child("normAutofit"));

        // The look of each level, worked out for the first paragraph that has it.
        let mut looks: [Option<Look>; 9] = Default::default();
        let mut paras = Vec::new();
        let mut numbers: [u64; 9] = [0; 9];
        for p in own.children("p") {
            if !self.budget.goes_on() {
                break;
            }
            let ppr = p.child("pPr");
            let level = ppr.and_then(|p| p.num("lvl")).unwrap_or(0.0).clamp(0.0, 8.0) as usize;
            let known = looks.get(level).cloned().flatten();
            let mut look = known.unwrap_or_else(|| {
                let mut look = self.level_look(master_style, level, context);
                if let Some(style) = style {
                    look.color = style.color.clone().or(look.color);
                    look.font = style.font.clone().or(look.font);
                }
                for list in &lists {
                    look.level(list, level, context);
                }
                if let Some(slot) = looks.get_mut(level) {
                    *slot = Some(look.clone());
                }
                look
            });
            if let Some(ppr) = ppr {
                look.para(ppr, context);
            }
            let mut runs = Vec::new();
            for r in p.elements() {
                match r.name.as_str() {
                    "r" | "fld" => {
                        if !self.budget.goes_on() {
                            break;
                        }
                        let mut run = look.clone();
                        let mut href = None;
                        if let Some(rpr) = r.child("rPr") {
                            href = rpr
                                .child("hlinkClick")
                                .and_then(|h| h.attr("r:id"))
                                .and_then(|id| rels.get(id))
                                .filter(|r| r.external)
                                .and_then(|r| web_link(&r.target));
                            if href.is_some() {
                                run.u = Some(true);
                                run.color = context.theme().colors.get("hlink").map(|c| color::css(*c, 1.0)).or(run.color);
                            }
                            run.run(rpr, context);
                        }
                        let text = if r.attr("type") == Some("slidenum") { context.number.to_string() } else { r.child("t").map(Node::all_text).unwrap_or_default() };
                        let mut json = run.json(&text);
                        if let Some(href) = href {
                            json.insert("href".into(), href.into());
                        }
                        self.budget.put(&mut runs, Value::Object(json));
                    }
                    "br" => {
                        self.budget.put(&mut runs, json!({"k": "br"}));
                    }
                    "m" | "oMathPara" | "oMath" => {
                        self.budget.put(&mut runs, json!({"k": "eq", "text": r.all_text()}));
                    }
                    _ => {}
                }
            }
            // An empty paragraph is as tall as its end mark says, and has no bullet.
            let mut end = look.clone();
            if let Some(rpr) = p.child("endParaRPr") {
                end.run(rpr, context);
            }
            let empty = runs.is_empty();
            let size = if empty { end.size } else { runs.iter().find_map(|r: &Value| r.get("size").and_then(Value::as_f64)) }.unwrap_or(18.0);
            let mut bullet = Value::Null;
            if let Some(Some(b)) = &look.bullet {
                if !empty {
                    let text = match b {
                        Bullet::Char(c) => c.clone(),
                        Bullet::Auto(kind, start) => {
                            if let Some(n) = numbers.get_mut(level) {
                                *n = if *n == 0 { *start } else { n.saturating_add(1) };
                            }
                            autonumber(numbers.get(level).copied().unwrap_or(1), kind)
                        }
                    };
                    bullet = json!({"text": text, "color": look.bullet_color, "size": look.bullet_size.unwrap_or(1.0) * size});
                }
            }
            // A list under this paragraph starts again, and so does its own when it has no number.
            let kept = if matches!(look.bullet, Some(Some(Bullet::Auto(..)))) { level + 1 } else { level };
            numbers.iter_mut().skip(kept).for_each(|n| *n = 0);
            // The runs are paid for; what holds them goes in even when it spends the last.
            let para = json!({
                "align": look.align, "ml": look.ml, "indent": look.indent, "line": look.line, "linePt": look.line_pt,
                "before": look.before, "after": look.after, "bullet": bullet, "size": size,
            });
            self.budget.charge(weigh(&para));
            paras.push(with(para, "runs", runs));
        }
        let text = json!({
            "insets": [inset("lIns", 91440.0), inset("tIns", 45720.0), inset("rIns", 91440.0), inset("bIns", 45720.0)],
            "anchor": attr("anchor"),
            "vert": attr("vert").filter(|v| *v != "horz"),
            "wrap": attr("wrap") != Some("none"),
            "columns": attr("numCol").and_then(|v| v.parse::<u32>().ok()).map(|n| n.min(16)),
            "scale": autofit.and_then(|a| a.num("fontScale")).map(|v| (v / 100_000.0).clamp(0.1, 1.0)),
            "reduce": autofit.and_then(|a| a.num("lnSpcReduction")).map(|v| (v / 100_000.0).clamp(0.0, 0.9)),
        });
        self.budget.charge(weigh(&text));
        Some(with(text, "paras", paras))
    }

    /// What the presentation and the master's `style` give a level of text.
    fn level_look(&self, style: &'static str, level: usize, context: &Context) -> Look {
        if let Some(look) = context.levels.borrow().get(&(style, level)) {
            return look.clone();
        }
        let mut look = Look { color: context.theme().colors.get("dk1").map(|c| color::css(*c, 1.0)), ..Look::default() };
        if let Some(minor) = context.theme().minor.first().filter(|f| !f.is_empty()) {
            look.font = Some(face(minor));
            look.east = context.theme().minor.get(1).filter(|f| !f.is_empty()).map(|f| face(f));
        }
        if let Some(defaults) = self.presentation.child("defaultTextStyle") {
            look.level(defaults, level, context);
        }
        if let Some(master) = context.master.as_ref().and_then(|m| m.sheet.root.path(&["txStyles", style])) {
            look.level(master, level, context);
        }
        context.levels.borrow_mut().insert((style, level), look.clone());
        look
    }

    /// The shapes of a tree, placed on the slide. `inherited` leaves out placeholders, which a
    /// master or layout shows nothing of.
    fn shapes(&mut self, tree: &Node, sheet: &Sheet, context: &Context, groups: &mut Vec<Group>, inherited: bool, out: &mut Vec<Value>) -> Result<(), Refused> {
        for node in tree.elements() {
            if !matches!(node.name.as_str(), "sp" | "pic" | "cxnSp" | "grpSp" | "graphicFrame" | "contentPart") {
                continue;
            }
            let props = node.elements().find(|n| n.name.starts_with("nv")).and_then(|n| n.child("cNvPr"));
            if props.is_some_and(|p| p.on("hidden")) || (inherited && placeholder(node).is_some()) {
                continue;
            }
            if !self.budget.goes_on() {
                break;
            }
            match node.name.as_str() {
                "grpSp" => {
                    let xfrm = node.path(&["grpSpPr", "xfrm"]);
                    let (Some(xfrm), true) = (xfrm, groups.len() < GROUP_DEPTH_MAX) else {
                        self.shapes(node, sheet, context, groups, inherited, out)?;
                        continue;
                    };
                    let Some(f) = frame(xfrm) else { continue };
                    let of = |tag: &str, key: &str| xfrm.child(tag).and_then(|n| n.num(key));
                    let (cw, ch) = (of("chExt", "cx").unwrap_or(f.w), of("chExt", "cy").unwrap_or(f.h));
                    groups.push(Group {
                        frame: f,
                        child_x: of("chOff", "x").unwrap_or(f.x),
                        child_y: of("chOff", "y").unwrap_or(f.y),
                        scale_x: if cw > 0.0 { f.w / cw } else { 1.0 },
                        scale_y: if ch > 0.0 { f.h / ch } else { 1.0 },
                    });
                    self.shapes(node, sheet, context, groups, inherited, out)?;
                    groups.pop();
                }
                "graphicFrame" => self.graphic(node, sheet, context, groups, out)?,
                "contentPart" => {}
                _ => self.shape(node, sheet, context, groups, out),
            }
        }
        Ok(())
    }

    fn shape(&mut self, node: &Node, sheet: &Sheet, context: &Context, groups: &[Group], out: &mut Vec<Value>) {
        let ph = placeholder(node);
        let mut chain: Vec<&Node> = vec![node];
        if let Some(ph) = &ph {
            chain.extend(context.layout.as_ref().and_then(|l| l.matching(ph, true)));
            chain.extend(context.master.as_ref().and_then(|m| m.sheet.matching(ph, false)));
        }
        let props: Vec<&Node> = chain.iter().filter_map(|n| n.child("spPr")).collect();
        let Some(mut placed) = props.iter().find_map(|p| frame(p.child("xfrm")?)) else { return };
        for group in groups.iter().rev() {
            placed = group.place(placed);
        }
        let mut shape = place_json(placed);

        let style = node.child("style");
        let reference = |tag: &str| style.and_then(|s| s.child(tag)).filter(|r| r.num("idx").unwrap_or(1.0) > 0.0 || r.attr("idx").is_some_and(|i| i == "minor" || i == "major"));
        let fill = props
            .iter()
            .find_map(|p| self.fill(p, &sheet.rels, context, None))
            .or_else(|| reference("fillRef").and_then(|r| Some(json!({"color": context.color(r, None)?}))));
        let line = props
            .iter()
            .find_map(|p| self.line(p.child("ln")?, context))
            .or_else(|| {
                let r = reference("lnRef")?;
                let width = r.num("idx").unwrap_or(1.0).clamp(1.0, 3.0);
                Some(json!({"color": context.color(r, None)?, "width": width}))
            });
        if let Some(fill) = fill.filter(|f| !f.is_null()) {
            shape.insert("fill".into(), fill);
        }
        if let Some(line) = line.filter(|l| !l.is_null()) {
            shape.insert("line".into(), line);
        }
        if let Some(geom) = props.iter().find_map(|p| p.elements().find(|n| n.name == "prstGeom" || n.name == "custGeom")) {
            if geom.name == "prstGeom" {
                shape.insert("geom".into(), geom.attr("prst").unwrap_or("rect").into());
                let adjust: Map<String, Value> = geom
                    .child("avLst")
                    .into_iter()
                    .flat_map(Node::elements)
                    .take(16)
                    .filter_map(|g| Some((g.attr("name")?.to_string(), g.attr("fmla")?.strip_prefix("val ")?.parse::<f64>().ok()?.into())))
                    .collect();
                if !adjust.is_empty() {
                    shape.insert("adj".into(), adjust.into());
                }
            } else {
                shape.insert("paths".into(), custom_paths(geom, &mut self.budget));
            }
        }
        if node.name == "pic" {
            let media = node.path(&["nvPicPr", "nvPr"]).and_then(|p| p.elements().find(|n| matches!(n.name.as_str(), "videoFile" | "audioFile")));
            match node.child("blipFill").and_then(|b| picture(b, &sheet.rels)) {
                Some(image) if image.get("mark").is_none() => {
                    shape.insert("image".into(), image);
                }
                Some(mark) => {
                    shape.insert("mark".into(), mark.get("mark").cloned().unwrap_or_default());
                }
                None => {
                    shape.insert("mark".into(), "picture".into());
                }
            }
            if media.is_some() {
                shape.insert("media".into(), true.into());
            }
        }
        self.budget.charge(object(&shape));
        let font = reference("fontRef").map(|r| Look {
            color: context.color(r, None),
            font: context
                .theme()
                .font(if r.attr("idx") == Some("major") { "+mj-lt" } else { "+mn-lt" })
                .into(),
            ..Look::default()
        });
        if let Some(text) = self.text(&chain, ph.as_ref(), context, &sheet.rels, font.as_ref()) {
            shape.insert("text".into(), text);
        }
        out.push(Value::Object(shape));
    }

    fn graphic(&mut self, node: &Node, sheet: &Sheet, context: &Context, groups: &[Group], out: &mut Vec<Value>) -> Result<(), Refused> {
        let ph = placeholder(node);
        let inherited = ph.as_ref().and_then(|ph| context.layout.as_ref()?.matching(ph, true));
        let Some(mut placed) = node.child("xfrm").and_then(frame).or_else(|| frame(inherited?.path(&["spPr", "xfrm"])?)) else { return Ok(()) };
        for group in groups.iter().rev() {
            placed = group.place(placed);
        }
        let data = node.path(&["graphic", "graphicData"]);
        let uri = data.and_then(|d| d.attr("uri")).unwrap_or("");
        let mut shape = place_json(placed);
        self.budget.charge(object(&shape));
        if let Some(tbl) = data.and_then(|d| d.child("tbl")) {
            shape.insert("table".into(), self.table(tbl, context, &sheet.rels));
        } else if uri.ends_with("/chart") || uri.ends_with("/chartex") {
            let part = data.and_then(|d| d.child("chart")).and_then(|c| c.attr("r:id")).and_then(|id| sheet.rels.get(id)).filter(|r| !r.external);
            let drawing = match part {
                Some(part) => self.chart(&part.target, context)?,
                None => None,
            };
            match drawing {
                Some(drawing) => shape.insert("chart".into(), drawing),
                None => shape.insert("mark".into(), "chart".into()),
            };
        } else if uri.ends_with("/diagram") {
            // SmartArt keeps a drawing of itself beside its data.
            let data_part = data.and_then(|d| d.child("relIds")).and_then(|r| r.attr("r:dm")).and_then(|id| sheet.rels.get(id));
            let number = data_part.map(|r| r.target.chars().filter(char::is_ascii_digit).collect::<String>());
            let drawn = number.and_then(|n| sheet.link(&format!("drawing{n}.xml")));
            let mut shapes = Vec::new();
            if let Some(part) = drawn {
                let drawing = self.sheet(&part)?;
                if let Some(tree) = drawing.root.child("spTree") {
                    // The drawing's places are measured from the frame's corner.
                    let inner = [Group { frame: Frame { rot: 0.0, flip_h: false, flip_v: false, ..placed }, child_x: 0.0, child_y: 0.0, scale_x: 1.0, scale_y: 1.0 }];
                    for sp in tree.children("sp") {
                        if !self.budget.goes_on() {
                            break;
                        }
                        self.shape(sp, &drawing, context, &inner, &mut shapes);
                    }
                }
            }
            if shapes.is_empty() {
                shape.insert("mark".into(), "diagram".into());
            } else {
                out.append(&mut shapes);
                return Ok(());
            }
        } else if let Some(pic) = data.and_then(|d| d.find("pic")) {
            match pic.child("blipFill").and_then(|b| picture(b, &sheet.rels)).filter(|i| i.get("mark").is_none()) {
                Some(image) => {
                    self.budget.charge(weigh(&image));
                    shape.insert("image".into(), image)
                }
                None => shape.insert("mark".into(), "object".into()),
            };
        } else {
            shape.insert("mark".into(), "object".into());
        }
        out.push(Value::Object(shape));
        Ok(())
    }

    /// The drawing of a chart part, made once a slide and charged each time it is put there.
    fn chart(&mut self, part: &str, context: &Context) -> Result<Option<Value>, Refused> {
        if !self.charts.contains_key(part) {
            let drawing = self.package.xml(part)?.and_then(|root| chart::read(&root, context.theme(), &context.map));
            let fits = drawing.as_ref().is_none_or(|d| self.budget.charge(weigh(d)));
            self.charts.insert(part.to_string(), drawing.filter(|_| fits));
        }
        let Some(Some(drawing)) = self.charts.get(part) else { return Ok(None) };
        Ok(self.budget.charge(weigh(drawing)).then(|| drawing.clone()))
    }

    /// The parts of a table style that apply, by name.
    fn table_look(&self, id: &str, context: &Context) -> TableLook {
        let mut parts = HashMap::new();
        let written = self.table_places.get(id).and_then(|at| self.table_styles.as_ref()?.kids.get(*at));
        if let Some(style) = written {
            for name in ["wholeTbl", "band1H", "firstCol", "lastCol", "firstRow", "lastRow"] {
                let Some(part) = style.child(name) else { continue };
                let fill = part.path(&["tcStyle", "fill", "solidFill"]).and_then(|f| context.color(f, None));
                let text = part.child("tcTxStyle");
                let color = text.and_then(|t| context.color(t, None));
                parts.insert(name, (fill, color, text.is_some_and(|t| t.on("b"))));
            }
            let grid = style.path(&["wholeTbl", "tcStyle", "tcBdr", "insideH", "ln"]).is_some();
            return (parts, grid);
        }
        // PowerPoint's own styles are not in the file; the one it gives new tables, in each accent.
        let accent = match id {
            "{5C22544A-7EE6-4342-B048-85BDC9FD1C3A}" => 1,
            "{21E4AEA4-8DFA-4A89-87EB-49C32662AFE8}" => 2,
            "{F5AB1C69-6EDB-4FF4-983F-18BD219EF322}" => 3,
            "{00A15C55-8517-42AA-B614-E9B94910E393}" => 4,
            "{7DF18680-E054-41AD-8BC1-D1AEF772440D}" => 5,
            "{93296810-A885-4BE3-A3E7-6D5998E89948}" => 6,
            _ => return (parts, true),
        };
        let Some(base) = context.theme().colors.get(&format!("accent{accent}")).copied() else { return (parts, true) };
        let tint = |v: f64| Some(color::css(base.map(|c| 255.0 - (255.0 - c) * v), 1.0));
        let white = Some("#ffffff".to_string());
        parts.insert("wholeTbl", (tint(0.2), None, false));
        parts.insert("band1H", (tint(0.4), None, false));
        for name in ["firstRow", "lastRow", "firstCol", "lastCol"] {
            parts.insert(name, (tint(1.0), white.clone(), true));
        }
        (parts, true)
    }

    fn table(&mut self, tbl: &Node, context: &Context, rels: &Rels) -> Value {
        let widths: Vec<f64> = tbl.child("tblGrid").into_iter().flat_map(|g| g.children("gridCol")).take(TABLE_COLUMNS_MAX).map(|c| px(c.num("w").unwrap_or(0.0))).collect();
        let pr = tbl.child("tblPr");
        let on = |key: &str| pr.is_some_and(|p| p.on(key));
        let style_id = pr.and_then(|p| p.child("tableStyleId")).map(Node::all_text).unwrap_or_default();
        let known = context.tables.borrow().get(style_id.trim()).cloned();
        let table_look = known.unwrap_or_else(|| {
            let look = Rc::new(self.table_look(style_id.trim(), context));
            context.tables.borrow_mut().insert(style_id.trim().to_string(), look.clone());
            look
        });
        let (look, grid) = &*table_look;
        let row_nodes: Vec<&Node> = tbl.children("tr").take(TABLE_ROWS_MAX).collect();
        let count = row_nodes.len();
        if tbl.children("tr").nth(TABLE_ROWS_MAX).is_some() {
            self.budget.cut();
        }
        let mut rows = Vec::new();
        let mut heights = Vec::new();
        for (r, tr) in row_nodes.into_iter().enumerate() {
            if !self.budget.goes_on() {
                break;
            }
            heights.push(px(tr.num("h").unwrap_or(0.0)));
            let mut cells = Vec::new();
            if tr.children("tc").nth(TABLE_COLUMNS_MAX).is_some() {
                self.budget.cut();
            }
            for (c, tc) in tr.children("tc").take(TABLE_COLUMNS_MAX).enumerate() {
                if !self.budget.goes_on() {
                    break;
                }
                if tc.on("hMerge") || tc.on("vMerge") {
                    continue;
                }
                let mut names = vec!["wholeTbl"];
                let body_row = r.saturating_sub(usize::from(on("firstRow")));
                if on("bandRow") && body_row % 2 == 0 {
                    names.push("band1H");
                }
                if on("firstCol") && c == 0 {
                    names.push("firstCol");
                }
                if on("lastCol") && c + 1 == widths.len() {
                    names.push("lastCol");
                }
                if on("firstRow") && r == 0 {
                    names.push("firstRow");
                }
                if on("lastRow") && r + 1 == count {
                    names.push("lastRow");
                }
                let mut fill = None;
                let mut text_look = Look::default();
                for name in names {
                    if let Some((f, color, bold)) = look.get(name) {
                        fill = f.clone().or(fill);
                        text_look.color = color.clone().or(text_look.color);
                        if *bold {
                            text_look.b = Some(true);
                        }
                    }
                }
                let tcpr = tc.child("tcPr");
                let fill = tcpr.and_then(|p| self.fill(p, rels, context, None)).unwrap_or_else(|| fill.map_or(Value::Null, |f| json!({"color": f})));
                let mut borders = Map::new();
                for (tag, key) in [("lnL", "l"), ("lnR", "r"), ("lnT", "t"), ("lnB", "b")] {
                    if let Some(line) = tcpr.and_then(|p| p.child(tag)).and_then(|l| self.line(l, context)) {
                        borders.insert(key.into(), line);
                    }
                }
                let mut text = self.text(&[tc], None, context, rels, None).unwrap_or(Value::Null);
                // The style's colour and weight lie under what the runs say of their own.
                if let Some(paras) = text.get_mut("paras").and_then(Value::as_array_mut) {
                    let own = tc.child("txBody").into_iter().flat_map(|b| b.children("p")).flat_map(|p| p.children("r"));
                    let own: Vec<bool> = own.map(|r| r.child("rPr").is_some_and(|p| p.child("solidFill").is_some())).collect();
                    let runs = paras.iter_mut().filter_map(|p| p.get_mut("runs")?.as_array_mut()).flatten().filter(|r| r.get("k").and_then(Value::as_str) == Some("text"));
                    for (i, run) in runs.enumerate() {
                        let Some(run) = run.as_object_mut() else { continue };
                        if let Some(color) = text_look.color.as_ref().filter(|_| !own.get(i).copied().unwrap_or(false)) {
                            self.budget.charge(budget::text(color));
                            run.insert("color".into(), color.clone().into());
                        }
                        if text_look.b == Some(true) {
                            run.insert("b".into(), true.into());
                        }
                    }
                }
                if let (Some(text), Some(tcpr)) = (text.as_object_mut(), tcpr) {
                    let inset = |key: &str, other: f64| px(tcpr.num(key).unwrap_or(other));
                    text.insert("insets".into(), json!([inset("marL", 91440.0), inset("marT", 45720.0), inset("marR", 91440.0), inset("marB", 45720.0)]));
                    text.insert("anchor".into(), tcpr.attr("anchor").into());
                }
                let span = |key: &str| tc.num(key).unwrap_or(1.0).clamp(1.0, 1000.0) as u32;
                let mut cell = Map::new();
                cell.insert("colspan".into(), span("gridSpan").into());
                cell.insert("rowspan".into(), span("rowSpan").into());
                cell.insert("fill".into(), fill);
                cell.insert("borders".into(), borders.into());
                self.budget.charge(object(&cell));
                cell.insert("text".into(), text);
                cells.push(Value::Object(cell));
            }
            rows.push(Value::from(cells));
        }
        let table = json!({"widths": widths, "heights": heights, "grid": grid});
        self.budget.charge(weigh(&table));
        with(table, "rows", rows)
    }

    fn background(&self, sheets: [Option<&Sheet>; 3], context: &Context) -> Option<Value> {
        let (bg, sheet) = sheets.into_iter().flatten().find_map(|s| Some((s.root.path(&["cSld", "bg"])?, s)))?;
        if let Some(pr) = bg.child("bgPr") {
            return self.fill(pr, &sheet.rels, context, None).filter(|f| !f.is_null() && f.get("mark").is_none());
        }
        let color = context.color(bg.child("bgRef")?, None)?;
        Some(json!({"color": color}))
    }

    fn slide(&mut self, part: &str, number: usize) -> Result<Value, Refused> {
        let slide = self.sheet(part)?;
        self.charts.clear();
        let layout = match slide.link("slideLayout") {
            Some(part) => Some(self.sheet(&part)?),
            None => None,
        };
        let master = match layout.as_ref().and_then(|l| l.link("slideMaster")) {
            Some(part) => Some(self.master(&part)?),
            None => None,
        };
        let mut map = master.as_ref().map(|m| m.map.clone()).unwrap_or_default();
        for sheet in [layout.as_ref(), Some(&slide)].into_iter().flatten() {
            if let Some(over) = sheet.root.path(&["clrMapOvr", "overrideClrMapping"]) {
                map = color_map(Some(over));
            }
        }
        let context = Context { layout: layout.clone(), master: master.clone(), map, number, levels: RefCell::default(), tables: RefCell::default() };
        let bg = self.background([Some(&slide), layout.as_ref(), master.as_ref().map(|m| &m.sheet)], &context);

        let shown = |sheet: &Sheet| sheet.root.attr("showMasterSp") != Some("0");
        let mut shapes = Vec::new();
        let mut groups = Vec::new();
        if shown(&slide) {
            if let Some(master) = master.as_ref().filter(|_| layout.as_ref().is_none_or(shown)) {
                if let Some(tree) = master.sheet.tree() {
                    self.shapes(tree, &master.sheet, &context, &mut groups, true, &mut shapes)?;
                }
            }
            if let Some(layout) = &layout {
                if let Some(tree) = layout.tree() {
                    self.shapes(tree, layout, &context, &mut groups, true, &mut shapes)?;
                }
            }
        }
        if let Some(tree) = slide.tree() {
            self.shapes(tree, &slide, &context, &mut groups, false, &mut shapes)?;
        }

        let mut notes = String::new();
        if let Some(part) = slide.link("notesSlide") {
            if let Some(root) = self.package.xml(&part)? {
                let body = root
                    .path(&["cSld", "spTree"])
                    .and_then(|tree| tree.children("sp").find(|s| placeholder(s).is_some_and(|p| p.kind == "body")));
                for p in body.and_then(|s| s.child("txBody")).into_iter().flat_map(|b| b.children("p")) {
                    if !notes.is_empty() {
                        notes.push('\n');
                    }
                    for r in p.elements().filter(|r| matches!(r.name.as_str(), "r" | "fld" | "br")) {
                        let text = r.child("t").map_or_else(|| "\n".into(), Node::all_text);
                        if !self.budget.charge(budget::text(&text)) {
                            break;
                        }
                        notes.push_str(&text);
                    }
                    if !self.budget.charge(budget::text("\n")) {
                        break;
                    }
                }
            }
        }
        let hidden = slide.root.attr("show") == Some("0");
        let slide = json!({"bg": bg, "notes": notes.trim_end(), "hidden": hidden});
        // The notes twice, which is little: here, and as they were gathered.
        self.budget.charge(weigh(&slide));
        Ok(with(slide, "shapes", shapes))
    }
}

fn color_map(node: Option<&Node>) -> HashMap<String, String> {
    let Some(node) = node else { return HashMap::new() };
    ["bg1", "tx1", "bg2", "tx2", "accent1", "accent2", "accent3", "accent4", "accent5", "accent6", "hlink", "folHlink"]
        .iter()
        .filter_map(|k| Some((k.to_string(), node.attr(k)?.to_string())))
        .collect()
}

/// The picture a blipFill names: the part with its crop, or why it is not drawn.
fn picture(fill: &Node, rels: &Rels) -> Option<Value> {
    let blip = fill.child("blip")?;
    let rel = rels.get(blip.attr("r:embed").or_else(|| blip.attr("r:link"))?)?;
    if rel.external {
        return Some(json!({"mark": "linked"}));
    }
    if !drawable(&rel.target) {
        return Some(json!({"mark": "picture"}));
    }
    let crop = fill.child("srcRect").map(|r| ["l", "t", "r", "b"].map(|k| r.num(k).unwrap_or(0.0) / 100_000.0));
    let alpha = blip.child("alphaModFix").and_then(|a| a.num("amt")).map(|v| v / 100_000.0);
    Some(json!({"part": rel.target, "crop": crop.filter(|c| c.iter().any(|v| *v != 0.0)), "alpha": alpha}))
}

/// A drawn geometry's paths as SVG path data, each in its own coordinate space.
fn custom_paths(geom: &Node, budget: &mut Budget) -> Value {
    // A number of the file as a coordinate: one far off would be written with 300 digits.
    let near = |v: Option<f64>| v.unwrap_or(0.0).clamp(-1e9, 1e9);
    let mut steps_left = STEPS_MAX;
    if geom.child("pathLst").is_some_and(|l| l.children("path").nth(PATHS_MAX).is_some()) {
        budget.cut();
    }
    let paths: Vec<Value> = geom
        .child("pathLst")
        .into_iter()
        .flat_map(|l| l.children("path"))
        .take(PATHS_MAX)
        .map(|path| {
            let mut d = String::new();
            let (mut x, mut y) = (0.0f64, 0.0f64);
            for step in path.elements() {
                if steps_left == 0 {
                    budget.cut();
                    break;
                }
                steps_left -= 1;
                let points: Vec<(f64, f64)> = step.children("pt").take(3).map(|p| (near(p.num("x")), near(p.num("y")))).collect();
                let command = match step.name.as_str() {
                    "moveTo" => "M",
                    "lnTo" => "L",
                    "cubicBezTo" => "C",
                    "quadBezTo" => "Q",
                    "close" => "Z",
                    "arcTo" => {
                        let angle = |k: &str| (step.num(k).unwrap_or(0.0) / 60_000.0).to_radians();
                        let (wr, hr) = (near(step.num("wR")), near(step.num("hR")));
                        let (start, sweep) = (angle("stAng"), angle("swAng"));
                        let (cx, cy) = (x - wr * start.cos(), y - hr * start.sin());
                        // Two halves, so a whole circle is still an arc.
                        for half in [0.5, 1.0] {
                            let at = start + sweep * half;
                            (x, y) = (cx + wr * at.cos(), cy + hr * at.sin());
                            let large = u8::from(sweep.abs() / 2.0 > std::f64::consts::PI);
                            d.push_str(&format!("A{wr:.0} {hr:.0} 0 {large} {} {x:.0} {y:.0}", u8::from(sweep > 0.0)));
                        }
                        continue;
                    }
                    _ => continue,
                };
                d.push_str(command);
                for (px, py) in &points {
                    d.push_str(&format!("{px:.0} {py:.0} "));
                }
                if let Some(last) = points.last() {
                    (x, y) = *last;
                }
            }
            json!({
                "d": d,
                "w": path.num("w"),
                "h": path.num("h"),
                "fill": path.attr("fill") != Some("none"),
                "stroke": path.attr("stroke") != Some("0") && path.attr("stroke") != Some("false"),
            })
        })
        .collect();
    paths.into()
}

fn place_json(f: Frame) -> Map<String, Value> {
    let mut shape = Map::new();
    for (key, value) in [("x", px(f.x)), ("y", px(f.y)), ("w", px(f.w)), ("h", px(f.h))] {
        shape.insert(key.into(), value.into());
    }
    if f.rot.rem_euclid(360.0) != 0.0 {
        shape.insert("rot".into(), f.rot.rem_euclid(360.0).into());
    }
    if f.flip_h {
        shape.insert("flipH".into(), true.into());
    }
    if f.flip_v {
        shape.insert("flipV".into(), true.into());
    }
    shape
}

fn autonumber(n: u64, kind: &str) -> String {
    let format = if kind.starts_with("alphaLc") {
        "lowerLetter"
    } else if kind.starts_with("alphaUc") {
        "upperLetter"
    } else if kind.starts_with("romanLc") {
        "lowerRoman"
    } else if kind.starts_with("romanUc") {
        "upperRoman"
    } else if kind.starts_with("circleNum") {
        "decimalEnclosedCircle"
    } else if kind.starts_with("ea1Jpn") || kind.starts_with("arabicDb") {
        "decimal"
    } else if kind.starts_with("hangulJamo") {
        "chosung"
    } else if kind.starts_with("hangul") {
        "ganada"
    } else {
        "decimal"
    };
    let n = numeral(n, format);
    if kind.ends_with("ParenBoth") {
        format!("({n})")
    } else if kind.ends_with("ParenR") {
        format!("{n})")
    } else if kind.ends_with("Period") {
        format!("{n}.")
    } else {
        n
    }
}

pub fn read(package: &mut Package) -> Result<Value, Refused> {
    let main = package.main("ppt/presentation.xml")?;
    let presentation = package.need(&main)?;
    let rels = package.rels(&main)?;
    let table_styles = package.xml("ppt/tableStyles.xml")?;
    let size = presentation.child("sldSz");
    let dimension = |key: &str, other: f64| px(size.and_then(|s| s.num(key)).filter(|v| (914_400.0..51_206_400.0).contains(v)).unwrap_or(other));
    let listed = presentation.child("sldIdLst");
    let slides: Vec<String> = listed
        .into_iter()
        .flat_map(|l| l.children("sldId"))
        .take(SLIDES_MAX)
        .filter_map(|s| rels.get(s.attr("r:id")?))
        .filter(|r| !r.external)
        .map(|r| r.target.clone())
        .collect();
    let mut table_places = HashMap::new();
    for (at, style) in table_styles.iter().flat_map(|s| s.kids.iter().enumerate()).filter(|(_, s)| s.name == "tblStyle") {
        if let Some(id) = style.attr("styleId") {
            table_places.entry(id.to_string()).or_insert(at);
        }
    }
    let budget = package.budget();
    let mut reader = Reader {
        package,
        presentation: presentation.clone(),
        table_styles,
        table_places,
        sheets: HashMap::new(),
        masters: HashMap::new(),
        charts: HashMap::new(),
        budget,
    };
    if listed.is_some_and(|l| l.children("sldId").nth(SLIDES_MAX).is_some()) {
        reader.budget.cut();
    }
    let mut out = Vec::new();
    for (i, part) in slides.iter().enumerate() {
        if !reader.budget.goes_on() {
            break;
        }
        match reader.slide(part, i + 1) {
            // The slides before it are there to show.
            Err(Refused::TooLarge) if !out.is_empty() => {
                reader.budget.cut();
                break;
            }
            slide => out.push(slide?),
        }
    }
    let deck = json!({
        "type": "slides",
        "width": dimension("cx", 12_192_000.0),
        "height": dimension("cy", 6_858_000.0),
        "truncated": reader.budget.partial(),
    });
    Ok(with(deck, "slides", out))
}
