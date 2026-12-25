//! Lines of a file by place: forward, backward, and only those that match. Every walk has
//! a time to stop at and says where to go on from.

use std::ops::Range;
use std::time::Instant;

use memchr::{memchr, memmem, memrchr};
use serde::Serialize;

use super::super::content::iconv_convert;
use super::severity::{classify, Severity, HINTS};
use super::source::Source;

/// The most bytes of one line that are sent.
pub const LINE_CUT: usize = 4096;
/// A line longer than this is shown as more than one.
const LINE_MAX: u64 = 64 << 20;
const WINDOW: usize = 1 << 20;
pub const CHUNK: u64 = 1 << 20;
/// The most line text in one answer.
const PAGE_BYTES: usize = 1 << 20;

#[derive(Serialize, Debug)]
pub struct Line {
    /// Where the line begins and where the next one does.
    pub o: u64,
    pub e: u64,
    pub t: String,
    /// Bytes of the line that were not sent.
    #[serde(skip_serializing_if = "is_zero")]
    pub more: u64,
    /// False for a last line that has no newline yet.
    pub nl: bool,
    /// The line's number, from 1, when the index reaches it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub n: Option<u64>,
}

fn is_zero(n: &u64) -> bool {
    *n == 0
}

/// Text as UTF-8, or else as CP949, which Korean tools and editors still write.
pub fn decode(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(text) => text.to_string(),
        // Cut inside a character.
        Err(e) if e.error_len().is_none() => String::from_utf8_lossy(&bytes[..e.valid_up_to()]).into_owned(),
        Err(_) => iconv_convert("CP949", "UTF-8", bytes, true)
            .ok()
            .and_then(|utf8| String::from_utf8(utf8).ok())
            .unwrap_or_else(|| String::from_utf8_lossy(bytes).into_owned()),
    }
}

/// Reads lines, keeping the last piece read.
pub struct Reader<'a> {
    source: &'a Source,
    cut: usize,
    at: u64,
    bytes: Vec<u8>,
}

impl<'a> Reader<'a> {
    pub fn new(source: &'a Source) -> Self {
        Self { source, cut: LINE_CUT, at: 0, bytes: Vec::new() }
    }

    fn load(&mut self, from: u64) -> std::io::Result<()> {
        self.bytes = self.source.read(from, WINDOW)?;
        self.at = from;
        Ok(())
    }

    fn end(&self) -> u64 {
        self.at + self.bytes.len() as u64
    }

    /// The line that begins at `pos`, which is before the end of the file.
    pub fn line_at(&mut self, pos: u64) -> std::io::Result<Line> {
        let have_line = pos >= self.at && pos < self.end() && memchr(b'\n', &self.bytes[(pos - self.at) as usize..]).is_some();
        if !have_line && (pos != self.at || self.bytes.is_empty()) {
            self.load(pos)?;
        }
        let rest = &self.bytes[(pos - self.at).min(self.bytes.len() as u64) as usize..];
        let head = rest[..rest.len().min(self.cut + 1)].to_vec();
        let (e, nl) = match memchr(b'\n', rest) {
            Some(i) => (pos + i as u64 + 1, true),
            // The line goes on past what was read.
            None => line_end(self.source, pos + rest.len() as u64, pos + LINE_MAX)?,
        };
        let len = e - pos - nl as u64;
        let mut shown = &head[..head.len().min(len as usize).min(self.cut)];
        let more = len - shown.len() as u64;
        if nl && more == 0 {
            shown = shown.strip_suffix(b"\r").unwrap_or(shown);
        }
        Ok(Line { o: pos, e, t: decode(shown), more, nl, n: None })
    }

    /// Where the line that ends at `end` begins. `end` is after its newline, or the file's end.
    pub fn start_before(&mut self, end: u64) -> std::io::Result<u64> {
        let mut upto = end.saturating_sub(1);
        while upto > 0 && end - upto < LINE_MAX {
            if !(upto > self.at && upto <= self.end()) {
                self.load(upto.saturating_sub(WINDOW as u64))?;
            }
            let inside = &self.bytes[..(upto - self.at).min(self.bytes.len() as u64) as usize];
            if let Some(i) = memrchr(b'\n', inside) {
                return Ok(self.at + i as u64 + 1);
            }
            upto = self.at;
        }
        Ok(upto)
    }
}

/// Where the line that goes on at `from` ends, past its newline if it has one before `upto`.
fn line_end(source: &Source, from: u64, upto: u64) -> std::io::Result<(u64, bool)> {
    let mut at = from;
    while at < upto {
        let piece = source.read(at, CHUNK.min(upto - at) as usize)?;
        if piece.is_empty() {
            break;
        }
        if let Some(i) = memchr(b'\n', &piece) {
            return Ok((at + i as u64 + 1, true));
        }
        at += piece.len() as u64;
    }
    Ok((at, false))
}

pub struct Page {
    pub lines: Vec<Line>,
    /// Going forward, where to go on from; going back, where the walk got to.
    pub next: u64,
    /// The file's end (forward) or start (backward) was reached.
    pub done: bool,
}

impl Page {
    fn full(&self, max: usize) -> bool {
        self.lines.len() >= max || self.lines.iter().map(|l| l.t.len()).sum::<usize>() >= PAGE_BYTES
    }
}

#[derive(Clone)]
pub enum Matcher {
    Level { errors: bool, warnings: bool },
    Text { needles: Vec<Vec<u8>>, case: bool },
}

impl Matcher {
    pub fn text(query: &str, case: bool) -> Self {
        let folded = |mut bytes: Vec<u8>| {
            if !case {
                bytes.make_ascii_lowercase();
            }
            bytes
        };
        let mut needles = vec![folded(query.as_bytes().to_vec())];
        if !query.is_ascii() {
            if let Ok(korean) = iconv_convert("UTF-8", "CP949", query.as_bytes(), false) {
                needles.push(folded(korean));
            }
        }
        Matcher::Text { needles, case }
    }

    /// The lines of `chunk`, which holds whole lines, that match: where each begins in it.
    pub fn hits(&self, chunk: &[u8]) -> Vec<(usize, Option<Severity>)> {
        let lowered;
        let (needles, hay): (Vec<&[u8]>, &[u8]) = match self {
            Matcher::Level { .. } => {
                lowered = chunk.to_ascii_lowercase();
                (HINTS.to_vec(), &lowered)
            }
            Matcher::Text { needles, case } => {
                let hay = if *case {
                    chunk
                } else {
                    lowered = chunk.to_ascii_lowercase();
                    &lowered
                };
                (needles.iter().map(Vec::as_slice).collect(), hay)
            }
        };
        let mut starts = Vec::new();
        for needle in needles.iter().filter(|n| !n.is_empty()) {
            let finder = memmem::Finder::new(needle);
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
        match self {
            Matcher::Text { .. } => starts.into_iter().map(|at| (at, None)).collect(),
            Matcher::Level { errors, warnings } => starts
                .into_iter()
                .filter_map(|at| {
                    let line = &chunk[at..memchr(b'\n', &chunk[at..]).map_or(chunk.len(), |n| at + n)];
                    let found = classify(line)?;
                    let wanted = match found {
                        Severity::Error => *errors,
                        Severity::Warning => *warnings,
                    };
                    wanted.then_some((at, Some(found)))
                })
                .collect(),
        }
    }

    /// The lines of a chunk that match, by where each begins in the file.
    fn found(&self, source: &Source, chunk: &Chunk) -> std::io::Result<Vec<(u64, Option<Severity>)>> {
        let mut found: Vec<_> = self.hits(&chunk.bytes).into_iter().map(|(at, s)| (chunk.start + at as u64, s)).collect();
        if let (true, Some(rest)) = (found.is_empty(), &chunk.rest) {
            if self.within(source, rest)? {
                found.push((chunk.start, None));
            }
        }
        Ok(found)
    }

    /// Whether the rest of a long line holds the text. A level is told by how a line begins.
    fn within(&self, source: &Source, rest: &Range<u64>) -> std::io::Result<bool> {
        let Matcher::Text { needles, .. } = self else { return Ok(false) };
        // Pieces overlap, so that a match across two of them is found.
        let overlap = needles.iter().map(Vec::len).max().unwrap_or(1).saturating_sub(1) as u64;
        let mut from = rest.start.saturating_sub(overlap);
        while from + overlap < rest.end {
            let piece = source.read(from, CHUNK.min(rest.end - from) as usize)?;
            if !self.hits(&piece).is_empty() {
                return Ok(true);
            }
            if piece.len() as u64 <= overlap {
                break;
            }
            from += piece.len() as u64 - overlap;
        }
        Ok(false)
    }
}

/// The one line at `pos`, with up to `cut` of its bytes: a long record is read whole.
pub fn whole_line(source: &Source, pos: u64, cut: usize) -> std::io::Result<Line> {
    let mut reader = Reader::new(source);
    reader.cut = cut.min(WINDOW - 1);
    reader.line_at(pos)
}

/// Whole lines, about a chunk of them. A line longer than that comes alone: its first bytes,
/// and its newline if it has one.
pub struct Chunk {
    pub bytes: Vec<u8>,
    pub start: u64,
    pub end: u64,
    /// Where the bytes of a long line that were left out lie.
    rest: Option<Range<u64>>,
}

/// The lines from `pos`.
pub fn chunk_from(source: &Source, pos: u64) -> std::io::Result<Chunk> {
    let mut bytes = source.read(pos, CHUNK as usize)?;
    let mut end = pos + bytes.len() as u64;
    let mut rest = None;
    if end < source.size && !bytes.is_empty() {
        if let Some(i) = memrchr(b'\n', &bytes) {
            bytes.truncate(i + 1);
            end = pos + i as u64 + 1;
        } else {
            let (upto, nl) = line_end(source, end, pos + LINE_MAX)?;
            rest = (upto > end).then_some(end..upto);
            end = upto;
            if nl {
                bytes.push(b'\n');
            }
        }
    }
    Ok(Chunk { bytes, start: pos, end, rest })
}

/// The lines that end at `end`.
fn chunk_before(reader: &mut Reader, end: u64) -> std::io::Result<Chunk> {
    let mut start = end.saturating_sub(CHUNK);
    let mut bytes = reader.source.read(start, (end - start) as usize)?;
    let mut rest = None;
    if start > 0 {
        match memchr(b'\n', &bytes) {
            Some(i) if i + 1 < bytes.len() => {
                bytes.drain(..=i);
                start += i as u64 + 1;
            }
            _ => {
                start = reader.start_before(end)?;
                bytes = reader.source.read(start, CHUNK.min(end - start) as usize)?;
                rest = (end - start > CHUNK).then(|| start + CHUNK..end);
            }
        }
    }
    Ok(Chunk { bytes, start, end, rest })
}

pub fn forward(source: &Source, at: u64, max: usize, matcher: Option<&Matcher>, deadline: Instant) -> std::io::Result<Page> {
    let mut page = Page { lines: Vec::new(), next: at.min(source.size), done: false };
    let mut reader = Reader::new(source);
    while page.next < source.size && !page.full(max) {
        match matcher {
            None => {
                let line = reader.line_at(page.next)?;
                // Nothing is there any more: the file was cut short since it was opened.
                if line.e == page.next {
                    break;
                }
                page.next = line.e;
                page.lines.push(line);
            }
            Some(matcher) => {
                let chunk = chunk_from(source, page.next)?;
                if chunk.bytes.is_empty() {
                    break;
                }
                page.next = chunk.end;
                for (at, _) in matcher.found(source, &chunk)? {
                    let line = reader.line_at(at)?;
                    let after = line.e;
                    page.lines.push(line);
                    if page.full(max) {
                        page.next = after;
                        break;
                    }
                }
            }
        }
        if Instant::now() >= deadline {
            break;
        }
    }
    page.done = page.next >= source.size;
    Ok(page)
}

pub fn backward(source: &Source, end: u64, max: usize, matcher: Option<&Matcher>, deadline: Instant) -> std::io::Result<Page> {
    let mut page = Page { lines: Vec::new(), next: end.min(source.size), done: false };
    let mut reader = Reader::new(source);
    while page.next > 0 && !page.full(max) {
        match matcher {
            None => {
                let start = reader.start_before(page.next)?;
                let line = reader_line(source, start, page.next)?;
                if line.t.is_empty() && line.more > 0 {
                    break;
                }
                page.next = start;
                page.lines.push(line);
            }
            Some(matcher) => {
                let chunk = chunk_before(&mut reader, page.next)?;
                if chunk.bytes.is_empty() {
                    break;
                }
                page.next = chunk.start;
                for (at, _) in matcher.found(source, &chunk)?.into_iter().rev() {
                    page.lines.push(match chunk.rest {
                        Some(_) => reader_line(source, chunk.start, chunk.end)?,
                        None => reader.line_at(at)?,
                    });
                    if page.full(max) {
                        page.next = at;
                        break;
                    }
                }
            }
        }
        if Instant::now() >= deadline {
            break;
        }
    }
    page.lines.reverse();
    page.done = page.next == 0;
    Ok(page)
}

/// The line from `start` to `end`, both known, so only its head is read.
fn reader_line(source: &Source, start: u64, end: u64) -> std::io::Result<Line> {
    let head = source.read(start, (end - start).min(LINE_CUT as u64 + 2) as usize)?;
    let whole = end - start;
    let nl = if whole <= head.len() as u64 {
        head.last() == Some(&b'\n')
    } else {
        source.read(end - 1, 1)?.first() == Some(&b'\n')
    };
    let len = whole - nl as u64;
    let mut shown = &head[..head.len().min(len as usize).min(LINE_CUT)];
    let more = len - shown.len() as u64;
    if nl && more == 0 {
        shown = shown.strip_suffix(b"\r").unwrap_or(shown);
    }
    Ok(Line { o: start, e: end, t: decode(shown), more, nl, n: None })
}

#[derive(Serialize, Default, Debug)]
pub struct Counts {
    pub errors: u64,
    pub warnings: u64,
    pub matches: u64,
    /// Of the above, those on a last line that has no newline yet: it may still change.
    pub open_errors: u64,
    pub open_warnings: u64,
    pub open_matches: u64,
    /// Where to count on from; an unfinished last line is counted again.
    pub next: u64,
    pub done: bool,
}

pub fn count(source: &Source, from: u64, matcher: &Matcher, deadline: Instant) -> std::io::Result<Counts> {
    let mut counts = Counts { next: from.min(source.size), ..Counts::default() };
    let mut pos = counts.next;
    while pos < source.size {
        let chunk = chunk_from(source, pos)?;
        let (bytes, end) = (&chunk.bytes, chunk.end);
        if bytes.is_empty() {
            break;
        }
        let open_at = (end >= source.size && bytes.last() != Some(&b'\n'))
            .then(|| pos + memrchr(b'\n', bytes).map_or(0, |i| i as u64 + 1));
        for (at, severity) in matcher.found(source, &chunk)? {
            let open = open_at == Some(at);
            counts.matches += 1;
            counts.open_matches += open as u64;
            match severity {
                Some(Severity::Error) => {
                    counts.errors += 1;
                    counts.open_errors += open as u64;
                }
                Some(Severity::Warning) => {
                    counts.warnings += 1;
                    counts.open_warnings += open as u64;
                }
                None => {}
            }
        }
        counts.next = open_at.unwrap_or(end);
        pos = end;
        if Instant::now() >= deadline {
            break;
        }
    }
    counts.done = pos >= source.size;
    Ok(counts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::time::Duration;

    pub fn source(bytes: &[u8]) -> Source {
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(bytes).unwrap();
        Source { file: std::sync::Arc::new(file), size: bytes.len() as u64, id: "t".into(), gz: false, cut: false }
    }

    fn soon() -> Instant {
        Instant::now() + Duration::from_secs(20)
    }

    fn texts(page: &Page) -> Vec<&str> {
        page.lines.iter().map(|l| l.t.as_str()).collect()
    }

    #[test]
    fn lines_forward_and_back_agree() {
        let s = source(b"one\r\n\ntwo\nlast");
        let f = forward(&s, 0, 100, None, soon()).unwrap();
        assert_eq!(texts(&f), ["one", "", "two", "last"]);
        assert!(f.done && !f.lines[3].nl);
        let b = backward(&s, s.size, 100, None, soon()).unwrap();
        assert_eq!(texts(&b), ["one", "", "two", "last"]);
        assert!(b.done && !b.lines[3].nl && b.lines[2].nl);
        let tail = backward(&s, s.size, 2, None, soon()).unwrap();
        assert_eq!(texts(&tail), ["two", "last"]);
        assert_eq!((tail.next, tail.done), (6, false));
    }

    #[test]
    fn a_line_longer_than_the_window_is_cut_and_counted_as_one() {
        let mut bytes = b"a\n".to_vec();
        bytes.extend(vec![b'x'; 3 * WINDOW]);
        bytes.extend(b"\nz\n");
        let s = source(&bytes);
        let f = forward(&s, 0, 100, None, soon()).unwrap();
        assert_eq!(f.lines.len(), 3);
        assert_eq!((f.lines[1].t.len(), f.lines[1].more), (LINE_CUT, (3 * WINDOW - LINE_CUT) as u64));
        let b = backward(&s, s.size, 100, None, soon()).unwrap();
        assert_eq!(b.lines.iter().map(|l| l.o).collect::<Vec<_>>(), f.lines.iter().map(|l| l.o).collect::<Vec<_>>());
    }

    #[test]
    fn finds_and_counts_across_chunks() {
        let mut bytes = Vec::new();
        for n in 0..60_000 {
            match n % 10_000 {
                7 => bytes.extend(b"**ERROR: (X-1): bad\n"),
                8 => bytes.extend(b"WARNING: careful\n"),
                _ => bytes.extend(format!("plain line {n} 0 errors and nothing else to see\n").as_bytes()),
            }
        }
        bytes.extend(b"Error: unfinished");
        let s = source(&bytes);
        assert!(s.size > 2 * CHUNK);
        let level = Matcher::Level { errors: true, warnings: true };
        let c = count(&s, 0, &level, soon()).unwrap();
        assert_eq!((c.errors, c.warnings, c.open_errors, c.done), (7, 6, 1, true));
        assert_eq!(c.next, s.size - "Error: unfinished".len() as u64);
        let errors = Matcher::Level { errors: true, warnings: false };
        let last = backward(&s, s.size, 3, Some(&errors), soon()).unwrap();
        assert_eq!(texts(&last), ["**ERROR: (X-1): bad", "**ERROR: (X-1): bad", "Error: unfinished"]);
        let found = forward(&s, 0, 1, Some(&Matcher::text("LINE 45000 ", false)), soon()).unwrap();
        assert_eq!(found.lines.len(), 1);
        assert!(found.lines[0].t.starts_with("plain line 45000 "));
        let none = forward(&s, 0, 1, Some(&Matcher::text("LINE 45000 ", true)), soon()).unwrap();
        assert!(none.lines.is_empty() && none.done);
    }

    #[test]
    fn korean_in_cp949_is_read_and_found() {
        let korean = iconv_convert("UTF-8", "CP949", "합성 오류\n".as_bytes(), false).unwrap();
        let s = source(&korean);
        let page = forward(&s, 0, 9, Some(&Matcher::text("오류", false)), soon()).unwrap();
        assert_eq!(texts(&page), ["합성 오류"]);
    }

    /// Two records longer than a chunk, with a word in the places given, and a short one.
    fn records(at: [&[usize]; 2]) -> Vec<u8> {
        let mut bytes = Vec::new();
        for places in at {
            let mut line = vec![b'x'; 1_600_000];
            for &place in places {
                line[place..place + 6].copy_from_slice(b"needle");
            }
            bytes.extend(line);
            bytes.push(b'\n');
        }
        bytes.extend(b"short\n");
        bytes
    }

    #[test]
    fn a_line_longer_than_a_chunk_matches_once() {
        // At both ends, in the second part only, and over the place where the parts meet.
        let cases: [[&[usize]; 2]; 3] = [[&[0, 1_500_000]; 2], [&[1_500_000]; 2], [&[CHUNK as usize - 3], &[7]]];
        for at in cases {
            let s = source(&records(at));
            let needle = Matcher::text("needle", false);
            let counts = count(&s, 0, &needle, soon()).unwrap();
            assert_eq!((counts.matches, counts.done, counts.next), (2, true, s.size), "{at:?}");
            let starts = |page: Page| page.lines.iter().map(|l| (l.o, l.e)).collect::<Vec<_>>();
            let both = [(0, 1_600_001), (1_600_001, 3_200_002)];
            assert_eq!(starts(forward(&s, 0, 9, Some(&needle), soon()).unwrap()), both, "{at:?}");
            assert_eq!(starts(backward(&s, s.size, 9, Some(&needle), soon()).unwrap()), both, "{at:?}");
        }
        let s = source(&"Error: ".repeat(400_000).into_bytes());
        let counts = count(&s, 0, &Matcher::Level { errors: true, warnings: true }, soon()).unwrap();
        assert_eq!((counts.errors, counts.open_errors, counts.next), (1, 1, 0));
    }

    #[test]
    fn plain_lines_stop_when_the_time_is_up() {
        let file = tempfile::tempfile().unwrap();
        file.set_len(4 * LINE_MAX).unwrap();
        let s = Source { file: std::sync::Arc::new(file), size: 4 * LINE_MAX, id: "t".into(), gz: false, cut: false };
        let late = Instant::now();
        let f = forward(&s, 0, 1000, None, late).unwrap();
        assert_eq!((f.lines.len(), f.next, f.done), (1, LINE_MAX, false));
        let b = backward(&s, s.size, 1000, None, late).unwrap();
        assert_eq!((b.lines.len(), b.done), (1, false));
        assert!(b.next < s.size);
    }

    #[test]
    fn a_file_cut_short_while_it_is_read_has_no_made_up_lines() {
        let mut s = source(b"one\ntwo\n");
        s.size = 3 << 20;
        let f = forward(&s, 0, 1000, None, soon()).unwrap();
        assert_eq!((texts(&f), f.next, f.done), (vec!["one", "two"], 8, false));
        let b = backward(&s, s.size, 1000, None, soon()).unwrap();
        assert!(b.lines.is_empty() && !b.done, "{:?}", b.lines);
    }
}
