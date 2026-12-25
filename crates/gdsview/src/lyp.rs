//! KLayout's layer properties (`.lyp`), and the look of layers without one.

use std::collections::HashMap;

/// A 32 by 32 fill pattern; bit `x` of word `y`.
pub type Pattern = [u32; 32];

const ENTRIES: usize = 4096;
const PATTERNS: usize = 256;
const NESTING: usize = 16;

pub struct Entry {
    pub layer: u16,
    pub datatype: u16,
    pub name: String,
    pub frame: Option<u32>,
    pub fill: Option<u32>,
    pub pattern: Option<Pattern>,
    pub visible: bool,
}

/// How a layer of the file is drawn.
pub struct Style {
    /// The layer's index in `Library::layers`.
    pub index: usize,
    pub layer: u16,
    pub datatype: u16,
    pub name: String,
    pub frame: u32,
    pub fill: u32,
    pub pattern: Pattern,
    pub visible: bool,
}

/// Repeats the lines of a small picture (`*` is ink) over 32 by 32.
fn tile(lines: &[&str]) -> Pattern {
    let mut out = [0u32; 32];
    let rows: Vec<Vec<bool>> = lines
        .iter()
        .map(|l| l.chars().take(32).map(|c| c == '*').collect())
        .collect();
    if rows.is_empty() {
        return out;
    }
    for (y, word) in out.iter_mut().enumerate() {
        let row = &rows[y % rows.len()];
        for x in 0..32 {
            if !row.is_empty() && row[x % row.len()] {
                *word |= 1 << x;
            }
        }
    }
    out
}

const SOLID: Pattern = [u32::MAX; 32];
const HOLLOW: Pattern = [0; 32];

/// Sparse fills that stay apart when layers lie on each other.
fn hatch(n: usize) -> Pattern {
    let kinds: [&[&str]; 8] = [
        &["*...", ".*..", "..*.", "...*"],
        &["...*", "..*.", ".*..", "*..."],
        &["*...", "....", "..*.", "...."],
        &[
            "*.......", ".*.....*", "..*...*.", "...*.*..", "....*...", "...*.*..", "..*...*.", ".*.....*",
        ],
        &["****", "....", "....", "...."],
        &["*...", "*...", "*...", "*..."],
        &["*.*.", ".*.*"],
        &[
            "**......", ".**.....", "..**....", "...**...", "....**..", ".....**.", "......**", "*......*",
        ],
    ];
    tile(kinds[n % kinds.len()])
}

/// The colour of a layer number: the same in every file.
fn colour(layer: u16) -> u32 {
    // Golden-angle steps keep neighbouring numbers apart; the colours read on light and dark.
    let hue = (f64::from(layer) * 137.508 + 210.0) % 360.0;
    let (s, l) = (0.68, 0.52);
    let c = (1.0 - (2.0f64 * l - 1.0).abs()) * s;
    let x = c * (1.0 - ((hue / 60.0) % 2.0 - 1.0).abs());
    let (r, g, b) = match (hue / 60.0) as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let byte = |v: f64| ((v + l - c / 2.0) * 255.0).round().clamp(0.0, 255.0) as u32;
    byte(r) << 16 | byte(g) << 8 | byte(b)
}

/// The layers in the order to list and draw them: the `.lyp`'s own, then the rest by number.
pub fn styles(layers: &[(u16, u16)], lyp: Option<&str>) -> Vec<Style> {
    let entries = lyp.map(parse).unwrap_or_default();
    let mut order: HashMap<(u16, u16), usize> = HashMap::new();
    for (i, e) in entries.iter().enumerate() {
        order.entry((e.layer, e.datatype)).or_insert(i);
    }
    let mut out: Vec<(usize, Style)> = layers
        .iter()
        .enumerate()
        .map(|(index, &(layer, datatype))| {
            let at = order.get(&(layer, datatype)).copied();
            let entry = at.map(|i| &entries[i]);
            let frame = entry.and_then(|e| e.frame).unwrap_or_else(|| colour(layer));
            let style = Style {
                index,
                layer,
                datatype,
                name: entry.map(|e| e.name.clone()).unwrap_or_default(),
                frame,
                fill: entry.and_then(|e| e.fill).unwrap_or(frame),
                pattern: entry
                    .and_then(|e| e.pattern)
                    .unwrap_or_else(|| hatch(usize::from(layer) + 3 * usize::from(datatype))),
                visible: entry.is_none_or(|e| e.visible),
            };
            (at.unwrap_or(usize::MAX), style)
        })
        .collect();
    out.sort_by_key(|(at, s)| (*at, s.layer, s.datatype));
    out.into_iter().map(|(_, s)| s).collect()
}

fn unescape(text: &str) -> String {
    let text = text
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'");
    text.replace("&amp;", "&")
        .chars()
        .filter(|c| !c.is_control())
        .take(200)
        .collect()
}

fn hex(text: &str) -> Option<u32> {
    let digits = text.trim().strip_prefix('#')?;
    (digits.len() == 6)
        .then(|| u32::from_str_radix(digits, 16).ok())
        .flatten()
}

/// `20/0@1`, or with a name before it.
fn source(text: &str) -> Option<(u16, u16)> {
    let word = text.split_whitespace().find(|w| w.contains('/'))?;
    let (layer, datatype) = word.split('@').next()?.split_once('/')?;
    Some((layer.parse().ok()?, datatype.parse().ok()?))
}

#[derive(Default)]
struct Reading<'a> {
    /// Where this entry belongs in the file's order.
    place: usize,
    name: &'a str,
    source: &'a str,
    frame: &'a str,
    fill: &'a str,
    dither: &'a str,
    visible: &'a str,
}

/// The layers a `.lyp` describes, in its order. Anything it cannot read is left out.
pub fn parse(xml: &str) -> Vec<Entry> {
    let mut entries: Vec<(usize, Entry, String)> = Vec::new();
    let mut patterns: Vec<Pattern> = Vec::new();
    let mut open: Vec<Reading> = Vec::new();
    let mut lines: Option<Vec<&str>> = None;
    let mut places = 0;
    // Each piece is `name>text` of one tag.
    for piece in xml.split('<').skip(1) {
        let Some((tag, text)) = piece.split_once('>') else {
            continue;
        };
        let tag = tag.trim();
        match tag {
            "properties" | "group-members" if open.len() < NESTING => {
                places += 1;
                open.push(Reading {
                    place: places,
                    ..Reading::default()
                });
            }
            "/properties" | "/group-members" => {
                let Some(r) = open.pop() else { continue };
                if let Some((layer, datatype)) = source(r.source) {
                    if entries.len() < ENTRIES {
                        let entry = Entry {
                            layer,
                            datatype,
                            name: unescape(r.name.trim()),
                            frame: hex(r.frame),
                            fill: hex(r.fill),
                            pattern: None,
                            visible: r.visible.trim() != "false",
                        };
                        entries.push((r.place, entry, r.dither.trim().to_string()));
                    }
                }
            }
            "custom-dither-pattern" => lines = Some(Vec::new()),
            "line" => {
                if let Some(lines) = lines.as_mut().filter(|l| l.len() < 32) {
                    lines.push(text.trim());
                }
            }
            "/custom-dither-pattern" => {
                if let Some(lines) = lines.take().filter(|_| patterns.len() < PATTERNS) {
                    patterns.push(tile(&lines));
                }
            }
            _ => {
                let Some(r) = open.last_mut() else { continue };
                match tag {
                    "name" if lines.is_none() => r.name = text,
                    "source" => r.source = text,
                    "frame-color" => r.frame = text,
                    "fill-color" => r.fill = text,
                    "dither-pattern" => r.dither = text,
                    "visible" => r.visible = text,
                    _ => {}
                }
            }
        }
    }
    entries.sort_by_key(|(place, ..)| *place);
    entries
        .into_iter()
        .map(|(_, mut entry, dither)| {
            // I0 is solid and I1 hollow; KLayout's other built-in ones get one of ours.
            let number = |s: &str| s.parse::<usize>().ok();
            entry.pattern = match (
                dither.strip_prefix('I').and_then(number),
                dither.strip_prefix('C').and_then(number),
            ) {
                (Some(0), _) => Some(SOLID),
                (Some(1), _) => Some(HOLLOW),
                (Some(n), _) => Some(hatch(n)),
                (_, Some(n)) => patterns.get(n).copied(),
                _ => None,
            };
            entry
        })
        .collect()
}
