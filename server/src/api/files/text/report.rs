//! LVS and DRC results, told by what they hold: whether the check passed, and what failed.
//!
//! A wrong "passed" is the worst thing this can say. It is said only when the tool's own verdict
//! is found in its own place, nothing in the file speaks against it, and the file was read to its
//! end. Everything else is "failed" when something did fail, and otherwise "unknown".

use std::collections::{BTreeMap, HashMap};
use std::io::{BufReader, Read};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

use axum::extract::{Query, State};
use axum::Json;
use memchr::memchr;
use quick_xml::events::Event;
use serde::Serialize;
use tokio::sync::Semaphore;

use crate::app::AppState;
use crate::auth::Authed;
use crate::error::ApiError;

use super::super::safety::{decode_path, resolve_existing};
use super::scan::decode;
use super::source::{self, Source};

/// Failing items that are listed; the rest are only counted.
const ITEMS: usize = 1000;
/// Rules or categories that are kept count of.
const NAMES: usize = 20_000;
/// Bytes of one line that are looked at.
const LINE: usize = 4096;
const TIME: Duration = Duration::from_secs(20);
const DEPTH: usize = 64;
/// The most one element or text of an XML report may be.
const EVENT: u64 = 16 << 20;

static TURNS: LazyLock<Arc<Semaphore>> = LazyLock::new(|| Arc::new(Semaphore::new(2)));

#[derive(Serialize, Debug, PartialEq, Clone, Copy, Default)]
#[serde(rename_all = "lowercase")]
pub enum Verdict {
    Pass,
    Fail,
    #[default]
    Unknown,
}

#[derive(Serialize, Debug, Default)]
pub struct Item {
    pub title: String,
    pub detail: String,
    pub count: Option<u64>,
    /// How far under another item it stands.
    pub depth: usize,
    /// A byte of the line the item is about.
    pub at: u64,
}

#[derive(Serialize, Debug, Default)]
pub struct Report {
    pub kind: &'static str,
    pub verdict: Verdict,
    /// The tool's own words for the outcome.
    pub result: Option<String>,
    /// Violations in all.
    pub total: Option<u64>,
    pub items: Vec<Item>,
    /// More items than are listed.
    pub cut: bool,
    /// The file was read to its end.
    pub complete: bool,
    /// Things to say beside the verdict.
    pub notes: Vec<&'static str>,
}

impl Report {
    fn add(&mut self, item: Item) {
        if self.items.len() < ITEMS {
            self.items.push(item);
        } else {
            self.cut = true;
        }
    }

    fn note(&mut self, note: &'static str) {
        if !self.notes.contains(&note) {
            self.notes.push(note);
        }
    }
}

// Which report a file is.

fn lines_of(bytes: &[u8]) -> impl Iterator<Item = &[u8]> {
    bytes.split(|&b| b == b'\n').map(<[u8]>::trim_ascii_end)
}

/// The kind of report the beginning of a file says it is, when it plainly does.
pub fn recognise(head: &[u8]) -> Option<&'static str> {
    let head = head.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(head);
    if xml_root(head) == Some(b"report-database") {
        return Some("klayout");
    }
    let mut first = lines_of(head);
    let (one, two, three) = (first.next().unwrap_or_default(), first.next().unwrap_or_default(), first.next().unwrap_or_default());
    let mut words = one.split(|&b| b == b' ').filter(|w| !w.is_empty());
    let top = words.next().is_some() && words.next().and_then(number).is_some() && words.next().is_none();
    if top && !two.is_empty() && !two.contains(&b' ') && rule_header(three).is_some() {
        return Some("calibre-db");
    }
    let (mut system, mut lvs, mut summary, mut table) = (false, false, false, false);
    for line in lines_of(head).take(2000) {
        if line.trim_ascii_start().starts_with(b"##") {
            let squeezed: Vec<u8> = line.iter().copied().filter(|&b| b != b' ' && b != b'#').collect();
            system |= squeezed == b"CALIBRESYSTEM";
            lvs |= squeezed == b"LVSREPORT";
        }
        if line.starts_with(b"=== CALIBRE::DRC") && line.ends_with(b"SUMMARY REPORT") {
            return Some("calibre-drc");
        }
        summary |= line == b"Subcircuit summary:";
        table |= line.starts_with(b"Circuit 1: ") && memchr::memmem::find(line, b"|Circuit 2: ").is_some();
    }
    if system && lvs {
        Some("calibre-lvs")
    } else if summary && table {
        Some("netgen")
    } else {
        None
    }
}

/// The name of an XML file's outermost element.
fn xml_root(mut head: &[u8]) -> Option<&[u8]> {
    loop {
        head = head.trim_ascii_start();
        let end: &[u8] = if head.starts_with(b"<?") {
            b"?>"
        } else if head.starts_with(b"<!--") {
            b"-->"
        } else {
            let name = head.strip_prefix(b"<")?;
            return Some(&name[..name.iter().position(|b| b.is_ascii_whitespace() || *b == b'>' || *b == b'/')?]);
        };
        head = &head[memchr::memmem::find(head, end)? + end.len()..];
    }
}

fn number(word: &[u8]) -> Option<u64> {
    std::str::from_utf8(word).ok()?.parse().ok()
}

fn words(line: &[u8]) -> impl Iterator<Item = &[u8]> {
    line.split(u8::is_ascii_whitespace).filter(|w| !w.is_empty())
}

// Reading line by line.

/// The time a reading has, and whether anyone still waits for it.
struct Clock {
    until: Instant,
    stop: Arc<AtomicBool>,
}

impl Clock {
    fn over(&self) -> bool {
        self.stop.load(Ordering::Relaxed) || Instant::now() >= self.until
    }
}

/// Gives `each` every line with the byte it begins at. A long line is given only its beginning.
/// True when the whole file was read.
fn each_line(source: &Source, clock: &Clock, mut each: impl FnMut(u64, &[u8])) -> std::io::Result<bool> {
    let mut line = Vec::new();
    let (mut start, mut at) = (0, 0);
    while at < source.size {
        if clock.over() {
            return Ok(false);
        }
        let chunk = source.read(at, 1 << 20)?;
        if chunk.is_empty() {
            return Ok(false);
        }
        let mut rest = &chunk[..];
        while let Some(end) = memchr(b'\n', rest) {
            line.extend_from_slice(&rest[..end.min(LINE - line.len())]);
            each(start, line.trim_ascii_end());
            line.clear();
            rest = &rest[end + 1..];
            start = at + (chunk.len() - rest.len()) as u64;
        }
        line.extend_from_slice(&rest[..rest.len().min(LINE - line.len())]);
        at += chunk.len() as u64;
    }
    if !line.is_empty() {
        each(start, line.trim_ascii_end());
    }
    Ok(!source.cut)
}

/// The text of a line, to show.
fn text(line: &[u8]) -> String {
    decode(line.trim_ascii()).chars().take(400).collect()
}

// Calibre LVS.

/// The verdict a line of the report's boxed banner gives: "# CORRECT #", with nothing but the
/// drawing beside it.
fn banner(line: &[u8]) -> Option<&'static str> {
    let plain = |art: &[u8]| !art.iter().any(u8::is_ascii_alphanumeric);
    ["NOT COMPARED", "INCORRECT", "CORRECT"].into_iter().find(|word| {
        memchr::memmem::find(line, word.as_bytes()).is_some_and(|i| {
            let (before, after) = (&line[..i], &line[i + word.len()..]);
            before.ends_with(b" ")
                && after.starts_with(b" ")
                && before.trim_ascii_end().strip_suffix(b"#").is_some_and(plain)
                && after.trim_ascii_start().strip_prefix(b"#").is_some_and(plain)
        })
    })
}

fn discrepancies(section: &str) -> bool {
    ["INCORRECT ", "PROPERTY ERROR", "UNMATCHED ", "MISSING "].iter().any(|s| section.starts_with(s))
}

fn calibre_lvs(source: &Source, clock: &Clock, report: &mut Report) -> std::io::Result<()> {
    let mut section = String::new();
    let mut after_stars = false;
    let mut overall: Vec<&str> = Vec::new();
    let mut against = false;
    let mut cell = String::new();
    // Lines that still belong to the discrepancy listed last.
    let mut following = 0;
    report.complete = each_line(source, clock, |at, line| {
        let trimmed = line.trim_ascii();
        if trimmed.is_empty() {
            following = 0;
            return;
        }
        if trimmed.len() >= 20 && trimmed.iter().all(|&b| b == b'*') {
            (after_stars, following) = (true, 0);
            return;
        }
        // The two headings a verdict rests on are also known without the stars.
        if std::mem::take(&mut after_stars) || trimmed == b"OVERALL COMPARISON RESULTS" || words(trimmed).eq([&b"CELL"[..], b"SUMMARY"]) {
            // "CELL  SUMMARY" is written with two blanks.
            let title = words(trimmed).map(text).collect::<Vec<_>>().join(" ");
            let heading = !title.contains(':') && !title.starts_with('#') && !title.bytes().any(|b| b.is_ascii_lowercase());
            // "CELL COMPARISON RESULTS ( TOP LEVEL )" and the like.
            if heading || title.starts_with("CELL COMPARISON RESULTS") {
                section = title;
                return;
            }
        }
        if let Some(word) = banner(line) {
            if section == "OVERALL COMPARISON RESULTS" {
                overall.push(word);
            }
            against |= word != "CORRECT";
        } else if let Some(name) = trimmed.strip_prefix(b"LAYOUT CELL NAME:") {
            cell = text(name);
        } else if trimmed.starts_with(b"Error:") {
            against = true;
            report.add(Item { title: cell.clone(), detail: text(trimmed), at, ..Item::default() });
        } else if section == "CELL SUMMARY" {
            for word in ["NOT COMPARED", "INCORRECT"] {
                if let Some(names) = trimmed.strip_prefix(word.as_bytes()).filter(|n| n.starts_with(b" ")) {
                    against = true;
                    let names: Vec<String> = words(names).map(text).collect();
                    report.add(Item { title: names.join(" / "), detail: word.to_string(), at, ..Item::default() });
                }
            }
        } else if discrepancies(&section) {
            let digits = trimmed.iter().take_while(|b| b.is_ascii_digit()).count();
            let indent = line.len() - line.trim_ascii_start().len();
            if digits > 0 && indent <= 6 && trimmed[digits..].starts_with(b"  ") {
                against = true;
                let number = text(&trimmed[..digits]);
                let title = [section.as_str(), " #", &number, if cell.is_empty() { "" } else { " · " }, &cell].concat();
                report.add(Item { title, detail: text(&trimmed[digits..]), at, ..Item::default() });
                following = 3;
            } else if following > 0 && !trimmed.iter().all(|&b| b == b'-') {
                following -= 1;
                if let Some(last) = report.items.last_mut().filter(|_| !report.cut) {
                    last.detail = format!("{}\n{}", last.detail, text(trimmed));
                }
            }
        }
    })?;
    let failed = overall.iter().find(|&&w| w != "CORRECT");
    report.result = failed.or(overall.first()).map(|w| w.to_string());
    report.verdict = match (failed, overall.is_empty()) {
        (Some(_), _) => Verdict::Fail,
        (None, false) if !against && report.complete => Verdict::Pass,
        _ => Verdict::Unknown,
    };
    Ok(())
}

// Calibre DRC summary report.

fn calibre_drc(source: &Source, clock: &Clock, report: &mut Report) -> std::io::Result<()> {
    let mut counting = false;
    // What the report's own totals say: of rules run, and of results.
    let (mut executed, mut generated): (Option<u64>, Option<u64>) = (None, None);
    let mut rules: Vec<Item> = Vec::new();
    let (mut found, mut skipped, mut unread) = (false, false, false);
    report.complete = each_line(source, clock, |at, line| {
        let trimmed = line.trim_ascii();
        if let Some(title) = trimmed.strip_prefix(b"--- ") {
            counting = title == b"RULECHECK RESULTS STATISTICS";
        } else if counting && trimmed.starts_with(b"RULECHECK ") {
            let name = words(trimmed).nth(1).unwrap_or_default();
            let count = memchr::memmem::find(trimmed, b"TOTAL Result Count = ")
                .and_then(|i| words(&trimmed[i + 21..]).next())
                .and_then(number);
            let detail = match count {
                Some(0) => return,
                Some(_) => String::new(),
                None if trimmed.ends_with(b"NOT EXECUTED") => {
                    skipped = true;
                    "NOT EXECUTED".to_string()
                }
                None => {
                    unread = true;
                    text(trimmed)
                }
            };
            found |= count.is_some();
            if rules.len() < NAMES {
                rules.push(Item { title: text(name), detail, count, at, ..Item::default() });
            } else {
                report.cut = true;
            }
        } else if let Some(rest) = trimmed.strip_prefix(b"TOTAL DRC RuleChecks Executed:") {
            executed = words(rest).next().and_then(number);
        } else if let Some(rest) = trimmed.strip_prefix(b"TOTAL DRC Results Generated:") {
            let n = words(rest).next().and_then(number);
            // Reports written one after another: any that found something counts.
            generated = n.map(|n| n.max(generated.unwrap_or(0)));
        }
    })?;
    rules.sort_by_key(|r| std::cmp::Reverse(r.count));
    report.total = generated;
    report.verdict = if found || generated.is_some_and(|n| n > 0) {
        Verdict::Fail
    } else if generated == Some(0) && executed.is_some_and(|n| n > 0) && !skipped && !unread && report.complete {
        Verdict::Pass
    } else {
        Verdict::Unknown
    };
    if skipped {
        report.note("skipped");
    }
    rules.into_iter().for_each(|r| report.add(r));
    Ok(())
}

// Calibre DRC results database (ASCII).

/// "3 3 2 Jan 15 14:03:02 2024": the results of a rule, those before any limit, the lines of text
/// that follow, and when.
fn rule_header(line: &[u8]) -> Option<(u64, u64)> {
    let mut parts = words(line);
    let count = number(parts.next()?)?;
    number(parts.next()?)?;
    let lines = number(parts.next()?)?;
    let month = parts.next()?;
    b"JanFebMarAprMayJunJulAugSepOctNovDec".chunks(3).any(|m| m == month).then_some((count, lines))
}

fn calibre_db(source: &Source, clock: &Clock, report: &mut Report) -> std::io::Result<()> {
    let mut rules: Vec<Item> = Vec::new();
    let mut before = (0, Vec::new());
    // Of the rule being read: its lines of text still to come, and its results not yet seen.
    let (mut comments, mut awaited, mut total) = (0u64, 0u64, 0u64);
    // Whether a rule with results is the one being read, so its comment is kept.
    let mut listed = false;
    let mut short = false;
    report.complete = each_line(source, clock, |at, line| {
        if comments > 0 {
            comments -= 1;
            // The rule file's own path and title are not about this rule.
            if listed && !line.starts_with(b"Rule File") {
                if let Some(rule) = rules.last_mut().filter(|r| r.detail.len() < 1000) {
                    if !rule.detail.is_empty() {
                        rule.detail.push('\n');
                    }
                    rule.detail.push_str(&text(line));
                }
            }
        } else if let Some((count, lines)) = rule_header(line) {
            short |= awaited > 0;
            (comments, awaited) = (lines, count);
            total = total.saturating_add(count);
            listed = count > 0 && rules.len() < NAMES;
            report.cut |= count > 0 && rules.len() >= NAMES;
            if listed {
                rules.push(Item { title: text(&before.1), count: Some(count), at: before.0, ..Item::default() });
            }
        } else if (line.starts_with(b"p ") || line.starts_with(b"e ")) && words(line).count() == 3 {
            awaited = awaited.saturating_sub(1);
        }
        before.0 = at;
        before.1.clear();
        before.1.extend_from_slice(line);
    })?;
    report.complete &= !short && awaited == 0 && comments == 0;
    rules.sort_by_key(|r| std::cmp::Reverse(r.count));
    report.total = Some(total);
    // The database has no line that says it is whole or that the check passed.
    report.verdict = if total > 0 { Verdict::Fail } else { Verdict::Unknown };
    if total == 0 {
        report.note("no_verdict");
    }
    rules.into_iter().for_each(|r| report.add(r));
    Ok(())
}

// Netgen.

fn netgen(source: &Source, clock: &Clock, report: &mut Report) -> std::io::Result<()> {
    const MATCH: &str = "Circuits match uniquely.";
    let mut finals: Vec<String> = Vec::new();
    let mut awaiting = false;
    let (mut property, mut unfinished, mut failed_cells) = (false, false, false);
    let mut cell = String::new();
    report.complete = each_line(source, clock, |at, line| {
        let trimmed = line.trim_ascii();
        if trimmed.is_empty() {
            return;
        }
        let has = |what: &str| memchr::memmem::find(trimmed, what.as_bytes()).is_some();
        if let Some(rest) = trimmed.strip_prefix(b"Final result:") {
            unfinished = false;
            awaiting = rest.trim_ascii().is_empty();
            if !awaiting && finals.len() < ITEMS {
                finals.push(text(rest));
            }
        } else if std::mem::take(&mut awaiting) && finals.len() < ITEMS {
            finals.push(text(trimmed));
        }
        if trimmed == b"Subcircuit summary:" {
            // Another comparison, whose end has not come.
            unfinished = true;
        }
        if let Some(names) = line.strip_prefix(b"Circuit 1: ") {
            cell = text(names.split(|&b| b == b'|').next().unwrap_or_default());
        }
        if has("black box") {
            report.note("black_box");
        }
        failed_cells |= has("subcells failed to match");
        let wrong = has("property errors") || has("Property errors");
        property |= wrong;
        if wrong || has("do not match") || has("failed pin matching") || has("**Mismatch**") || has("(no matching") || has("with port errors") {
            report.add(Item { title: cell.clone(), detail: text(trimmed), at, ..Item::default() });
        }
    })?;
    let known_failure = |f: &String| ["do not match", "failed", "with port errors", "with property errors"].iter().any(|w| f.contains(w));
    let odd = finals.iter().find(|f| *f != MATCH);
    report.result = finals.iter().find(|f| known_failure(f)).or(odd).or(finals.first()).cloned();
    report.verdict = if finals.iter().any(known_failure) || (!finals.is_empty() && property) {
        Verdict::Fail
    } else if !finals.is_empty() && odd.is_none() && !failed_cells && !unfinished && report.complete {
        Verdict::Pass
    } else {
        Verdict::Unknown
    };
    if property {
        report.note("property");
    }
    // What differed on the way to a match is not a failure.
    if report.verdict == Verdict::Pass {
        report.items.clear();
        report.cut = false;
    }
    Ok(())
}

// KLayout report database (XML).

/// Reads the file for the XML reader, a piece at a time, and gives up when one piece of markup
/// grows too large to hold.
struct Feed<'a> {
    source: &'a Source,
    at: u64,
    /// Bytes given since the last event.
    since: Arc<std::sync::atomic::AtomicU64>,
}

impl Read for Feed<'_> {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        if self.since.fetch_add(out.len() as u64, Ordering::Relaxed) > EVENT {
            return Err(std::io::ErrorKind::InvalidData.into());
        }
        let got = self.source.read(self.at, out.len())?;
        out[..got.len()].copy_from_slice(&got);
        self.at += got.len() as u64;
        Ok(got.len())
    }
}

/// An item's category as the path of names it stands for: `'M1.W'.'sub rule'`, or `plain`.
fn category_path(written: &str) -> Vec<String> {
    let mut path = vec![String::new()];
    let (mut quoted, mut escaped) = (false, false);
    for c in written.trim().chars() {
        let last = path.len() - 1;
        match c {
            _ if escaped => {
                path[last].push(c);
                escaped = false;
            }
            '\\' if quoted => escaped = true,
            '\'' => quoted = !quoted,
            '.' if !quoted => path.push(String::new()),
            _ => path[last].push(c),
        }
    }
    path
}

#[derive(Default)]
struct Category {
    description: String,
    count: u64,
    at: u64,
}

#[derive(Default)]
struct Database {
    /// By the path of names; a parent's count includes its children's.
    categories: BTreeMap<Vec<String>, Category>,
    /// Items by their own category, as written.
    items: HashMap<String, (u64, u64)>,
    total: u64,
    over: bool,
}

/// Reads the whole database. None when it is not well formed or not read to its end.
fn database(source: &Source, clock: &Clock, found: &mut Database) -> Option<()> {
    let since = Arc::new(std::sync::atomic::AtomicU64::new(0));
    let feed = Feed { source, at: 0, since: since.clone() };
    let mut reader = quick_xml::Reader::from_reader(BufReader::with_capacity(64 * 1024, feed));
    let mut buffer = Vec::new();
    let mut open: Vec<String> = Vec::new();
    // The names of the categories now open.
    let mut within: Vec<String> = Vec::new();
    let mut value = String::new();
    let mut ended = false;
    let mut events = 0u64;
    loop {
        events += 1;
        if events.is_multiple_of(4096) && clock.over() {
            return None;
        }
        since.store(0, Ordering::Relaxed);
        buffer.clear();
        let at = reader.buffer_position();
        let in_items = open.get(1).is_some_and(|e| e == "items");
        let event = reader.read_event_into(&mut buffer).ok()?;
        let empty = matches!(event, Event::Empty(_));
        match event {
            Event::DocType(_) => return None,
            Event::Start(e) | Event::Empty(e) => {
                let name = e.name().as_ref().to_string();
                if open.is_empty() && (ended || name != "report-database") {
                    return None;
                }
                ended |= empty && open.is_empty();
                if in_items && open.len() == 2 && name == "item" {
                    found.total += 1;
                }
                value.clear();
                if !empty {
                    if open.len() >= DEPTH {
                        return None;
                    }
                    open.push(name);
                }
            }
            Event::End(_) => {
                let name = open.pop()?;
                ended |= open.is_empty();
                let above = open.last().map(String::as_str);
                if in_items {
                    if name == "category" && above == Some("item") {
                        let key = value.clone();
                        if found.items.len() < NAMES || found.items.contains_key(&key) {
                            found.items.entry(key).or_insert((0, at)).0 += 1;
                        } else {
                            found.over = true;
                        }
                    }
                } else if above == Some("category") && name == "name" {
                    within.truncate(open.iter().filter(|e| *e == "category").count() - 1);
                    within.push(value.clone());
                    if found.categories.len() < NAMES {
                        found.categories.entry(within.clone()).or_default().at = at;
                    } else {
                        found.over = true;
                    }
                } else if above == Some("category") && name == "description" {
                    if let Some(category) = found.categories.get_mut(&within) {
                        category.description = value.chars().take(400).collect();
                    }
                }
                value.clear();
            }
            Event::Text(e) if value.len() < LINE => value.push_str(&e.xml10_content()),
            Event::CData(e) if value.len() < LINE => value.push_str(&e.xml10_content()),
            Event::GeneralRef(e) => {
                let c = match e.resolve_char_ref() {
                    Ok(Some(c)) => c,
                    _ => match e.xml10_content().as_ref() {
                        "lt" => '<',
                        "gt" => '>',
                        "amp" => '&',
                        "quot" => '"',
                        "apos" => '\'',
                        _ => return None,
                    },
                };
                if value.len() < LINE {
                    value.push(c);
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    (ended && open.is_empty() && !source.cut).then_some(())
}

fn klayout(source: &Source, clock: &Clock, report: &mut Report) {
    let mut found = Database::default();
    report.complete = database(source, clock, &mut found).is_some();
    let Database { mut categories, items, total, over } = found;
    for (written, (count, at)) in items {
        let path = category_path(&written);
        for depth in 1..=path.len() {
            let category = categories.entry(path[..depth].to_vec()).or_default();
            category.count += count;
            // The first of its items is where to look.
            if category.at == 0 || depth == path.len() {
                category.at = at;
            }
        }
    }
    report.total = Some(total);
    report.cut = over;
    // The format has no line that says the check passed, or that it ran to its end.
    report.verdict = if total > 0 { Verdict::Fail } else { Verdict::Unknown };
    if report.complete && total == 0 {
        report.note("no_verdict");
    }
    // Those with violations, the most first, each followed by its own.
    let mut children: HashMap<&[String], Vec<(&Vec<String>, &Category)>> = HashMap::new();
    for (path, category) in categories.iter().filter(|(_, c)| c.count > 0) {
        children.entry(&path[..path.len() - 1]).or_default().push((path, category));
    }
    for list in children.values_mut() {
        list.sort_by_key(|(_, c)| std::cmp::Reverse(c.count));
    }
    let mut next: Vec<(&Vec<String>, &Category)> = children.get(&[][..]).into_iter().flatten().rev().copied().collect();
    while let Some((path, category)) = next.pop() {
        let title = shown_name(path);
        report.add(Item { title, detail: category.description.clone(), count: Some(category.count), depth: path.len() - 1, at: category.at });
        next.extend(children.get(&path[..]).into_iter().flatten().rev().copied());
    }
}

fn shown_name(path: &[String]) -> String {
    path.last().map(|n| n.chars().take(400).collect()).unwrap_or_default()
}

fn examine(kind: &'static str, source: &Source, clock: &Clock) -> std::io::Result<Report> {
    let mut report = Report { kind, ..Report::default() };
    match kind {
        "calibre-lvs" => calibre_lvs(source, clock, &mut report)?,
        "calibre-drc" => calibre_drc(source, clock, &mut report)?,
        "calibre-db" => calibre_db(source, clock, &mut report)?,
        "netgen" => netgen(source, clock, &mut report)?,
        _ => klayout(source, clock, &mut report),
    }
    Ok(report)
}

/// Tells a reading that its request is gone.
struct Gone(Arc<AtomicBool>);

impl Drop for Gone {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

pub async fn report(State(state): State<AppState>, Authed(_): Authed, Query(q): Query<super::Path>) -> Result<Json<Report>, ApiError> {
    let path = resolve_existing(&decode_path(&q.path)?).await?;
    let source = source::open(path, state.config.state_dir.join("textcache")).await?;
    let stop = Arc::new(AtomicBool::new(false));
    let _gone = Gone(stop.clone());
    let found = super::in_turn(&TURNS, move || {
        let clock = Clock { until: Instant::now() + TIME, stop };
        let head = source.read(0, super::HEAD)?;
        recognise(&head).map(|kind| examine(kind, &source, &clock)).transpose()
    })
    .await?;
    let found = found.map_err(super::io_error)?;
    found.map(Json).ok_or_else(|| ApiError::bad_request("not_report", "검사 결과 파일이 아닙니다."))
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn source(bytes: &[u8]) -> Source {
        use std::io::Write;
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(bytes).unwrap();
        Source { file: Arc::new(file), size: bytes.len() as u64, id: String::new(), gz: false, cut: false }
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(64))]
        #[test]
        fn no_bytes_make_a_parser_panic_or_pass(
            pieces in prop::collection::vec(prop_oneof![
                "[ -~]{0,40}", Just("#  CORRECT  #".to_string()), Just("*************************".to_string()),
                Just("--- RULECHECK RESULTS STATISTICS".to_string()), Just("RULECHECK a TOTAL Result Count = 1".to_string()),
                Just("<report-database><items>".to_string()), Just("</report-database>".to_string()),
                Just("<category>'a\\".to_string()), Just("Final result:".to_string()), Just("1 1 9 Jan".to_string()),
            ], 0..30)
        ) {
            let source = source(pieces.join("\n").as_bytes());
            let clock = Clock { until: Instant::now() + TIME, stop: Default::default() };
            for kind in ["calibre-lvs", "calibre-drc", "calibre-db", "netgen", "klayout"] {
                let report = examine(kind, &source, &clock).unwrap();
                prop_assert_ne!(report.verdict, Verdict::Pass, "{}", kind);
            }
        }
    }

    #[test]
    fn a_reading_out_of_time_passes_nothing() {
        let source = source(b"<report-database><categories><category><name>a</name></category></categories><items/></report-database>");
        let stopped = Clock { until: Instant::now(), stop: Default::default() };
        let lines = each_line(&source, &stopped, |_, _| panic!("read")).unwrap();
        assert!(!lines);
        let time = Clock { until: Instant::now() + TIME, stop: Default::default() };
        assert_eq!(examine("klayout", &source, &time).unwrap().total, Some(0));
    }

    #[test]
    fn lines_keep_their_places_across_pieces_and_long_ones_are_cut() {
        let mut bytes = vec![b'a'; (1 << 20) + 10];
        bytes.extend_from_slice(b"\nsecond\n\nfourth");
        let mut seen = Vec::new();
        let time = Clock { until: Instant::now() + TIME, stop: Default::default() };
        assert!(each_line(&source(&bytes), &time, |at, line| seen.push((at, line.len()))).unwrap());
        let second = (1 << 20) + 11;
        assert_eq!(seen, [(0, LINE), (second, 6), (second + 7, 0), (second + 8, 6)]);
    }
}
