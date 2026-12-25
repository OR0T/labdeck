//! Columns of numbers: telling a table from other text, and reducing a long one to what a
//! plot can draw.

use std::time::Instant;

use memchr::memchr;
use serde::Serialize;

use super::scan::{chunk_from, decode};
use super::source::Source;

pub const MAX_COLUMNS: usize = 64;
const SAMPLE_LINES: usize = 200;
/// How many parts of the file a plot keeps a low and a high of.
pub const BUCKETS: u64 = 1000;

#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct Shape {
    /// ",", "\t" or " " for any run of blanks.
    pub delim: char,
    pub columns: Vec<String>,
    /// Which columns hold numbers.
    pub numeric: Vec<bool>,
    /// Bytes before the first row of numbers.
    pub start: u64,
}

/// A number, also in Fortran's `1.0D-3`.
pub fn number(text: &str) -> Option<f64> {
    let text = text.trim().trim_matches('"');
    if !text.bytes().next().is_some_and(|b| b.is_ascii_digit() || matches!(b, b'+' | b'-' | b'.')) {
        return None;
    }
    let value = if text.bytes().any(|b| b == b'D' || b == b'd') {
        text.replace(['D', 'd'], "E").parse::<f64>().ok()
    } else {
        text.parse::<f64>().ok()
    };
    value.filter(|v| v.is_finite())
}

pub fn is_comment(line: &str) -> bool {
    let line = line.trim_start();
    line.starts_with(['#', '*', '%', '!', ';']) || line.starts_with("//")
}

fn split(line: &str, delim: char) -> impl Iterator<Item = &str> {
    let blanks = delim == ' ';
    let line = if blanks { line.trim() } else { line };
    line.split(move |c: char| if blanks { c == ' ' || c == '\t' } else { c == delim })
        .filter(move |f| !blanks || !f.is_empty())
        .map(str::trim)
}

/// The table a file's first lines show, if they show one.
pub fn shape(head: &[u8], whole: bool) -> Option<Shape> {
    let mut lines = Vec::new();
    let mut at = 0;
    while at < head.len() && lines.len() < SAMPLE_LINES {
        let end = memchr(b'\n', &head[at..]).map(|i| at + i);
        if end.is_none() && !whole {
            break;
        }
        let end = end.unwrap_or(head.len());
        let text = decode(head[at..end].strip_suffix(b"\r").unwrap_or(&head[at..end]));
        if !text.trim().is_empty() {
            lines.push((at as u64, text));
        }
        at = end + 1;
    }
    ['\t', ',', ' '].into_iter().find_map(|delim| shape_with(&lines, delim))
}

fn shape_with(lines: &[(u64, String)], delim: char) -> Option<Shape> {
    let data = lines.iter().filter(|(_, l)| !is_comment(l));
    let mut rows = Vec::new();
    for (at, line) in data {
        let fields: Vec<&str> = split(line, delim).take(MAX_COLUMNS + 1).collect();
        rows.push((*at, fields));
    }
    // The first row that is mostly numbers begins the data; a few lines may come before it.
    let mostly = |fields: &[&str]| {
        let numbers = fields.iter().filter(|f| number(f).is_some()).count();
        fields.len() >= 2 && numbers * 3 >= fields.len() * 2
    };
    let first = rows.iter().position(|(_, f)| mostly(f))?;
    if first > 10 {
        return None;
    }
    let width = rows[first].1.len();
    if width > MAX_COLUMNS {
        return None;
    }
    let body = &rows[first..];
    let good = body.iter().filter(|(_, f)| f.len() == width && mostly(f)).count();
    if good < 2 || good * 10 < body.len() * 8 {
        return None;
    }
    let numeric = (0..width)
        .map(|c| {
            let filled = body.iter().filter_map(|(_, f)| f.get(c)).filter(|f| !f.is_empty());
            let (mut numbers, mut all) = (0, 0);
            for field in filled {
                all += 1;
                numbers += number(field).is_some() as usize;
            }
            numbers > 0 && numbers * 10 >= all * 9
        })
        .collect();
    // Names: the line of text just above, or the last comment with as many words.
    let named = |line: &str, delim| {
        let fields: Vec<String> = split(line, delim).map(|f| f.trim_matches('"').to_string()).collect();
        (fields.len() == width && fields.iter().any(|f| number(f).is_none())).then_some(fields)
    };
    let start = rows[first].0;
    let above = lines.iter().take_while(|(at, _)| *at < start).collect::<Vec<_>>();
    let columns = above.iter().rev().find_map(|(_, line)| {
        if is_comment(line) {
            let bare = line.trim_start().trim_start_matches(['#', '*', '%', '!', ';', '/']).trim();
            named(bare, delim).or_else(|| named(bare, ' '))
        } else {
            named(line, delim)
        }
    });
    let columns = columns.unwrap_or_else(|| (1..=width).map(|n| n.to_string()).collect());
    Some(Shape { delim, columns, numeric, start })
}

/// Low and high of one column in one part of the file, each with its place on the x axis,
/// and the lowest above zero for a logarithmic axis.
#[derive(Serialize, Clone, Debug)]
pub struct Point {
    pub lo: (f64, f64),
    pub hi: (f64, f64),
    pub pos: Option<(f64, f64)>,
}

#[derive(Serialize)]
pub struct Bucket {
    pub b: u64,
    pub y: Vec<Option<Point>>,
}

#[derive(Serialize)]
pub struct Series {
    pub buckets: Vec<Bucket>,
    /// Rows read so far, counting from `from_row`.
    pub rows: u64,
    pub next: u64,
    pub done: bool,
}

/// `x` is a column, or None for the row's number.
#[allow(clippy::too_many_arguments)]
pub fn series(
    source: &Source,
    from: u64,
    from_row: u64,
    delim: char,
    x: Option<usize>,
    ys: &[usize],
    logx: bool,
    deadline: Instant,
) -> std::io::Result<Series> {
    let mut out = Series { buckets: Vec::new(), rows: from_row, next: from.min(source.size), done: false };
    while out.next < source.size {
        let pos = out.next;
        let chunk = chunk_from(source, pos)?;
        if chunk.bytes.is_empty() {
            break;
        }
        let mut at = 0;
        for line in chunk.bytes.split(|&b| b == b'\n') {
            let offset = pos + at as u64;
            at += line.len() + 1;
            let Ok(text) = std::str::from_utf8(&line[..line.len().min(16 * 1024)]) else { continue };
            let text = text.trim_end_matches('\r');
            if text.trim().is_empty() || is_comment(text) {
                continue;
            }
            let fields: Vec<&str> = split(text, delim).take(MAX_COLUMNS).collect();
            let at_x = match x {
                Some(column) => fields.get(column).and_then(|f| number(f)),
                None => Some((out.rows + 1) as f64),
            };
            let values: Vec<Option<f64>> = ys.iter().map(|&c| fields.get(c).and_then(|f| number(f))).collect();
            if values.iter().all(Option::is_none) {
                continue;
            }
            out.rows += 1;
            let Some(at_x) = at_x.filter(|&v| !logx || v > 0.0) else { continue };
            let b = (offset as u128 * BUCKETS as u128 / source.size.max(1) as u128) as u64;
            if out.buckets.last().is_none_or(|last| last.b != b) {
                out.buckets.push(Bucket { b, y: vec![None; ys.len()] });
            }
            let bucket = out.buckets.last_mut().expect("just pushed");
            for (slot, value) in bucket.y.iter_mut().zip(values) {
                let Some(v) = value else { continue };
                let here = (at_x, v);
                let point = slot.get_or_insert(Point { lo: here, hi: here, pos: None });
                if v < point.lo.1 {
                    point.lo = here;
                }
                if v > point.hi.1 {
                    point.hi = here;
                }
                if v > 0.0 && point.pos.is_none_or(|p| v < p.1) {
                    point.pos = Some(here);
                }
            }
        }
        out.next = chunk.end;
        if Instant::now() >= deadline {
            break;
        }
    }
    out.done = out.next >= source.size;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_with_fortran_exponents() {
        assert_eq!(number("1.0D-3"), Some(0.001));
        assert_eq!(number(" -2.5e+02 "), Some(-250.0));
        assert_eq!(number("nan"), None);
        assert_eq!(number("1e999"), None);
        assert_eq!(number("abc"), None);
    }

    #[test]
    fn a_table_is_told_from_text() {
        let dat = b"# sweep\n# vg id ig\n 0.0D0  1.0D-12  2.0D-15\n 0.1D0  1.5D-11  2.1D-15\n 0.2D0  3.0D-10  2.2D-15\n";
        let found = shape(dat, true).unwrap();
        assert_eq!((found.delim, found.columns), (' ', vec!["vg".to_string(), "id".into(), "ig".into()]));
        assert_eq!(found.start, 19);
        let csv = shape(b"name,freq,power\na,1.0,2.0\nb,2.0,3.5\nc,3.0,4.0\n", true).unwrap();
        assert_eq!((csv.delim, csv.numeric), (',', vec![false, true, true]));
        assert_eq!(shape(b"1\t2\n3\t4\n", true).unwrap().delim, '\t');
        assert!(shape(b"step 000000 loss 0.1234\nstep 000001 loss 0.1233\n", true).is_none());
        assert!(shape(b"name,city\nkim,seoul\nlee,busan\n", true).is_none());
        assert!(shape(b"hello\nworld\n", true).is_none());
    }

    #[test]
    fn a_long_table_is_reduced_to_lows_and_highs() {
        use std::io::Write;
        let mut text = String::from("# x y\n");
        for n in 0..100_000 {
            let y = if n == 54_321 { 1e6 } else { (n % 7) as f64 };
            text.push_str(&format!("{n} {y}\n"));
        }
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(text.as_bytes()).unwrap();
        let source = Source { file: std::sync::Arc::new(file), size: text.len() as u64, id: "s".into(), gz: false, cut: false };
        let far = Instant::now() + std::time::Duration::from_secs(20);
        let out = series(&source, 0, 0, ' ', Some(0), &[1], false, far).unwrap();
        assert!(out.done && out.rows == 100_000);
        assert!(out.buckets.len() <= BUCKETS as usize + 40);
        assert!(out.buckets.iter().any(|b| b.y[0].as_ref().is_some_and(|p| p.hi == (54_321.0, 1e6))), "the spike stays");
    }

    #[test]
    fn a_row_longer_than_a_chunk_is_one_row() {
        use std::io::Write;
        let text = format!("{}\n3 4\n", "1 2 ".repeat(500_000));
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(text.as_bytes()).unwrap();
        let source = Source { file: std::sync::Arc::new(file), size: text.len() as u64, id: "s".into(), gz: false, cut: false };
        let far = Instant::now() + std::time::Duration::from_secs(20);
        let out = series(&source, 0, 0, ' ', None, &[1], false, far).unwrap();
        assert_eq!((out.rows, out.done), (2, true));
    }
}
