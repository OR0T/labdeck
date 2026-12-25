//! The names a netlist or a library defines, with their lines, for the side list.

use std::time::Instant;

use memchr::{memchr, memchr_iter, memmem, memrchr};
use serde::Serialize;

use super::scan::{chunk_from, decode};
use super::severity::strip_ansi;
use super::source::Source;

const PER_ANSWER: usize = 2000;
const NAME_CUT: usize = 200;

#[derive(Serialize, Debug, PartialEq)]
pub struct Item {
    pub o: u64,
    /// The line, from 1.
    pub line: u64,
    pub kind: &'static str,
    pub name: String,
}

#[derive(Serialize)]
pub struct Outline {
    pub items: Vec<Item>,
    pub next: u64,
    /// The line, from 0, that begins at `next`.
    pub next_line: u64,
    pub done: bool,
}

fn needles(dialect: &str) -> &'static [&'static str] {
    match dialect {
        "spice" | "spectre" => &["subckt", ".lib"],
        "verilog" => &["module", "primitive", "interface", "package", "class"],
        "lef" => &["macro"],
        "def" => &["design", "components", "nets", "pins", "vias", "blockages", "regions", "groups"],
        "lib" => &["cell"],
        "tcl" | "sdc" => &["proc"],
        _ => &[],
    }
}

fn word(text: &str) -> &str {
    let end = text.find(|c: char| c.is_whitespace() || matches!(c, '(' | ')' | ';' | '#' | '{')).unwrap_or(text.len());
    &text[..end]
}

/// What a line defines, if it defines anything. Comment lines never do.
fn define(dialect: &str, line: &str) -> Option<(&'static str, String)> {
    let line = line.trim_start();
    let mut parts = line.split_whitespace();
    let first = parts.next()?;
    let after = |n: usize| {
        let mut rest = line;
        for _ in 0..n {
            rest = rest.trim_start_matches(|c: char| !c.is_whitespace()).trim_start();
        }
        rest
    };
    let named = |kind: &'static str, name: &str| (!name.is_empty()).then(|| (kind, name.chars().take(NAME_CUT).collect()));
    match dialect {
        "spice" | "spectre" => match first.to_ascii_lowercase().as_str() {
            ".subckt" | "subckt" => named("subckt", word(after(1))),
            "inline" if parts.next()?.eq_ignore_ascii_case("subckt") => named("subckt", word(after(2))),
            // ".lib tt" opens a section; ".lib 'file' tt" reads one.
            ".lib" if parts.clone().count() == 1 => named("section", word(after(1))),
            _ => None,
        },
        "verilog" => match first {
            "module" | "macromodule" | "primitive" | "interface" | "package" | "class" => {
                let name = word(after(1));
                // "module automatic x"
                let name = if matches!(name, "automatic" | "static") { word(after(2)) } else { name };
                let kind = match first {
                    "interface" => "interface",
                    "package" => "package",
                    "class" => "class",
                    "primitive" => "primitive",
                    _ => "module",
                };
                named(kind, name)
            }
            "virtual" if parts.next() == Some("class") => named("class", word(after(2))),
            _ => None,
        },
        "lef" => (first == "MACRO").then(|| word(after(1))).and_then(|n| named("macro", n)),
        "def" => match first {
            "DESIGN" => named("design", word(after(1))),
            "COMPONENTS" | "NETS" | "SPECIALNETS" | "PINS" | "VIAS" | "BLOCKAGES" | "REGIONS" | "GROUPS" => {
                let count = word(after(1));
                (!count.is_empty() && count.bytes().all(|b| b.is_ascii_digit()))
                    .then(|| ("section", format!("{first} {count}")))
            }
            _ => None,
        },
        "lib" => {
            let inner = line.strip_prefix("cell")?.trim_start().strip_prefix('(')?;
            let name = inner.split(')').next()?.trim().trim_matches('"');
            named("cell", name)
        }
        "tcl" | "sdc" => (first == "proc").then(|| word(after(1))).and_then(|n| named("proc", n)),
        _ => None,
    }
}

pub fn outline(source: &Source, from: u64, from_line: u64, dialect: &str, deadline: Instant) -> std::io::Result<Outline> {
    let needles = needles(dialect);
    let spice = matches!(dialect, "spice" | "spectre");
    let mut out = Outline { items: Vec::new(), next: from.min(source.size), next_line: from_line, done: needles.is_empty() };
    while !out.done && out.next < source.size && out.items.len() < PER_ANSWER {
        let pos = out.next;
        let found = chunk_from(source, pos)?;
        let (chunk, mut end) = (found.bytes, found.end);
        if chunk.is_empty() {
            break;
        }
        // SPICE does not care for case; the others do.
        let lowered = spice.then(|| chunk.to_ascii_lowercase());
        let hay = lowered.as_deref().unwrap_or(&chunk);
        let mut starts: Vec<usize> = Vec::new();
        for needle in needles {
            let needle = if dialect == "lef" || dialect == "def" { needle.to_ascii_uppercase() } else { needle.to_string() };
            let finder = memmem::Finder::new(&needle);
            let mut from = 0;
            while let Some(i) = finder.find(&hay[from..]) {
                let at = from + i;
                starts.push(memrchr(b'\n', &hay[..at]).map_or(0, |n| n + 1));
                // One hit is enough for a line.
                match memchr(b'\n', &hay[at..]) {
                    Some(n) => from = at + n + 1,
                    None => break,
                }
            }
        }
        starts.sort_unstable();
        starts.dedup();
        let mut counted = 0;
        let mut upto = chunk.len();
        let mut line = out.next_line;
        for (nth, at) in starts.into_iter().enumerate() {
            // Looking at a line takes a while, and a chunk may hold a hundred thousand.
            if out.items.len() >= PER_ANSWER || (nth > 0 && nth % 256 == 0 && Instant::now() >= deadline) {
                (upto, end) = (at, pos + at as u64);
                break;
            }
            line += memchr_iter(b'\n', &chunk[counted..at]).count() as u64;
            counted = at;
            let rest = &chunk[at..];
            let text = &rest[..memchr(b'\n', rest).unwrap_or(rest.len()).min(1000)];
            if let Some((kind, name)) = define(dialect, &decode(&strip_ansi(text))) {
                out.items.push(Item { o: pos + at as u64, line: line + 1, kind, name });
            }
        }
        out.next_line = line + memchr_iter(b'\n', &chunk[counted..upto]).count() as u64;
        out.next = end;
        if Instant::now() >= deadline {
            break;
        }
    }
    out.done = out.done || out.next >= source.size;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(dialect: &str, text: &str) -> Vec<(u64, String)> {
        use std::io::Write;
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(text.as_bytes()).unwrap();
        let source = Source { file: std::sync::Arc::new(file), size: text.len() as u64, id: "o".into(), gz: false, cut: false };
        let far = Instant::now() + std::time::Duration::from_secs(5);
        let found = outline(&source, 0, 0, dialect, far).unwrap();
        assert!(found.done);
        found.items.into_iter().map(|i| (i.line, i.name)).collect()
    }

    fn pairs(list: &[(u64, &str)]) -> Vec<(u64, String)> {
        list.iter().map(|(l, n)| (*l, n.to_string())).collect()
    }

    #[test]
    fn each_dialect_lists_what_it_defines() {
        let spice = "* .subckt commented\n.SUBCKT INVX1 A Y VDD VSS\n+ w=1u\n.ends\n  .subckt nand2 a b y\n.lib tt\n.lib 'x.lib' tt\n";
        assert_eq!(names("spice", spice), pairs(&[(2, "INVX1"), (5, "nand2"), (6, "tt")]));
        assert_eq!(names("spectre", "// subckt no\nsubckt amp (in out)\ninline subckt cell a b\n"), pairs(&[(2, "amp"), (3, "cell")]));
        let v = "// module no\nmodule top (\n  input a);\nendmodule\n  module\tsub#(parameter W=1)(input b);\n";
        assert_eq!(names("verilog", v), pairs(&[(2, "top"), (5, "sub")]));
        assert_eq!(names("lef", "VERSION 5.8 ;\nMACRO NAND2X1\nEND NAND2X1\n"), pairs(&[(2, "NAND2X1")]));
        assert_eq!(names("lib", "library (x) {\n  cell (\"AND2\") {\n   cell_rise(t) {}\n  }\n  cell(OR2){\n"), pairs(&[(2, "AND2"), (5, "OR2")]));
        assert_eq!(names("tcl", "# proc no\nproc run_it {a} {\n}\n"), pairs(&[(2, "run_it")]));
        assert_eq!(names("def", "DESIGN chip ;\nCOMPONENTS 12 ;\nEND COMPONENTS\nNETS 3 ;\n"), pairs(&[(1, "chip"), (2, "COMPONENTS 12"), (4, "NETS 3")]));
    }

    fn of(text: &str, from: (u64, u64), deadline: Instant) -> Outline {
        use std::io::Write;
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(text.as_bytes()).unwrap();
        let source = Source { file: std::sync::Arc::new(file), size: text.len() as u64, id: "o".into(), gz: false, cut: false };
        outline(&source, from.0, from.1, "lib", deadline).unwrap()
    }

    #[test]
    fn a_line_full_of_the_word_is_looked_at_once() {
        let started = Instant::now();
        let far = started + std::time::Duration::from_secs(60);
        assert!(of(&"cell".repeat(1 << 18), (0, 0), far).items.is_empty());
        assert!(started.elapsed().as_secs() < 2, "{:?}", started.elapsed());
    }

    #[test]
    fn a_line_longer_than_a_chunk_is_one_line() {
        let text = format!("{}\ncell(B) {{\n", "cell(A) ".repeat(300_000));
        let found = of(&text, (0, 0), Instant::now() + std::time::Duration::from_secs(60));
        let items: Vec<(u64, &str)> = found.items.iter().map(|i| (i.line, i.name.as_str())).collect();
        assert_eq!(items, [(1, "A"), (2, "B")]);
        assert_eq!((found.next_line, found.done), (3 - 1, true));
    }

    #[test]
    fn one_answer_holds_so_many_names_and_the_next_goes_on() {
        let text: String = (0..5000).map(|n| format!("cell(C{n})\n")).collect();
        let far = Instant::now() + std::time::Duration::from_secs(60);
        let (mut from, mut items, mut answers) = ((0, 0), Vec::new(), 0);
        loop {
            let part = of(&text, from, far);
            assert!(part.items.len() <= PER_ANSWER, "{}", part.items.len());
            answers += 1;
            items.extend(part.items);
            from = (part.next, part.next_line);
            if part.done {
                break;
            }
        }
        assert_eq!((answers, items.len()), (3, 5000));
        assert!(items.iter().enumerate().all(|(n, i)| i.line == n as u64 + 1 && i.name == format!("C{n}")));
    }
}
