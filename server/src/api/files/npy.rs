//! NumPy files: what an array is (from its header, parsed here) and its first rows and columns.
//! Only the bytes of the values shown are read, and nothing is ever unpickled.

use std::fs::File;
use std::io::{BufReader, Read};
use std::os::unix::fs::FileExt;
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

use axum::extract::Query;
use axum::Json;
use serde::{Deserialize, Serialize};
use tokio::sync::Semaphore;

use crate::auth::Authed;
use crate::error::ApiError;

use super::archive::{broken, opened, shown, zip_directory, Member};
use super::safety::io_error;
use super::text::in_turn;

const ROWS: u64 = 100;
const COLUMNS: u64 = 50;
/// Arrays of one .npz that are listed.
const ARRAYS: usize = 1000;
const HEADER_MAX: usize = 64 * 1024;
const DIMENSIONS: usize = 32;
const DEPTH: usize = 8;
/// Characters of one string that are shown.
const STRING_CUT: usize = 200;
/// How far into a packed array its values are looked for, and for how long.
const UNPACK_MAX: u64 = 1 << 30;
const TIME: Duration = Duration::from_secs(10);

static TURNS: LazyLock<Arc<Semaphore>> = LazyLock::new(|| Arc::new(Semaphore::new(2)));

/// A value of the Python literal a header is written as.
#[derive(Debug)]
enum Literal {
    Text(String),
    Number(u64),
    Truth(bool),
    Sequence(Vec<Literal>),
    Map(Vec<(String, Literal)>),
}

struct Parser<'a> {
    rest: &'a [u8],
}

impl Parser<'_> {
    fn eat(&mut self, byte: u8) -> bool {
        self.rest = self.rest.trim_ascii_start();
        let found = self.rest.first() == Some(&byte);
        if found {
            self.rest = &self.rest[1..];
        }
        found
    }

    fn value(&mut self, depth: usize) -> Option<Literal> {
        if depth > DEPTH {
            return None;
        }
        self.rest = self.rest.trim_ascii_start();
        match *self.rest.first()? {
            quote @ (b'\'' | b'"') => {
                let mut out = Vec::new();
                let mut bytes = self.rest.iter().enumerate().skip(1);
                loop {
                    let (i, &b) = bytes.next()?;
                    match b {
                        b'\\' => out.push(*bytes.next()?.1),
                        _ if b == quote => {
                            self.rest = &self.rest[i + 1..];
                            return Some(Literal::Text(String::from_utf8_lossy(&out).into_owned()));
                        }
                        _ => out.push(b),
                    }
                }
            }
            b'0'..=b'9' => {
                let digits = self.rest.iter().take_while(|b| b.is_ascii_digit()).count();
                let number = std::str::from_utf8(&self.rest[..digits]).ok()?.parse().ok()?;
                self.rest = &self.rest[digits..];
                // Python 2 wrote long integers with an L.
                self.eat(b'L');
                Some(Literal::Number(number))
            }
            open @ (b'(' | b'[') => {
                let close = if open == b'(' { b')' } else { b']' };
                self.rest = &self.rest[1..];
                let mut items = Vec::new();
                while !self.eat(close) {
                    items.push(self.value(depth + 1)?);
                    if !self.eat(b',') {
                        return self.eat(close).then_some(Literal::Sequence(items));
                    }
                }
                Some(Literal::Sequence(items))
            }
            b'{' => {
                self.rest = &self.rest[1..];
                let mut items = Vec::new();
                while !self.eat(b'}') {
                    let Literal::Text(key) = self.value(depth + 1)? else { return None };
                    if !self.eat(b':') {
                        return None;
                    }
                    items.push((key, self.value(depth + 1)?));
                    if !self.eat(b',') {
                        return self.eat(b'}').then_some(Literal::Map(items));
                    }
                }
                Some(Literal::Map(items))
            }
            _ => {
                for (word, truth) in [(&b"True"[..], true), (b"False", false)] {
                    if let Some(rest) = self.rest.strip_prefix(word) {
                        self.rest = rest;
                        return Some(Literal::Truth(truth));
                    }
                }
                None
            }
        }
    }
}

#[derive(Debug, PartialEq, Clone, Copy)]
enum Kind {
    Bool,
    Int,
    Unsigned,
    Float,
    Complex,
    Bytes,
    Unicode,
}

#[derive(Debug, Clone, Copy)]
struct Scalar {
    kind: Kind,
    /// Bytes of one value in the file.
    size: u64,
    big: bool,
}

#[derive(Debug)]
struct Header {
    /// As NumPy names it, or as the file writes it.
    dtype: String,
    /// Why the values cannot be shown: "object", "structured" or "other".
    hidden: Option<&'static str>,
    scalar: Option<Scalar>,
    fortran: bool,
    shape: Vec<u64>,
}

/// The type a `descr` such as "<f8" names, when its values can be shown.
fn scalar(descr: &str) -> Option<(Scalar, String)> {
    let (order, rest) = match descr.as_bytes().first()? {
        b'<' | b'|' | b'=' => (false, &descr[1..]),
        b'>' => (true, &descr[1..]),
        _ => (false, descr),
    };
    let letter = *rest.as_bytes().first()?;
    let count: u64 = rest.get(1..)?.parse().ok()?;
    let bits = count.checked_mul(8)?;
    let (kind, size, name) = match (letter, count) {
        (b'b', 1) => (Kind::Bool, 1, "bool".to_string()),
        (b'i', 1 | 2 | 4 | 8) => (Kind::Int, count, format!("int{bits}")),
        (b'u', 1 | 2 | 4 | 8) => (Kind::Unsigned, count, format!("uint{bits}")),
        (b'f', 2 | 4 | 8) => (Kind::Float, count, format!("float{bits}")),
        (b'c', 8 | 16) => (Kind::Complex, count, format!("complex{bits}")),
        (b'S' | b'a', _) => (Kind::Bytes, count, format!("bytes{count}")),
        (b'U', _) => (Kind::Unicode, count.checked_mul(4)?, format!("str{count}")),
        _ => return None,
    };
    let name = if order && size > 1 { format!("{name} (big-endian)") } else { name };
    Some((Scalar { kind, size, big: order }, name))
}

fn header(text: &[u8]) -> Option<Header> {
    let mut parser = Parser { rest: text };
    let Literal::Map(items) = parser.value(0)? else { return None };
    if !parser.rest.trim_ascii().is_empty() || items.len() != 3 {
        return None;
    }
    let get = |key: &str| items.iter().find(|(k, _)| k == key).map(|(_, v)| v);
    let Literal::Truth(fortran) = *get("fortran_order")? else { return None };
    let Literal::Sequence(dims) = get("shape")? else { return None };
    if dims.len() > DIMENSIONS {
        return None;
    }
    let shape = dims.iter().map(|d| if let Literal::Number(n) = d { Some(*n) } else { None }).collect::<Option<Vec<_>>>()?;
    let (dtype, scalar, hidden) = match get("descr")? {
        Literal::Text(descr) => match scalar(descr) {
            Some((found, name)) => (name, Some(found), None),
            None if descr.trim_start_matches(['<', '>', '|', '=']).starts_with('O') => ("object".to_string(), None, Some("object")),
            None => (shown(descr.as_bytes()), None, Some("other")),
        },
        Literal::Sequence(fields) => {
            let names: Vec<&str> = fields
                .iter()
                .filter_map(|f| match f {
                    Literal::Sequence(pair) => match pair.first() {
                        Some(Literal::Text(name)) => Some(name.as_str()),
                        _ => None,
                    },
                    _ => None,
                })
                .take(20)
                .collect();
            (shown(format!("structured ({})", names.join(", ")).as_bytes()), None, Some("structured"))
        }
        _ => return None,
    };
    Some(Header { dtype, hidden, scalar, fortran, shape })
}

/// Where an array's bytes come from: a stretch of the file, or a packed member of a .npz, which is
/// only read forward.
enum Bytes<'a> {
    Stored { file: &'a File, at: u64, len: u64 },
    Packed { from: Box<dyn Read + 'a>, at: u64, deadline: Instant },
}

impl Bytes<'_> {
    /// Fills `out` from `offset`, which a packed array is asked in rising order.
    fn read(&mut self, offset: u64, out: &mut [u8]) -> bool {
        let Some(end) = offset.checked_add(out.len() as u64) else { return false };
        match self {
            Bytes::Stored { file, at, len } => end <= *len && file.read_exact_at(out, *at + offset).is_ok(),
            Bytes::Packed { from, at, deadline } => {
                let mut skipped = [0u8; 16 * 1024];
                if end > UNPACK_MAX || offset < *at {
                    return false;
                }
                while *at < offset {
                    let take = (offset - *at).min(skipped.len() as u64) as usize;
                    if Instant::now() >= *deadline || from.read_exact(&mut skipped[..take]).is_err() {
                        return false;
                    }
                    *at += take as u64;
                }
                *at = end;
                from.read_exact(out).is_ok()
            }
        }
    }
}

/// The header at the start of `bytes`, and where the values begin.
fn preamble(bytes: &mut Bytes) -> Option<(Header, u64)> {
    let mut start = [0u8; 8];
    if !bytes.read(0, &mut start) || !start.starts_with(b"\x93NUMPY") {
        return None;
    }
    let (at, len) = match start[6] {
        1 => {
            let mut len = [0u8; 2];
            bytes.read(8, &mut len).then(|| (10, u16::from_le_bytes(len) as usize))?
        }
        2 | 3 => {
            let mut len = [0u8; 4];
            bytes.read(8, &mut len).then(|| (12, u32::from_le_bytes(len) as usize))?
        }
        _ => return None,
    };
    if len > HEADER_MAX {
        return None;
    }
    let mut text = vec![0; len];
    if !bytes.read(at, &mut text) {
        return None;
    }
    Some((header(&text)?, at + len as u64))
}

fn half(bits: u16) -> f32 {
    let sign = if bits & 0x8000 != 0 { -1.0 } else { 1.0 };
    let (exponent, fraction) = (i32::from((bits >> 10) & 31), f32::from(bits & 0x3ff));
    sign * match exponent {
        0 => fraction * 2f32.powi(-24),
        31 if fraction == 0.0 => f32::INFINITY,
        31 => f32::NAN,
        e => (1.0 + fraction / 1024.0) * 2f32.powi(e - 15),
    }
}

/// A float as NumPy would write it, near enough.
fn float(bytes: &[u8]) -> String {
    let text = match *bytes {
        [a, b] => format!("{:?}", half(u16::from_le_bytes([a, b]))),
        [a, b, c, d] => format!("{:?}", f32::from_le_bytes([a, b, c, d])),
        _ => format!("{:?}", f64::from_le_bytes(bytes.try_into().unwrap_or_default())),
    };
    text.replace("NaN", "nan")
}

/// One value as text. `bytes` are its bytes as the file has them, strings perhaps cut short.
fn value(scalar: Scalar, mut bytes: Vec<u8>) -> String {
    if scalar.big && scalar.kind != Kind::Bytes {
        let part = match scalar.kind {
            Kind::Unicode => 4,
            Kind::Complex => bytes.len() / 2,
            _ => bytes.len(),
        };
        bytes.chunks_mut(part.max(1)).for_each(<[u8]>::reverse);
    }
    let integer = |signed: bool| {
        let fill = if signed && bytes.last().is_some_and(|b| b & 0x80 != 0) { 0xff } else { 0 };
        let mut wide = [fill; 8];
        wide[..bytes.len()].copy_from_slice(&bytes);
        wide
    };
    match scalar.kind {
        Kind::Bool => (if bytes[0] == 0 { "False" } else { "True" }).to_string(),
        Kind::Int => i64::from_le_bytes(integer(true)).to_string(),
        Kind::Unsigned => u64::from_le_bytes(integer(false)).to_string(),
        Kind::Float => float(&bytes),
        Kind::Complex => {
            let (re, im) = bytes.split_at(bytes.len() / 2);
            let im = float(im);
            let sign = if im.starts_with('-') { "" } else { "+" };
            format!("{}{sign}{im}j", float(re))
        }
        Kind::Bytes => {
            let end = bytes.iter().rposition(|&b| b != 0).map_or(0, |i| i + 1);
            shown(&bytes[..end]).chars().take(STRING_CUT).collect()
        }
        Kind::Unicode => {
            let text: String = bytes
                .chunks_exact(4)
                .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
                .map(|c| char::from_u32(c).unwrap_or('\u{fffd}'))
                .collect();
            shown(text.trim_end_matches('\0').as_bytes()).chars().take(STRING_CUT).collect()
        }
    }
}

#[derive(Serialize)]
struct Table {
    /// Which 2-D slice of an array of more dimensions: "[0, :, :]".
    slice: Option<String>,
    rows: Vec<Vec<Option<String>>>,
    total_rows: u64,
    total_columns: u64,
    /// Some values could not be read: the file ends before them, or they are too far in.
    short: bool,
}

/// The first rows and columns of the array whose values begin at `data`.
fn table(header: &Header, scalar: Scalar, bytes: &mut Bytes, data: u64) -> Table {
    let shape = &header.shape;
    let n = shape.len();
    let (total_rows, total_columns) = match n {
        0 => (1, 1),
        1 => (shape[0], 1),
        _ => (shape[n - 2], shape[n - 1]),
    };
    let empty = shape.contains(&0);
    let (rows, columns) = if empty { (0, 0) } else { (total_rows.min(ROWS), total_columns.min(COLUMNS)) };
    // How many values apart the next row and the next column lie.
    let product = |dims: &[u64]| dims.iter().fold(1u64, |p, &d| p.saturating_mul(d));
    let (row_step, column_step) = match n {
        0 | 1 => (1, 0),
        _ if header.fortran => (product(&shape[..n - 2]), product(&shape[..n - 1])),
        _ => (total_columns, 1),
    };
    let mut cells: Vec<(u64, usize, usize)> = (0..rows)
        .flat_map(|r| (0..columns).map(move |c| (r.saturating_mul(row_step).saturating_add(c.saturating_mul(column_step)), r as usize, c as usize)))
        .collect();
    cells.sort_unstable();
    let mut out = vec![vec![None; columns as usize]; rows as usize];
    let most = if matches!(scalar.kind, Kind::Bytes | Kind::Unicode) { STRING_CUT as u64 * 4 } else { 16 };
    let take = scalar.size.min(most) as usize;
    let mut short = false;
    for (index, r, c) in cells {
        let mut one = vec![0; take];
        let at = index.checked_mul(scalar.size).and_then(|at| at.checked_add(data));
        if take == 0 {
            out[r][c] = Some(String::new());
        } else if at.is_some_and(|at| bytes.read(at, &mut one)) {
            out[r][c] = Some(value(scalar, one));
        } else {
            short = true;
        }
    }
    let slice = (n > 2).then(|| format!("[{}:, :]", "0, ".repeat(n - 2)));
    Table { slice, rows: out, total_rows, total_columns, short }
}

#[derive(Serialize, Default)]
struct Array {
    name: String,
    dtype: String,
    shape: Vec<u64>,
    fortran: bool,
    hidden: Option<&'static str>,
}

#[derive(Serialize)]
pub struct Answer {
    arrays: Vec<Array>,
    /// There are more arrays than are listed.
    cut: bool,
    chosen: usize,
    table: Option<Table>,
}

/// The values of a member of a .npz, when it is packed in a way that is read.
fn member<'a>(file: &'a File, len: u64, member: &Member, deadline: Instant) -> Option<Bytes<'a>> {
    let mut local = [0u8; 30];
    file.read_exact_at(&mut local, member.at).ok()?;
    if !local.starts_with(b"PK\x03\x04") || local[6] & 1 != 0 {
        return None;
    }
    let lengths = u64::from(u16::from_le_bytes([local[26], local[27]])) + u64::from(u16::from_le_bytes([local[28], local[29]]));
    let at = member.at.checked_add(30 + lengths)?;
    let packed = member.packed.min(len.checked_sub(at)?);
    match u16::from_le_bytes([local[8], local[9]]) {
        0 => Some(Bytes::Stored { file, at, len: packed.min(member.size) }),
        8 => {
            let from = flate2::read::DeflateDecoder::new(BufReader::new(Section { file, at, end: at + packed }));
            Some(Bytes::Packed { from: Box::new(from), at: 0, deadline })
        }
        _ => None,
    }
}

/// A stretch of a file, read without moving the file's place.
struct Section<'a> {
    file: &'a File,
    at: u64,
    end: u64,
}

impl Read for Section<'_> {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        let room = out.len().min(self.end.saturating_sub(self.at) as usize);
        let got = self.file.read_at(&mut out[..room], self.at)?;
        self.at += got as u64;
        Ok(got)
    }
}

/// The array in `bytes`, and its table when it is the one wanted.
fn array(name: String, bytes: Option<Bytes>, wanted: bool) -> (Array, Option<Table>) {
    let found = bytes.and_then(|mut bytes| preamble(&mut bytes).map(|(header, data)| (header, data, bytes)));
    let Some((header, data, mut bytes)) = found else {
        return (Array { name, hidden: Some("broken"), ..Array::default() }, None);
    };
    let table = header.scalar.filter(|_| wanted).map(|scalar| table(&header, scalar, &mut bytes, data));
    (Array { name, dtype: header.dtype, shape: header.shape, fortran: header.fortran, hidden: header.hidden }, table)
}

fn read(file: File, len: u64, wanted: usize) -> Result<Answer, ApiError> {
    let deadline = Instant::now() + TIME;
    let mut head = [0u8; 6];
    let got = file.read_at(&mut head, 0).map_err(io_error)?;
    if head[..got] == *b"\x93NUMPY" {
        let (one, table) = array(String::new(), Some(Bytes::Stored { file: &file, at: 0, len }), true);
        if one.hidden == Some("broken") {
            return Err(broken());
        }
        return Ok(Answer { arrays: vec![one], cut: false, chosen: 0, table });
    }
    let mut members = Vec::new();
    let mut cut = false;
    zip_directory(&file, len, |m| {
        if m.name.ends_with(b".npy") {
            if members.len() == ARRAYS {
                cut = true;
            } else {
                members.push(m);
            }
        }
        !cut && Instant::now() < deadline
    })?;
    let chosen = wanted.min(members.len().saturating_sub(1));
    let mut table = None;
    let arrays = members
        .iter()
        .enumerate()
        .map(|(i, m)| {
            let name = shown(&m.name[..m.name.len() - 4]);
            let (one, found) = array(name, member(&file, len, m, deadline), i == chosen);
            table = table.take().or(found);
            one
        })
        .collect();
    Ok(Answer { arrays, cut, chosen, table })
}

#[derive(Deserialize)]
pub struct Wanted {
    path: String,
    #[serde(default)]
    array: usize,
}

pub async fn show(Authed(_): Authed, Query(wanted): Query<Wanted>) -> Result<Json<Answer>, ApiError> {
    let (file, len) = opened(&wanted.path).await?;
    in_turn(&TURNS, move || read(file, len, wanted.array)).await?.map(Json)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    proptest! {
        #[test]
        fn no_header_makes_the_parser_panic(text in prop::collection::vec(any::<u8>(), 0..300)) {
            let _ = header(&text);
        }

        #[test]
        fn nor_one_that_is_nearly_right(descr in "[<>|=]?[a-zO]?[0-9]{0,22}", dims in "[0-9, L()\\[\\]]{0,60}") {
            let _ = header(format!("{{'descr': '{descr}', 'fortran_order': True, 'shape': ({dims}), }}").as_bytes());
        }
    }

    #[test]
    fn halves() {
        for (bits, value) in [(0x3c00, 1.0), (0xc000, -2.0), (0x3555, 0.33325195), (0x0001, 2f32.powi(-24)), (0x7c00, f32::INFINITY)] {
            assert_eq!(half(bits), value, "{bits:x}");
        }
        assert!(half(0x7e00).is_nan());
    }
}
