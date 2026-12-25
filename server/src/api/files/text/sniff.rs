//! What a text file is, from what it holds first and its name second.

use super::severity::classify;
use super::table::{self, Shape};

#[derive(Debug)]
pub struct Sniffed {
    /// "log", "netlist", "table", "json", "jsonl", "text" or "binary".
    pub kind: &'static str,
    /// Of a netlist or library: "spice", "spectre", "verilog", "lef", "def", "lib", "tcl", "sdc".
    pub dialect: Option<&'static str>,
    pub table: Option<Shape>,
}

/// Control bytes that text does not hold. A log may have a few, left by a rotation or a tool.
fn is_binary(bytes: &[u8]) -> bool {
    let odd = bytes.iter().filter(|&&b| b < 0x20 && !matches!(b, b'\t' | b'\n' | b'\r' | 0x0C | 0x1B | 0x08 | 0x07)).count();
    odd * 300 > bytes.len()
}

fn lines(bytes: &[u8]) -> impl Iterator<Item = &[u8]> {
    bytes.split(|&b| b == b'\n').map(|l| l.strip_suffix(b"\r").unwrap_or(l))
}

fn json(head: &[u8], extension: &str, whole: bool) -> Option<&'static str> {
    let text = head.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(head).trim_ascii_start();
    if !matches!(text.first(), Some(b'{' | b'[')) {
        return None;
    }
    let mut filled = lines(text).filter(|l| !l.trim_ascii().is_empty());
    let value = |l: &[u8]| {
        let l = l.trim_ascii();
        matches!(l.first(), Some(b'{' | b'[')) && serde_json::from_slice::<serde::de::IgnoredAny>(l).is_ok()
    };
    let (one, two) = (filled.next()?, filled.next());
    if two.is_some_and(|two| value(one) && value(two)) || (extension == "jsonl" || extension == "ndjson") && value(one) {
        return Some("jsonl");
    }
    // "{ "a": …", "[ {…", "[1, 2" — but not "[INFO] starting" nor Tcl's "{a b}".
    let next = text[1..].trim_ascii_start();
    let looks = match (text[0], next.first()) {
        (b'{', Some(b'"' | b'}')) => true,
        (b'[', Some(b'{' | b'[' | b'"' | b']')) => true,
        (b'[', Some(c)) if c.is_ascii_digit() || *c == b'-' => {
            let rest: &[u8] = &next[next.iter().take_while(|b| b.is_ascii_digit() || b"+-.eE".contains(b)).count()..];
            let rest = rest.trim_ascii_start();
            match rest.first() {
                Some(b',') => true,
                // "[1]" alone, not the "[1] start" of a log.
                Some(b']') => whole && rest[1..].trim_ascii().is_empty(),
                None => true,
                _ => false,
            }
        }
        _ => false,
    };
    (looks || extension == "json").then_some("json")
}

/// What the lines themselves say they are.
fn netlist(head: &[u8]) -> Option<&'static str> {
    let mut module = false;
    let mut verilog_more = false;
    let mut subckt = false;
    let mut ends = false;
    let mut lef = (false, false);
    let mut def = false;
    let mut procs = 0;
    let mut constraints = 0;
    for line in lines(head).take(4000) {
        let line = line.trim_ascii();
        let mut parts = line.split(|b| b.is_ascii_whitespace()).filter(|p| !p.is_empty());
        let Some(first) = parts.next() else { continue };
        let second = parts.next().unwrap_or_default();
        let lower = first.to_ascii_lowercase();
        match lower.as_slice() {
            b".subckt" | b".model" | b".include" | b".inc" | b".tran" | b".dc" | b".ac" => return Some("spice"),
            b".lib" | b".option" | b".param" | b".global" if !second.is_empty() => return Some("spice"),
            b"simulator" if second.starts_with(b"lang") => return Some("spectre"),
            b"subckt" => subckt = true,
            b"ends" => ends = true,
            b"module" => module |= second.first().is_some_and(|b| b.is_ascii_alphabetic() || *b == b'_' || *b == b'\\'),
            b"endmodule" | b"wire" | b"assign" | b"input" | b"`timescale" => verilog_more = true,
            _ => {}
        }
        match first {
            b"`timescale" => verilog_more = true,
            b"MACRO" => lef.0 = true,
            b"SITE" | b"SIZE" | b"LAYER" | b"UNITS" => lef.1 = true,
            b"DESIGN" if line.ends_with(b";") => def = true,
            b"proc" if line.ends_with(b"{") => procs += 1,
            b"create_clock" | b"set_input_delay" | b"set_output_delay" | b"set_load" => constraints += 1,
            _ => {}
        }
        if line.starts_with(b"library") && line[7..].trim_ascii_start().starts_with(b"(") {
            return Some("lib");
        }
    }
    if module && verilog_more {
        Some("verilog")
    } else if subckt && ends {
        Some("spectre")
    } else if def {
        Some("def")
    } else if lef.0 && lef.1 {
        Some("lef")
    } else if constraints >= 2 {
        Some("sdc")
    } else if procs >= 1 {
        Some("tcl")
    } else {
        None
    }
}

fn dialect_of(extension: &str) -> Option<&'static str> {
    Some(match extension {
        "sp" | "spi" | "cir" | "cdl" | "net" | "spf" | "pex" => "spice",
        "scs" => "spectre",
        "v" | "sv" | "vh" | "svh" | "vg" => "verilog",
        "lef" | "tlef" => "lef",
        "def" => "def",
        "lib" => "lib",
        "tcl" => "tcl",
        "sdc" => "sdc",
        _ => return None,
    })
}

/// How many lines of `bytes` read like a running tool's messages.
fn messages(bytes: &[u8]) -> usize {
    lines(bytes)
        .take(3000)
        .filter(|l| {
            let t = l.trim_ascii_start();
            classify(l).is_some()
                || [&b"**INFO"[..], b"Info:", b"INFO", b"Info-[", b"[INFO]", b"<CMD>", b"@(#)", b"Version:\t"].iter().any(|p| t.starts_with(p))
        })
        .count()
}

/// Source code, whose words about errors are not a log's.
const CODE: &[&str] = &[
    "ts", "tsx", "js", "jsx", "mjs", "cjs", "py", "rs", "c", "h", "cc", "cpp", "hpp", "go", "java", "kt", "swift", "rb",
    "php", "sh", "bash", "zsh", "fish", "css", "scss", "html", "htm", "xml", "lua", "jl", "nix", "toml", "yaml", "yml",
    "md", "markdown", "il", "ocn", "pl", "vhd", "vhdl", "tex", "bib",
];
const LOGS: &[&str] = &["log", "out", "err", "rpt", "sum", "summary", "messages", "stdout", "stderr", "logv"];

/// The extension, past a trailing `.gz`.
pub fn extension(name: &str) -> String {
    let name = name.to_lowercase();
    let name = name.strip_suffix(".gz").unwrap_or(&name);
    match name.rfind('.') {
        Some(dot) if dot > 0 => name[dot + 1..].to_string(),
        _ => String::new(),
    }
}

/// `head` is the file's beginning and `tail` its end (empty when the head is the whole file).
pub fn sniff(name: &str, head: &[u8], tail: &[u8], whole: bool) -> Sniffed {
    let plain = |kind| Sniffed { kind, dialect: None, table: None };
    let netlist_of = |dialect| Sniffed { kind: "netlist", dialect: Some(dialect), table: None };
    if is_binary(head) || is_binary(tail) {
        return plain("binary");
    }
    let extension = extension(name);
    let extension = extension.as_str();
    if let Some(kind) = json(head, extension, whole) {
        return plain(kind);
    }
    if CODE.contains(&extension) {
        return plain("text");
    }
    let said = messages(head) + messages(tail);
    let found = netlist(head);
    // A netlist by name stays one unless its lines read like a tool's messages.
    if let Some(named) = dialect_of(extension) {
        if said < 3 || found.is_some() {
            // ".lib" is Liberty or a SPICE model library: the content settles it.
            return netlist_of(found.unwrap_or(named));
        }
    }
    // "run.log", and "innovus.log3" or "run.log.1" of a rotation.
    let rotated = name.to_lowercase();
    if LOGS.iter().any(|l| extension.starts_with(l)) || rotated.contains(".log.") {
        return plain("log");
    }
    if let Some(dialect) = found {
        if said < 2 {
            return netlist_of(dialect);
        }
    }
    let table = || table::shape(head, whole).map(|shape| Sniffed { kind: "table", dialect: None, table: Some(shape) });
    if matches!(extension, "dat" | "csv" | "tsv" | "txt") {
        if let Some(found) = table() {
            return found;
        }
    }
    if said >= 2 {
        return plain("log");
    }
    if extension != "csv" && extension != "tsv" {
        if let Some(found) = table() {
            return found;
        }
    }
    plain("text")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kind(name: &str, text: &str) -> (&'static str, Option<&'static str>) {
        let found = sniff(name, text.as_bytes(), b"", true);
        (found.kind, found.dialect)
    }

    #[test]
    fn content_first_then_the_name() {
        let innovus = "@(#)CDS: Innovus v21.1\n<CMD> init_design\n**WARN: (IMPEXT-3530): x\n";
        for name in ["run.out", "innovus", "innovus.log3", "run.txt", "x.log.gz"] {
            assert_eq!(kind(name, innovus).0, "log", "{name}");
        }
        assert_eq!(kind("a.log", "hello\n"), ("log", None));
        assert_eq!(kind("netlist", ".subckt inv a y\n.ends\n"), ("netlist", Some("spice")));
        assert_eq!(kind("top.txt", "`timescale 1ns/1ps\nmodule top;\nendmodule\n"), ("netlist", Some("verilog")));
        assert_eq!(kind("a.lib", "library (x) {\n}\n"), ("netlist", Some("lib")));
        assert_eq!(kind("a.lib", "* models\n.lib tt\n.endl\n"), ("netlist", Some("spice")));
        assert_eq!(kind("a.sp.gz", "* t\n"), ("netlist", Some("spice")));
        assert_eq!(kind("a.def", "VERSION 5.8 ;\nDESIGN x ;\n"), ("netlist", Some("def")));
        assert_eq!(kind("x.dat", "1 2\n3 4\n"), ("table", None));
        assert_eq!(kind("sweep", "1.0D0 2\n3.0D0 4\n"), ("table", None));
        assert_eq!(kind("r.json", "{\n \"a\": 1\n}\n"), ("json", None));
        assert_eq!(kind("events", "{\"a\":1}\n{\"a\":2}\n"), ("jsonl", None));
        assert_eq!(kind("flow", "[INFO] start\n[ERROR] stop\n"), ("log", None));
        assert_eq!(kind("flow", "[1] start\nplain\n"), ("text", None));
        assert_eq!(kind("main.py", "raise ValueError('x')\nError: a\nError: b\n"), ("text", None));
        assert_eq!(kind("readme.txt", "just words\n"), ("text", None));
        assert_eq!(sniff("x.log", &[0u8; 100], b"", true).kind, "binary");
        let mut holed = vec![b'a'; 10_000];
        holed[5] = 0;
        assert_eq!(sniff("x.log", &holed, b"", true).kind, "log");
    }
}
