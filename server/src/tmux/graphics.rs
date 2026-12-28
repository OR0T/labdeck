//! Pictures in a pane's output.
//!
//! Claude Code draws a picture with the kitty graphics protocol: an APC command
//! (`ESC _ G <keys> ; <base64> ESC \`) that carries the PNG, wrapped for tmux passthrough
//! (`ESC P tmux; … ESC \`, every inner ESC doubled), followed by placeholder characters
//! (U+10EEEE) that tmux keeps on its screen like any text. tmux keeps no pictures, and the
//! page's terminal does not read the protocol, so the commands are taken out of the output
//! here, each picture is sent to the page on its own, once per connection, and the pane's
//! latest pictures are kept for the screens and connections that come later.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::ids::PaneId;

/// The largest picture, as base64, that is kept or sent.
pub const MAX_IMAGE_BYTES: usize = 4 * 1024 * 1024;
/// The most picture bytes, as base64, one pane keeps; the oldest go first.
pub const MAX_PANE_BYTES: usize = 12 * 1024 * 1024;
/// The most picture bytes all panes keep together; the pane that drew longest ago loses its own.
pub const MAX_KEPT_BYTES: usize = 48 * 1024 * 1024;
/// A command still open this long after it began is dropped, and what follows is output again,
/// as tmux gives up on a string that does not end. A command longer than `MAX_IMAGE_BYTES` is
/// dropped as well, and the rest of it is shown as text.
pub const STALE: Duration = Duration::from_secs(2);
/// The largest picture, in pixels: a side, and the whole. A few kilobytes of PNG can claim a
/// canvas the browser would have to decode at full size.
pub const MAX_SIDE: u32 = 8192;
pub const MAX_PIXELS: u64 = 32_000_000;
/// The most pixels, as the PNGs' headers claim them, one pane keeps, and all panes together: a
/// PNG of a few kilobytes can claim tens of millions, which the browser decodes at 4 bytes each.
pub const MAX_PANE_PIXELS: u64 = 64_000_000;
pub const MAX_KEPT_PIXELS: u64 = 192_000_000;

const WRAPPED: &[u8] = b"\x1bPtmux;\x1b\x1b_G";
const BARE: &[u8] = b"\x1b_G";
const OUTER_ST: &[u8] = b"\x1b\\";
const NEXT_WRAPPED: &[u8] = b"\x1b\x1b_G";

pub struct Image {
    pub id: u32,
    /// Tells one picture sent from another, even under the same id; a placement keeps it.
    pub serial: u64,
    /// The cells the picture covers; 0 until a placement names them.
    pub cols: u32,
    pub rows: u32,
    /// Its size in pixels, as its header says.
    pub width: u32,
    pub height: u32,
    /// The PNG, as base64.
    pub png: Arc<str>,
}

impl Image {
    pub fn pixels(&self) -> u64 {
        self.width as u64 * self.height as u64
    }
}

pub enum Found {
    Image(Arc<Image>),
    /// A placement: the picture with this id covers so many cells now. Its bytes are not sent again.
    Place { id: u32, cols: u32, rows: u32 },
    /// The program deleted the picture with this id.
    Gone(u32),
}

static SERIALS: AtomicU64 = AtomicU64::new(0);

#[derive(Default)]
enum Scan {
    #[default]
    Text,
    /// Bytes that may be the start of a command, and when the first came.
    Start(Vec<u8>, Instant),
    /// Inside a command; `body` is what follows `G`, `escapes` how many ESC have just come.
    Command { wrapped: bool, body: Vec<u8>, escapes: u8, began: Instant },
    /// After a wrapped command's own end (`ESC ESC \`), still inside `ESC Ptmux; … ESC \`:
    /// either the outer passthrough ends (`ESC \`), or another kitty command follows (`ESC ESC _G`).
    Passthrough { held: Vec<u8>, began: Instant },
}

/// A picture sent in several chunks (`m=1`), not complete yet.
struct Partial {
    id: u32,
    cols: u32,
    rows: u32,
    data: Vec<u8>,
    over: bool,
}

#[derive(Default)]
pub struct Graphics {
    scan: Scan,
    partial: Option<Partial>,
    images: VecDeque<Arc<Image>>,
    bytes: usize,
    pixels: u64,
}

impl Graphics {
    /// Takes the picture commands out of `data`, which may start or end in the middle of
    /// one. Gives the rest of the output and what the commands did.
    pub fn feed(&mut self, data: &[u8]) -> (Vec<u8>, Vec<Found>) {
        self.feed_at_pane(data, Instant::now(), None)
    }

    /// `feed`, with the output arriving at `now`.
    pub fn feed_at(&mut self, data: &[u8], now: Instant) -> (Vec<u8>, Vec<Found>) {
        self.feed_at_pane(data, now, None)
    }

    fn feed_at_pane(&mut self, data: &[u8], now: Instant, pane: Option<&PaneId>) -> (Vec<u8>, Vec<Found>) {
        let mut out = Vec::with_capacity(data.len());
        let mut found = Vec::new();
        let began = match &self.scan {
            Scan::Start(_, began) | Scan::Command { began, .. } | Scan::Passthrough { began, .. } => Some(*began),
            Scan::Text => None,
        };
        if began.is_some_and(|began| now.saturating_duration_since(began) > STALE) {
            // A command that never ended goes, with what came meanwhile, as it does in tmux. The
            // start of a sequence that only waited is given back as it came.
            if let Scan::Start(held, _) = std::mem::take(&mut self.scan) {
                out.extend_from_slice(&held);
            }
        }
        if matches!(self.scan, Scan::Text) && memchr::memchr(0x1b, data).is_none() {
            out.extend_from_slice(data);
            return (out, found);
        }
        let mut i = 0;
        while i < data.len() {
            let byte = data[i];
            match &mut self.scan {
                Scan::Text => match memchr::memchr(0x1b, &data[i..]) {
                    // Most escapes are colours and cursor moves: the byte after the ESC shows it
                    // is none of ours, without holding anything.
                    Some(at) if i + at + 1 < data.len() && !matches!(data[i + at + 1], b'P' | b'_' | 0x1b) => {
                        out.extend_from_slice(&data[i..i + at + 2]);
                        i += at + 2;
                    }
                    Some(at) => {
                        out.extend_from_slice(&data[i..i + at]);
                        self.scan = Scan::Start(vec![0x1b], now);
                        i += at + 1;
                    }
                    None => {
                        out.extend_from_slice(&data[i..]);
                        i = data.len();
                    }
                },
                Scan::Start(held, began) => {
                    held.push(byte);
                    i += 1;
                    if held.as_slice() == WRAPPED || held.as_slice() == BARE {
                        let wrapped = held.as_slice() == WRAPPED;
                        let began = *began;
                        self.scan = Scan::Command { wrapped, body: Vec::new(), escapes: 0, began };
                    } else if !WRAPPED.starts_with(held) && !BARE.starts_with(held) {
                        // Not a command: give the bytes back, and look at the last one again,
                        // which may be the ESC of the next sequence.
                        let held = std::mem::take(held);
                        out.extend_from_slice(&held[..held.len() - 1]);
                        self.scan = Scan::Text;
                        i -= 1;
                    }
                }
                Scan::Command { wrapped, body, escapes, .. } => {
                    if *escapes == 0 {
                        let limit = (MAX_IMAGE_BYTES + 256).saturating_sub(body.len());
                        let stop = memchr::memchr3(0x1b, 0x18, 0x1a, &data[i..]).unwrap_or(data.len() - i);
                        if stop > 0 {
                            if stop > limit {
                                body.extend_from_slice(&data[i..i + limit]);
                                tracing::info!(pane = pane.map(PaneId::as_str).unwrap_or("-"), bytes = body.len(), reason = "bytes_cap", "picture refused");
                                self.scan = Scan::Text;
                                i += limit;
                                continue;
                            }
                            body.extend_from_slice(&data[i..i + stop]);
                            i += stop;
                            continue;
                        }
                    }
                    i += 1;
                    // The command ends at ST (ESC \). Inside passthrough every ESC of it is
                    // doubled, so its own ST is ESC ESC \, and either the passthrough's own ST
                    // (ESC \) or another kitty command (ESC ESC _G) follows. Any other ESC, and
                    // CAN or SUB, end it unfinished, as they end a string in tmux and in the
                    // page's terminal.
                    match (*escapes, byte) {
                        (_, 0x18 | 0x1a) => self.scan = Scan::Text,
                        (0, 0x1b) => *escapes = 1,
                        (0, _) if body.len() >= MAX_IMAGE_BYTES + 256 => {
                            // Too long for a picture: dropped, and the rest is output again.
                            tracing::info!(pane = pane.map(PaneId::as_str).unwrap_or("-"), bytes = body.len(), reason = "bytes_cap", "picture refused");
                            self.scan = Scan::Text;
                            i -= 1;
                        }
                        (0, _) => body.push(byte),
                        (1, b'\\') => {
                            let body = std::mem::take(body);
                            self.scan = Scan::Text;
                            self.command(&body, &mut found, pane);
                        }
                        (1, 0x1b) if *wrapped => *escapes = 2,
                        (2, b'\\') => {
                            let body = std::mem::take(body);
                            self.scan = Scan::Passthrough { held: Vec::new(), began: now };
                            self.command(&body, &mut found, pane);
                        }
                        _ => {
                            // Unfinished: the ESC starts whatever comes next.
                            self.scan = Scan::Start(vec![0x1b], now);
                            i -= 1;
                        }
                    }
                }
                Scan::Passthrough { held, .. } => {
                    if matches!(byte, 0x18 | 0x1a) {
                        self.scan = Scan::Text;
                        i += 1;
                        continue;
                    }
                    held.push(byte);
                    i += 1;
                    if held.as_slice() == OUTER_ST {
                        self.scan = Scan::Text;
                    } else if held.as_slice() == NEXT_WRAPPED {
                        self.scan = Scan::Command { wrapped: true, body: Vec::new(), escapes: 0, began: now };
                    } else if !OUTER_ST.starts_with(held) && !NEXT_WRAPPED.starts_with(held) {
                        let single_esc = held.len() == 2 && held[0] == 0x1b && held[1] != 0x1b;
                        self.scan = if single_esc { Scan::Start(vec![0x1b], now) } else { Scan::Text };
                        i -= 1;
                    }
                }
            }
        }
        (out, found)
    }

    /// The pictures kept, oldest first.
    pub fn images(&self) -> Vec<Arc<Image>> {
        self.images.iter().cloned().collect()
    }

    /// Forgets a command or a picture not complete yet: the output it was in was cut off.
    pub fn interrupt(&mut self) {
        self.scan = Scan::Text;
        self.partial = None;
    }

    /// Forgets the pictures kept, not what is being read.
    fn drop_pictures(&mut self) {
        self.images.clear();
        self.bytes = 0;
        self.pixels = 0;
    }

    /// The bytes of the pictures kept.
    pub fn bytes(&self) -> usize {
        self.bytes
    }

    /// The pixels of the pictures kept, as their headers claim them.
    pub fn pixels(&self) -> u64 {
        self.pixels
    }

    /// The bytes held for a command or a picture not complete yet.
    pub fn held(&self) -> usize {
        let scan = match &self.scan {
            Scan::Text => 0,
            Scan::Start(held, _) | Scan::Passthrough { held, .. } => held.len(),
            Scan::Command { body, .. } => body.len(),
        };
        scan + self.partial.as_ref().map_or(0, |p| p.data.len())
    }

    fn command(&mut self, body: &[u8], found: &mut Vec<Found>, pane: Option<&PaneId>) {
        let (keys, payload) = match memchr::memchr(b';', body) {
            Some(at) => (&body[..at], &body[at + 1..]),
            None => (body, &body[..0]),
        };
        let Ok(keys) = std::str::from_utf8(keys) else { return };
        let key = |name: &str| keys.split(',').find_map(|pair| pair.strip_prefix(name)?.strip_prefix('='));
        let number = |name: &str| key(name).and_then(|value| value.parse::<u32>().ok());
        let more = key("m") == Some("1");
        let pane_label = pane.map(PaneId::as_str).unwrap_or("-");

        // A chunk that follows the first one names nothing but `m` (and `q`).
        if let Some(partial) = &mut self.partial {
            if key("a").is_none() && key("i").is_none() {
                if partial.data.len() + payload.len() > MAX_IMAGE_BYTES {
                    partial.over = true;
                    partial.data = Vec::new();
                } else if !partial.over {
                    partial.data.extend_from_slice(payload);
                }
                if !more {
                    let partial = self.partial.take().expect("checked above");
                    if partial.over {
                        tracing::info!(pane = pane_label, id = partial.id, reason = "bytes_cap", "picture refused");
                    } else {
                        self.keep(partial.id, partial.cols, partial.rows, &partial.data, found, pane);
                    }
                }
                return;
            }
            self.partial = None;
        }

        match key("a").unwrap_or("t") {
            "t" | "T" => {
                // Only bytes sent in the command itself: a file or shared memory named by a
                // program is never read.
                let id = number("i");
                if key("t").unwrap_or("d") != "d" {
                    tracing::info!(pane = pane_label, id = id.unwrap_or(0), reason = "non_direct_medium", "picture refused");
                    return;
                }
                if key("f") != Some("100") {
                    tracing::info!(pane = pane_label, id = id.unwrap_or(0), reason = "non_png_format", "picture refused");
                    return;
                }
                if key("o").is_some() {
                    tracing::info!(pane = pane_label, id = id.unwrap_or(0), reason = "compressed", "picture refused");
                    return;
                }
                let Some(id) = id.filter(|id| *id > 0) else {
                    tracing::info!(pane = pane_label, id = 0u32, reason = "invalid_id", "picture refused");
                    return;
                };
                let (cols, rows) = (number("c").unwrap_or(0), number("r").unwrap_or(0));
                if more {
                    let over = payload.len() > MAX_IMAGE_BYTES;
                    let data = if over { Vec::new() } else { payload.to_vec() };
                    self.partial = Some(Partial { id, cols, rows, data, over });
                } else {
                    self.keep(id, cols, rows, payload, found, pane);
                }
            }
            "p" => {
                let Some(id) = number("i") else { return };
                let Some(at) = self.images.iter().position(|image| image.id == id) else { return };
                let old = &self.images[at];
                let (cols, rows) = (number("c").unwrap_or(old.cols), number("r").unwrap_or(old.rows));
                self.images[at] = Arc::new(Image { cols, rows, png: old.png.clone(), ..**old });
                found.push(Found::Place { id, cols, rows });
            }
            "d" => match key("d").unwrap_or("a") {
                "i" | "I" => {
                    let Some(id) = number("i") else { return };
                    if self.forget(id) {
                        found.push(Found::Gone(id));
                    }
                }
                "a" | "A" => {
                    for image in std::mem::take(&mut self.images) {
                        found.push(Found::Gone(image.id));
                    }
                    self.bytes = 0;
                    self.pixels = 0;
                }
                _ => {}
            },
            _ => {}
        }
    }

    fn keep(&mut self, id: u32, cols: u32, rows: u32, payload: &[u8], found: &mut Vec<Found>, pane: Option<&PaneId>) {
        let pane_label = pane.map(PaneId::as_str).unwrap_or("-");
        if payload.len() > MAX_IMAGE_BYTES {
            tracing::info!(pane = pane_label, id, bytes = payload.len(), reason = "bytes_cap", "picture refused");
            return;
        }
        let (width, height) = match png_size(payload) {
            Ok(size) => size,
            Err(PngError::InvalidBase64) => {
                tracing::info!(pane = pane_label, id, bytes = payload.len(), reason = "invalid_base64", "picture refused");
                return;
            }
            Err(PngError::InvalidHeader) => {
                tracing::info!(pane = pane_label, id, bytes = payload.len(), reason = "invalid_png_header", "picture refused");
                return;
            }
            Err(PngError::PixelsCap { width, height }) => {
                tracing::info!(pane = pane_label, id, width, height, reason = "pixels_cap", "picture refused");
                return;
            }
        };
        let Ok(png) = std::str::from_utf8(payload) else {
            tracing::info!(pane = pane_label, id, bytes = payload.len(), reason = "invalid_base64", "picture refused");
            return;
        };
        self.forget(id);
        let serial = SERIALS.fetch_add(1, Ordering::SeqCst) + 1;
        let image = Arc::new(Image { id, serial, cols, rows, width, height, png: png.into() });
        self.bytes += png.len();
        self.pixels += image.pixels();
        self.images.push_back(image.clone());
        tracing::info!(pane = pane_label, id, width, height, bytes = png.len(), cols, rows, "picture kept");
        while self.bytes > MAX_PANE_BYTES || self.pixels > MAX_PANE_PIXELS {
            let Some(old) = self.images.pop_front() else { break };
            self.bytes -= old.png.len();
            self.pixels -= old.pixels();
        }
        found.push(Found::Image(image));
    }

    fn forget(&mut self, id: u32) -> bool {
        let Some(at) = self.images.iter().position(|image| image.id == id) else { return false };
        let old = self.images.remove(at).expect("found above");
        self.bytes -= old.png.len();
        self.pixels -= old.pixels();
        true
    }
}

enum PngError {
    InvalidBase64,
    InvalidHeader,
    PixelsCap { width: u32, height: u32 },
}

/// The width and height of standard base64 of a PNG (its signature, then its header) no larger
/// than `MAX_SIDE` and `MAX_PIXELS`.
fn png_size(payload: &[u8]) -> Result<(u32, u32), PngError> {
    use base64::Engine;
    let data = payload.strip_suffix(b"==").or_else(|| payload.strip_suffix(b"=")).unwrap_or(payload);
    // One character over a group of four is no whole byte: no decoder takes it.
    if payload.len() < 32 || data.len() % 4 == 1 || !data.iter().all(|b| b.is_ascii_alphanumeric() || *b == b'+' || *b == b'/') {
        return Err(PngError::InvalidBase64);
    }
    // 32 characters are the first 24 bytes: signature, header length, "IHDR", width, height.
    let head = base64::engine::general_purpose::STANDARD.decode(&payload[..32]).unwrap_or_default();
    if head.len() < 24 || !head.starts_with(b"\x89PNG\r\n\x1a\n") || &head[12..16] != b"IHDR" {
        return Err(PngError::InvalidHeader);
    }
    let side = |at: usize| u32::from_be_bytes([head[at], head[at + 1], head[at + 2], head[at + 3]]);
    let (width, height) = (side(16), side(20));
    let fits = (1..=MAX_SIDE).contains(&width) && (1..=MAX_SIDE).contains(&height) && width as u64 * height as u64 <= MAX_PIXELS;
    if fits { Ok((width, height)) } else { Err(PngError::PixelsCap { width, height }) }
}

/// Every pane's pictures, kept while labdeck runs. The tmux client that reads a session
/// stops when its last viewer goes, and a viewer who comes back (a reload, a phone that
/// changed networks) still needs the pictures its placeholders show.
#[derive(Default)]
pub struct Kept {
    panes: Mutex<HashMap<PaneId, Pane>>,
}

#[derive(Default)]
struct Pane {
    /// When it last sent a picture, counted in the pictures sent by all panes.
    stamp: u64,
    /// The tmux client whose output was read last.
    client: u64,
    graphics: Graphics,
}

impl Kept {
    /// Takes the picture commands out of one pane's output, as tmux client `client` read it;
    /// see `Graphics::feed`.
    pub fn feed(&self, pane: &PaneId, client: u64, data: Vec<u8>) -> (Vec<u8>, Vec<Found>) {
        // A stopped client still draining its buffer must not disturb the newer one.
        self.feed_unless_newer(pane, client, data).unwrap_or_default()
    }

    /// The same, but gives the output back when a newer client reads the pane.
    pub fn feed_unless_newer(&self, pane: &PaneId, client: u64, data: Vec<u8>) -> Result<(Vec<u8>, Vec<Found>), Vec<u8>> {
        let mut panes = self.panes.lock().unwrap_or_else(|p| p.into_inner());
        if !panes.contains_key(pane) && memchr::memchr(0x1b, &data).is_none() {
            return Ok((data, Vec::new()));
        }
        let entry = panes.entry(pane.clone()).or_default();
        if client < entry.client {
            return Err(data);
        }
        if client > entry.client {
            // Another client reads from where the pane is now, not from where the last one stopped.
            entry.graphics.interrupt();
            entry.client = client;
        }
        let fed = entry.graphics.feed_at_pane(&data, Instant::now(), Some(pane));
        // Every pane's output comes through here, read or not: the other panes are looked at only
        // when this one sent a picture.
        if fed.1.is_empty() {
            return Ok(fed);
        }
        let stamp = panes.values().map(|p| p.stamp).max().unwrap_or(0) + 1;
        panes.get_mut(pane).expect("entered above").stamp = stamp;
        if !fed.1.iter().any(|found| matches!(found, Found::Image(_))) {
            return Ok(fed);
        }
        loop {
            let bytes: usize = panes.values().map(|p| p.graphics.bytes()).sum();
            let pixels: u64 = panes.values().map(|p| p.graphics.pixels()).sum();
            if bytes <= MAX_KEPT_BYTES && pixels <= MAX_KEPT_PIXELS {
                break;
            }
            let others = panes.iter_mut().filter(|(id, p)| *id != pane && p.graphics.bytes() > 0);
            let Some((_, oldest)) = others.min_by_key(|(_, p)| p.stamp) else { break };
            // Its pictures only: a command it is in the middle of is still read as one.
            oldest.graphics.drop_pictures();
        }
        Ok(fed)
    }

    /// This tmux client reads no more: any other that reads its panes keeps their pictures now.
    pub fn left(&self, client: u64) {
        for pane in self.panes.lock().unwrap_or_else(|p| p.into_inner()).values_mut().filter(|p| p.client == client) {
            pane.client = 0;
        }
    }

    pub fn images(&self, pane: &PaneId) -> Vec<Arc<Image>> {
        let panes = self.panes.lock().unwrap_or_else(|p| p.into_inner());
        panes.get(pane).map(|p| p.graphics.images()).unwrap_or_default()
    }

    /// Forgets a pane that is gone.
    pub fn forget(&self, pane: &PaneId) {
        self.panes.lock().unwrap_or_else(|p| p.into_inner()).remove(pane);
    }

    /// The panes currently tracked (holding pictures or a command in flight).
    pub fn panes(&self) -> std::collections::HashSet<PaneId> {
        self.panes.lock().unwrap_or_else(|p| p.into_inner()).keys().cloned().collect()
    }

    /// Bytes held for an unfinished command or picture in `pane`.
    pub fn held(&self, pane: &PaneId) -> usize {
        self.panes.lock().unwrap_or_else(|p| p.into_inner()).get(pane).map_or(0, |p| p.graphics.held())
    }

    /// Forgets the panes that are gone.
    pub fn retain(&self, alive: impl Fn(&PaneId) -> bool) {
        self.panes.lock().unwrap_or_else(|p| p.into_inner()).retain(|pane, _| alive(pane));
    }
}

/// The cell that shows part of a picture (kitty's Unicode placeholder).
const PLACEHOLDER: char = '\u{10EEEE}';

/// The combining marks that number a placeholder's row, column and the id's high byte, in
/// order (kitty's rowcolumn-diacritics); the page reads them the same way (pictures.ts).
const DIACRITICS: &str = "305 30d-30e 310 312 33d-33f 346 34a-34c 350-352 357 35b 363-36f 483-487 592-595 597-599 59c-5a1 5a8-5a9 \
    5ab-5ac 5af 5c4 610-617 657-65b 65d-65e 6d6-6dc 6df-6e2 6e4 6e7-6e8 6eb-6ec 730 732-733 735-736 73a 73d \
    73f-741 743 745 747 749-74a 7eb-7f1 7f3 816-819 81b-823 825-827 829-82d 951 953-954 f82-f83 f86-f87 135d-135f \
    17dd 193a 1a17 1a75-1a7c 1b6b 1b6d-1b73 1cd0-1cd2 1cda-1cdb 1ce0 1dc0-1dc1 1dc3-1dc9 1dcb-1dcc 1dd1-1de6 1dfe \
    20d0-20d1 20d4-20d7 20db-20dc 20e1 20e7 20e9 20f0 2cef-2cf1 2de0-2dff a66f a67c-a67d a6f0-a6f1 a8e0-a8f1 aab0 \
    aab2-aab3 aab7-aab8 aabe-aabf aac1 fe20-fe26 10a0f 10a38 1d185-1d189 1d1aa-1d1ad 1d242-1d244";

fn diacritic(mark: char) -> Option<u32> {
    let code = mark as u32;
    let mut number = 0;
    for range in DIACRITICS.split_whitespace() {
        let (from, to) = range.split_once('-').unwrap_or((range, range));
        let (from, to) = (u32::from_str_radix(from, 16).ok()?, u32::from_str_radix(to, 16).ok()?);
        if (from..=to).contains(&code) {
            return Some(number + code - from);
        }
        number += to - from + 1;
    }
    None
}

/// The ids of the pictures whose placeholders are on the last `rows` lines of a `capture-pane -e`
/// capture: the screen, without the history above it. A cell's id is its foreground colour, with a
/// third mark as the high byte.
pub fn placeholder_ids(capture: &[u8], rows: usize) -> std::collections::BTreeSet<u32> {
    let mut ids = std::collections::BTreeSet::new();
    let text = String::from_utf8_lossy(capture);
    let lines: Vec<&str> = text.strip_suffix('\n').unwrap_or(&text).split('\n').collect();
    let mut colour = 0u32;
    for (index, line) in lines.iter().enumerate() {
        let shown = index + rows >= lines.len();
        let mut chars = line.chars().peekable();
        while let Some(ch) = chars.next() {
            if ch == '\x1b' {
                if chars.peek() != Some(&'[') {
                    continue;
                }
                chars.next();
                let mut sequence = String::new();
                for c in chars.by_ref() {
                    if ('\x40'..='\x7e').contains(&c) {
                        if c == 'm' {
                            colour = sgr_foreground(&sequence, colour);
                        }
                        break;
                    }
                    sequence.push(c);
                }
            } else if ch == PLACEHOLDER && shown {
                let mut marks = Vec::new();
                while let Some(number) = chars.peek().copied().and_then(diacritic) {
                    marks.push(number);
                    chars.next();
                }
                let high = marks.get(2).copied().filter(|n| *n <= 255).unwrap_or(0);
                let id = colour | (high << 24);
                if id != 0 {
                    ids.insert(id);
                }
            }
        }
    }
    ids
}

/// The foreground colour, as a picture id, after an SGR with these parameters; 0 for none.
fn sgr_foreground(parameters: &str, mut colour: u32) -> u32 {
    let mut parts = parameters.split(';').peekable();
    if parameters.is_empty() {
        return 0;
    }
    while let Some(part) = parts.next() {
        let mut sub = part.split(':');
        let first = sub.next().unwrap_or("");
        match first {
            "" | "0" | "39" => colour = 0,
            "38" => {
                let rest: Vec<&str> = sub.collect();
                // 38:5:N and 38:2:[space]:R:G:B, or the same with semicolons.
                let numbers: Vec<u32> = if rest.is_empty() {
                    let kind = parts.next().unwrap_or("");
                    let count = if kind == "5" { 1 } else if kind == "2" { 3 } else { 0 };
                    std::iter::once(kind).chain((0..count).filter_map(|_| parts.next())).filter_map(|n| n.parse().ok()).collect()
                } else if rest.first() == Some(&"2") && rest.len() == 5 {
                    [rest[0], rest[2], rest[3], rest[4]].iter().map(|n| n.parse().unwrap_or(0)).collect()
                } else {
                    rest.iter().map(|n| n.parse().unwrap_or(0)).collect()
                };
                colour = match numbers.as_slice() {
                    [5, n] if *n <= 255 => *n,
                    [2, r, g, b] => (r & 0xff) << 16 | (g & 0xff) << 8 | (b & 0xff),
                    _ => colour,
                };
            }
            "30" | "31" | "32" | "33" | "34" | "35" | "36" | "37" | "90" | "91" | "92" | "93" | "94" | "95" | "96" | "97" => colour = 0,
            "48" | "58" => {
                // A background or underline colour's own numbers are skipped.
                if sub.next().is_none() {
                    let count = match parts.next() {
                        Some("5") => 1,
                        Some("2") => 3,
                        _ => 0,
                    };
                    for _ in 0..count {
                        parts.next();
                    }
                }
            }
            _ => {}
        }
    }
    colour
}
