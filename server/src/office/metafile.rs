//! EMF and WMF pictures, as SVG. `betteroffice-metafile` replays the records; here are its limits,
//! the two things GDI+ writes that it does not take, and the rule for when a picture is shown.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use super::package::Package;

/// The largest metafile that is replayed.
const INPUT_MAX: usize = 32 << 20;
/// For one document: how many metafiles are tried, their bytes, and the time they may take.
const TRIED_MAX: usize = 300;
const TRIED_BYTES: usize = 192 << 20;
const TRIED_TIME: Duration = Duration::from_secs(10);
/// What the replay leaves out or estimates that still shows the picture as it was meant.
/// Anything else it reports, the picture keeps its note.
const SLIGHT: [&str; 3] = ["text advanced by estimated widths", "EMF+ text wrapped by estimated widths", "EMF+ path gradients drawn flat"];

const EOF: u32 = 14;
const COMMENT: u32 = 70;

/// Whether the bytes start as an EMF or a WMF does.
pub fn is_metafile(bytes: &[u8]) -> bool {
    ooxml_metafile::is_metafile(bytes)
}

/// The picture as SVG, or none when it cannot be drawn as it should look.
/// The SVG holds no script or link, and no address but its own `data:` bitmaps.
pub fn to_svg(bytes: &[u8]) -> Option<String> {
    if bytes.len() > INPUT_MAX || !is_metafile(bytes) {
        return None;
    }
    // A parser that panics on some bytes gives no picture, and the document still opens.
    std::panic::catch_unwind(|| {
        if ooxml_metafile::is_wmf(bytes) {
            return replay(bytes).filter(|svg| draws(svg));
        }
        let records = records(bytes);
        let bytes = mended(bytes, &records);
        let svg = replay(&bytes)?;
        if draws(&svg) {
            return Some(svg);
        }
        // A file for both GDI and GDI+ whose GDI half draws nothing: play the GDI+ half.
        replay(&comments_only(&bytes)).filter(|svg| draws(svg))
    })
    .ok()
    .flatten()
}

fn replay(bytes: &[u8]) -> Option<String> {
    let svg = ooxml_metafile::to_svg(bytes).ok()?;
    svg.omissions.iter().all(|o| SLIGHT.contains(&o.what)).then_some(svg.markup)
}

fn draws(svg: &str) -> bool {
    ["<path", "<text", "<image"].iter().any(|tag| svg.contains(tag))
}

fn word(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at.checked_add(4)?)?.try_into().ok()?))
}

/// An EMF's records up to its EOF, each as its kind, place and length.
fn records(bytes: &[u8]) -> Vec<(u32, usize, usize)> {
    let mut out = Vec::new();
    let mut at = 0;
    while let (Some(kind), Some(size)) = (word(bytes, at), word(bytes, at + 4)) {
        let size = size as usize;
        if size < 8 || size > bytes.len() - at {
            break;
        }
        out.push((kind, at, size));
        at += size;
        if kind == EOF {
            break;
        }
    }
    out
}

/// GDI+ ends some files with an EOF record that lacks its last word, and writes Calibri's
/// apostrophe by its glyph number (859), which only that font could read back.
fn mended(bytes: &[u8], records: &[(u32, usize, usize)]) -> Vec<u8> {
    const GLYPH_INDEX: u32 = 0x10;
    let mut out = bytes.to_vec();
    // Which font handles are Calibri, the one selected, and those saved beneath it.
    let mut calibri: HashMap<u32, bool> = HashMap::new();
    let mut selected = false;
    let mut saved: Vec<bool> = Vec::new();
    for &(kind, at, size) in records {
        let Some(record) = bytes.get(at..at + size) else { break };
        match kind {
            // CreateFontIndirect: the face name is 28 bytes into the LOGFONT.
            82 => {
                let face = record.get(40..56).is_some_and(|f| f == b"C\0a\0l\0i\0b\0r\0i\0\0\0");
                if let Some(handle) = word(record, 8).filter(|_| calibri.len() < 4096) {
                    calibri.insert(handle, face);
                }
            }
            // SelectObject: other objects than fonts leave the font as it is.
            37 => selected = word(record, 8).and_then(|h| calibri.get(&h).copied()).unwrap_or(selected),
            33 if saved.len() < 256 => saved.push(selected),
            34 => {
                let back = word(record, 8).map_or(0, |v| (v as i32).unsigned_abs() as usize);
                if let Some(left) = saved.len().checked_sub(back).filter(|_| back > 0) {
                    selected = saved.get(left).copied().unwrap_or(selected);
                    saved.truncate(left);
                }
            }
            // ExtTextOutW: one glyph, its offset and the options.
            84 if selected => {
                let (Some(1), Some(from), Some(options)) = (word(record, 44), word(record, 48), word(record, 52)) else { continue };
                let from = from as usize;
                if options & GLYPH_INDEX == 0 || record.get(from..from.saturating_add(2)) != Some(&859u16.to_le_bytes()[..]) {
                    continue;
                }
                if let Some(glyph) = out.get_mut(at + from..at + from + 2) {
                    glyph.copy_from_slice(&0x2019u16.to_le_bytes());
                }
                if let Some(flags) = out.get_mut(at + 52..at + 56) {
                    flags.copy_from_slice(&(options & !GLYPH_INDEX).to_le_bytes());
                }
            }
            _ => {}
        }
    }
    if let Some(&(EOF, at, 16)) = records.last() {
        out.truncate(at);
        out.extend([EOF, 20, 0, 16, 20].iter().flat_map(|v| v.to_le_bytes()));
    }
    out
}

/// The header, the comments that carry EMF+, and the end.
fn comments_only(bytes: &[u8]) -> Vec<u8> {
    records(bytes)
        .into_iter()
        .filter(|&(kind, at, _)| at == 0 || kind == COMMENT || kind == EOF)
        .flat_map(|(_, at, size)| bytes.get(at..at + size).unwrap_or_default().iter().copied())
        .collect()
}

/// The verdict on each metafile a document names.
struct Tried<'a> {
    package: &'a mut Package,
    seen: HashMap<String, bool>,
    bytes: usize,
    since: Instant,
}

impl Tried<'_> {
    fn draws(&mut self, part: &str) -> bool {
        if let Some(&verdict) = self.seen.get(part) {
            return verdict;
        }
        let room = INPUT_MAX.min(TRIED_BYTES - self.bytes);
        let mut verdict = false;
        if self.seen.len() < TRIED_MAX && self.since.elapsed() < TRIED_TIME && !self.package.memory.clock.over() {
            if let Some(bytes) = self.package.peek(part, room) {
                self.bytes += bytes.len();
                verdict = to_svg(&bytes).is_some();
            }
        }
        self.seen.insert(part.to_string(), verdict);
        verdict
    }

    fn fails(&mut self, value: &Value) -> bool {
        let Some(part) = value.get("part").and_then(Value::as_str) else { return false };
        let lower = part.to_ascii_lowercase();
        (lower.ends_with(".emf") || lower.ends_with(".wmf")) && !self.draws(part)
    }

    /// Takes out of a model every picture that cannot be drawn, leaving its note.
    fn visit(&mut self, value: &mut Value) {
        match value {
            Value::Array(items) => items.iter_mut().for_each(|v| self.visit(v)),
            Value::Object(object) => {
                if object.get("image").is_some_and(|image| self.fails(image)) {
                    object.remove("image");
                    object.insert("mark".into(), "picture".into());
                }
                object.values_mut().for_each(|v| self.visit(v));
            }
            _ => return,
        }
        // What is left that names a part: a run of text, or a fill or background.
        if self.fails(value) {
            if value["k"] == "img" {
                value["k"] = "mark".into();
                value["label"] = "picture".into();
                if let Some(object) = value.as_object_mut() {
                    object.remove("part");
                }
            } else {
                *value = json!(null);
            }
        }
    }
}

pub(super) fn mark_undrawn(package: &mut Package, model: &mut Value) {
    Tried { package, seen: HashMap::new(), bytes: 0, since: Instant::now() }.visit(model);
}
