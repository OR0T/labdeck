//! What an archive holds, listed without unpacking it: a zip by its directory at the end, a tar
//! by its headers. Names are only text to show; none is ever used as a path.

use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::os::unix::fs::FileExt;
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

use axum::extract::Query;
use axum::http::StatusCode;
use axum::Json;
use serde::{Deserialize, Serialize};
use tokio::sync::Semaphore;

use crate::auth::Authed;
use crate::error::ApiError;

use super::content::from_cp949;
use super::safety::{decode_path, io_error, open_regular_nonblock, resolve_existing};
use super::text::in_turn;

/// Entries listed; the rest are only counted.
const LIST_MAX: usize = 20_000;
/// Characters of a name that are shown.
const NAME_CUT: usize = 1024;
/// The most a tar.gz is unpacked to be listed, and the longest any archive is read.
const UNPACK_MAX: u64 = 1 << 30;
const TIME: Duration = Duration::from_secs(10);
/// The most of a long name or a PAX record that is kept.
const RECORD_MAX: u64 = 64 * 1024;

static TURNS: LazyLock<Arc<Semaphore>> = LazyLock::new(|| Arc::new(Semaphore::new(2)));

#[derive(Serialize)]
struct Item {
    name: String,
    dir: bool,
    link: bool,
    size: u64,
    /// "2024-03-01 12:00", or empty.
    date: String,
}

#[derive(Serialize, Default)]
pub struct Listing {
    entries: Vec<Item>,
    /// Entries seen, listed or not.
    count: u64,
    /// The bytes the entries seen say they unpack to.
    total: u64,
    /// More entries than are listed.
    cut: bool,
    /// Reading stopped before the archive's end, so `count` and `total` are not of all of it.
    partial: bool,
}

impl Listing {
    fn add(&mut self, name: &[u8], dir: bool, link: bool, size: u64, date: impl FnOnce() -> String) {
        self.count += 1;
        self.total = self.total.saturating_add(size);
        if self.entries.len() < LIST_MAX {
            self.entries.push(Item { name: shown(name), dir, link, size, date: date() });
        } else {
            self.cut = true;
        }
    }
}

/// A name as text to show: UTF-8, else CP949 as Korean tools on Windows write it. Control
/// characters and those that turn the direction of text are replaced.
pub fn shown(name: &[u8]) -> String {
    let text = match std::str::from_utf8(name) {
        Ok(text) => text.to_string(),
        Err(_) => from_cp949(name, false).unwrap_or_else(|| String::from_utf8_lossy(name).into_owned()),
    };
    text.chars()
        .take(NAME_CUT)
        .map(|c| if c.is_control() || matches!(c, '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}') { '\u{fffd}' } else { c })
        .collect()
}

pub fn broken() -> ApiError {
    ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, "broken", "파일이 손상되었거나 형식이 맞지 않습니다.")
}

/// The regular file at `raw`, and its size.
pub async fn opened(raw: &str) -> Result<(File, u64), ApiError> {
    let path = resolve_existing(&decode_path(raw)?).await?;
    let (file, stat) = tokio::task::spawn_blocking(move || open_regular_nonblock(&path, true))
        .await
        .map_err(|_| ApiError::internal("파일을 읽지 못했습니다."))?
        .map_err(|e| match e.kind() {
            std::io::ErrorKind::InvalidInput => ApiError::bad_request("not_a_file", "파일이 아닙니다."),
            _ => io_error(e),
        })?;
    Ok((file, stat.st_size.max(0) as u64))
}

#[derive(Deserialize)]
pub struct Wanted {
    path: String,
}

pub async fn list(Authed(_): Authed, Query(wanted): Query<Wanted>) -> Result<Json<Listing>, ApiError> {
    let (file, len) = opened(&wanted.path).await?;
    in_turn(&TURNS, move || read(file, len, Instant::now() + TIME)).await?.map(Json)
}

fn read(file: File, len: u64, deadline: Instant) -> Result<Listing, ApiError> {
    let mut head = [0u8; BLOCK];
    let got = file.read_at(&mut head, 0).map_err(io_error)?;
    if head[..got].starts_with(&[0x1f, 0x8b]) {
        let gz = flate2::read::MultiGzDecoder::new(BufReader::new(file));
        return tar(Tape::Packed { from: Box::new(gz), used: 0, deadline }, deadline);
    }
    // A tar is told by its first header, else by its end it is a zip: a tar may end in a zip it holds.
    if got == BLOCK && (summed(&head) || head == [0; BLOCK]) {
        return tar(Tape::Plain { from: BufReader::new(file), at: 0, len }, deadline);
    }
    zip_listing(&file, len, deadline)
}

/// One record of a zip's directory.
pub struct Member {
    pub name: Vec<u8>,
    pub size: u64,
    pub packed: u64,
    /// Where its local header begins in the file.
    pub at: u64,
    time: u16,
    date: u16,
}

fn le16(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}

fn le32(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

fn le64(b: &[u8], at: usize) -> u64 {
    u64::from(le32(b, at)) | u64::from(le32(b, at + 4)) << 32
}

/// Walks a zip's directory record by record, so that one of millions of entries takes no memory.
/// `each` says whether to go on; the answer is false when it stopped the walk.
pub fn zip_directory(file: &File, len: u64, mut each: impl FnMut(Member) -> bool) -> Result<bool, ApiError> {
    let tail_len = len.min(22 + 65_535 + 20 + 56);
    let mut tail = vec![0; tail_len as usize];
    file.read_exact_at(&mut tail, len - tail_len).map_err(io_error)?;
    let end = (0..tail.len().saturating_sub(21))
        .rev()
        .find(|&i| tail[i..].starts_with(b"PK\x05\x06") && i + 22 + usize::from(le16(&tail, i + 20)) <= tail.len())
        .ok_or_else(broken)?;
    let mut size = u64::from(le32(&tail, end + 12));
    let mut start = u64::from(le32(&tail, end + 16));
    let mut upto = len - tail_len + end as u64;
    // A zip past 4 GiB or 65,535 entries says where its directory is in a record before this one.
    if let Some(z) = end.checked_sub(20 + 56).filter(|&z| tail[z..].starts_with(b"PK\x06\x06") && tail[end - 20..].starts_with(b"PK\x06\x07")) {
        (size, start, upto) = (le64(&tail, z + 40), le64(&tail, z + 48), len - tail_len + z as u64);
    }
    let first = upto.checked_sub(size).ok_or_else(broken)?;
    // What stands in front of the zip, as in a self-running program.
    let before = first.checked_sub(start).ok_or_else(broken)?;

    let mut file = file;
    file.seek(SeekFrom::Start(first)).map_err(io_error)?;
    let mut records = BufReader::new(file.take(size));
    let mut left = size;
    while left > 0 {
        let mut fixed = [0u8; 46];
        records.read_exact(&mut fixed).map_err(|_| broken())?;
        if !fixed.starts_with(b"PK\x01\x02") {
            return Err(broken());
        }
        let lengths = [le16(&fixed, 28), le16(&fixed, 30), le16(&fixed, 32)].map(usize::from);
        let mut rest = vec![0; lengths.iter().sum()];
        records.read_exact(&mut rest).map_err(|_| broken())?;
        left = left.checked_sub(46 + rest.len() as u64).ok_or_else(broken)?;
        let mut member = Member {
            time: le16(&fixed, 12),
            date: le16(&fixed, 14),
            packed: u64::from(le32(&fixed, 20)),
            size: u64::from(le32(&fixed, 24)),
            at: u64::from(le32(&fixed, 42)),
            name: Vec::new(),
        };
        widen(&mut member, &rest[lengths[0]..lengths[0] + lengths[1]]);
        member.at = member.at.saturating_add(before);
        rest.truncate(lengths[0]);
        member.name = rest;
        if !each(member) {
            return Ok(false);
        }
    }
    Ok(true)
}

/// The sizes and place too large for the record's own fields, from its extra field.
fn widen(member: &mut Member, mut extra: &[u8]) {
    while extra.len() >= 4 {
        let (id, len) = (le16(extra, 0), usize::from(le16(extra, 2)));
        let Some(mut field) = extra.get(4..4 + len) else { return };
        if id == 1 {
            for value in [&mut member.size, &mut member.packed, &mut member.at] {
                if *value == u64::from(u32::MAX) && field.len() >= 8 {
                    *value = le64(field, 0);
                    field = &field[8..];
                }
            }
        }
        extra = &extra[4 + len..];
    }
}

fn zip_listing(file: &File, len: u64, deadline: Instant) -> Result<Listing, ApiError> {
    let mut listing = Listing::default();
    let whole = zip_directory(file, len, |m| {
        let dir = m.name.ends_with(b"/");
        let name = m.name.strip_suffix(b"/").unwrap_or(&m.name);
        listing.add(name, dir, false, m.size, || {
            let (year, month, day) = (1980 + (m.date >> 9), (m.date >> 5) & 15, m.date & 31);
            match m.date {
                0 => String::new(),
                _ => format!("{year}-{month:02}-{day:02} {:02}:{:02}", m.time >> 11, (m.time >> 5) & 63),
            }
        });
        !listing.count.is_multiple_of(1024) || Instant::now() < deadline
    })?;
    listing.partial = !whole;
    Ok(listing)
}

const BLOCK: usize = 512;

/// Whether a tar header's own sum holds.
fn summed(header: &[u8; BLOCK]) -> bool {
    let sum: u64 = header.iter().enumerate().map(|(i, &b)| u64::from(if (148..156).contains(&i) { b' ' } else { b })).sum();
    number(&header[148..156]) == Some(sum)
}

/// A number of a tar header: octal digits, or binary when the first bit says so.
fn number(field: &[u8]) -> Option<u64> {
    if field.first().is_some_and(|b| b & 0x80 != 0) {
        return field.iter().skip(1).try_fold(u64::from(field[0] & 0x7f), |n, &b| n.checked_mul(256)?.checked_add(b.into()));
    }
    let digits = field.iter().skip_while(|&&b| b == b' ').take_while(|&&b| b != b' ' && b != 0);
    digits.into_iter().try_fold(0u64, |n, &b| {
        (b'0'..=b'7').contains(&b).then_some(())?;
        n.checked_mul(8)?.checked_add(u64::from(b - b'0'))
    })
}

/// A field of a header up to its first zero byte.
fn text(field: &[u8]) -> &[u8] {
    &field[..field.iter().position(|&b| b == 0).unwrap_or(field.len())]
}

/// Where a tar's bytes come from. A plain one is sought over; a packed one is unpacked as far
/// as the limits allow.
enum Tape {
    Plain { from: BufReader<File>, at: u64, len: u64 },
    Packed { from: Box<dyn Read + Send>, used: u64, deadline: Instant },
}

impl Tape {
    /// Fills `out`, or says that the archive ends or the limits are reached.
    fn fill(&mut self, out: &mut [u8]) -> bool {
        match self {
            Tape::Plain { from, at, .. } => {
                *at += out.len() as u64;
                from.read_exact(out).is_ok()
            }
            Tape::Packed { from, used, .. } => {
                *used += out.len() as u64;
                *used <= UNPACK_MAX && from.read_exact(out).is_ok()
            }
        }
    }

    fn skip(&mut self, n: u64) -> bool {
        match self {
            Tape::Plain { from, at, len } => {
                *at = at.saturating_add(n);
                *at <= *len && i64::try_from(n).is_ok_and(|n| from.seek_relative(n).is_ok())
            }
            Tape::Packed { from, used, deadline } => {
                let mut piece = [0u8; 64 * 1024];
                let mut left = n;
                while left > 0 {
                    let take = left.min(piece.len() as u64) as usize;
                    *used += take as u64;
                    if *used > UNPACK_MAX || Instant::now() >= *deadline || from.read_exact(&mut piece[..take]).is_err() {
                        return false;
                    }
                    left -= take as u64;
                }
                true
            }
        }
    }

    /// The first `RECORD_MAX` bytes of the next `size`, and past their padding.
    fn record(&mut self, size: u64) -> Option<Vec<u8>> {
        let mut out = vec![0; size.min(RECORD_MAX) as usize];
        (self.fill(&mut out) && self.skip(padded(size)? - out.len() as u64)).then_some(out)
    }
}

/// `size` rounded up to whole blocks.
fn padded(size: u64) -> Option<u64> {
    size.checked_next_multiple_of(BLOCK as u64)
}

fn date_of(seconds: u64) -> String {
    let Ok(seconds) = libc::time_t::try_from(seconds) else { return String::new() };
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    // SAFETY: both point at values of this frame.
    if seconds == 0 || unsafe { libc::localtime_r(&seconds, &mut tm) }.is_null() {
        return String::new();
    }
    format!("{}-{:02}-{:02} {:02}:{:02}", i64::from(tm.tm_year) + 1900, tm.tm_mon + 1, tm.tm_mday, tm.tm_hour, tm.tm_min)
}

/// What a PAX record says of the entry after it.
#[derive(Default)]
struct Extra {
    name: Option<Vec<u8>>,
    size: Option<u64>,
    time: Option<u64>,
}

/// Records are "length key=value\n".
fn pax(mut data: &[u8], extra: &mut Extra) {
    while let Some(space) = data.iter().position(|&b| b == b' ') {
        let Some(len) = std::str::from_utf8(&data[..space]).ok().and_then(|n| n.parse::<usize>().ok()) else { return };
        let Some(record) = data.get(space + 1..len).and_then(|r| r.strip_suffix(b"\n")) else { return };
        if let Some(eq) = record.iter().position(|&b| b == b'=') {
            let value = &record[eq + 1..];
            let digits = || std::str::from_utf8(value).ok()?.split('.').next()?.parse().ok();
            match &record[..eq] {
                b"path" => extra.name = Some(value.to_vec()),
                b"size" => extra.size = digits(),
                b"mtime" => extra.time = digits(),
                _ => {}
            }
        }
        data = &data[len..];
    }
}

fn tar(mut tape: Tape, deadline: Instant) -> Result<Listing, ApiError> {
    let mut listing = Listing::default();
    let mut extra = Extra::default();
    let mut header = [0u8; BLOCK];
    let mut headers = 0u64;
    loop {
        headers += 1;
        if headers.is_multiple_of(256) && Instant::now() >= deadline {
            break;
        }
        if !tape.fill(&mut header) {
            break;
        }
        // Two empty blocks end an archive; one is enough to go by.
        if header == [0; BLOCK] {
            return Ok(listing);
        }
        if !summed(&header) {
            break;
        }
        let Some(stated) = number(&header[124..136]) else { break };
        let kind = header[156];
        // These say more about the entry after them.
        if matches!(kind, b'L' | b'K' | b'x' | b'g') {
            let Some(data) = tape.record(stated) else { break };
            match kind {
                b'L' => extra.name = Some(text(&data).to_vec()),
                b'x' => pax(&data, &mut extra),
                _ => {}
            }
            continue;
        }
        let said = std::mem::take(&mut extra);
        let size = said.size.unwrap_or(stated);
        let name = said.name.unwrap_or_else(|| {
            let (name, prefix) = (text(&header[..100]), text(&header[345..500]));
            if &header[257..263] == b"ustar\0" && !prefix.is_empty() {
                [prefix, b"/", name].concat()
            } else {
                name.to_vec()
            }
        });
        let dir = kind == b'5' || name.ends_with(b"/");
        let link = matches!(kind, b'1' | b'2');
        // A sparse file says its full size apart from the bytes that are kept.
        let full = if kind == b'S' { number(&header[483..495]).unwrap_or(size) } else { size };
        let time = said.time.or_else(|| number(&header[136..148])).unwrap_or(0);
        listing.add(name.strip_suffix(b"/").unwrap_or(&name), dir, link, if dir || link { 0 } else { full }, || date_of(time));
        let mut more = kind == b'S' && header[482] != 0;
        let mut block = [0u8; BLOCK];
        while more {
            more = tape.fill(&mut block) && block[504] != 0;
        }
        // Links and folders carry no bytes, whatever their header says.
        let kept = if matches!(kind, b'1' | b'2' | b'3' | b'4' | b'5' | b'6') { Some(0) } else { padded(size) };
        if !kept.is_some_and(|n| tape.skip(n)) {
            break;
        }
    }
    // Nothing read of it: not a tar, or one broken from its start.
    if listing.count == 0 {
        return Err(broken());
    }
    listing.partial = true;
    Ok(listing)
}
