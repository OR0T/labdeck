//! The zip an office file is, read with a limit on everything it can ask of the server.

use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::rc::Rc;

use zip::result::ZipError;
use zip::ZipArchive;

use super::budget::{Budget, Clock, Limits, Memory, Stop};
use super::xml::{self, Node};
use super::{metafile, Refused};

/// The largest office file that is read.
pub const FILE_MAX: u64 = 200 << 20;
/// Entries a zip may hold.
pub const ENTRIES_MAX: usize = 10_000;
/// Bytes one part may give when inflated, counted as they come, never from the declared size.
pub const PART_MAX: u64 = 96 << 20;
/// Bytes all the parts read from one file may give.
const TOTAL_MAX: u64 = 256 << 20;

const CFB: [u8; 8] = [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];

#[derive(Debug)]
pub struct Rel {
    /// The part's name in the zip, or the address when `external`.
    pub target: String,
    pub external: bool,
    /// The last piece of the relationship's type: "image", "slide", "hyperlink".
    pub kind: String,
}

pub type Rels = HashMap<String, Rel>;
/// An entry of the map, which may be half empty, and its three strings.
const REL_BYTES: usize = 2 * std::mem::size_of::<(String, Rel)>() + 3 * 32;

pub struct Package {
    zip: ZipArchive<File>,
    spent: u64,
    limits: Limits,
    pub memory: Memory,
    parsed: HashMap<String, Rc<Node>>,
    rels: HashMap<String, Rc<Rels>>,
}

const CFB_CHUNK: usize = 64 * 1024;

/// A CFB file is Office's old format, or a newer file under a password. Both
/// are refused, so keep only one block and the possible start of a split name.
fn what_cfb(file: &mut (impl Read + Seek), clock: &Clock) -> Refused {
    let name: Vec<u8> = "EncryptedPackage".encode_utf16().flat_map(u16::to_le_bytes).collect();
    let marker = memchr::memmem::Finder::new(&name);
    if file.rewind().is_err() {
        return Refused::Broken;
    }
    let mut source = file.take(FILE_MAX);
    let mut block = Vec::with_capacity(CFB_CHUNK + name.len());
    loop {
        if clock.over() {
            return Refused::TooLarge;
        }
        match source.by_ref().take(CFB_CHUNK as u64).read_to_end(&mut block) {
            Err(_) => return Refused::Broken,
            Ok(0) => return Refused::OldFormat,
            Ok(_) if marker.find(&block).is_some() => return Refused::Encrypted,
            Ok(_) => {
                block.drain(..block.len().saturating_sub(name.len() - 1));
            }
        }
    }
}

impl Package {
    pub fn open(mut file: File, limits: &Limits, stop: Stop) -> Result<Package, Refused> {
        let len = file.metadata().map_err(|_| Refused::Broken)?.len();
        if len > FILE_MAX {
            return Err(Refused::TooLarge);
        }
        let mut magic = [0u8; 8];
        file.seek(SeekFrom::Start(0)).map_err(|_| Refused::Broken)?;
        if file.read_exact(&mut magic).is_ok() && magic == CFB {
            return Err(what_cfb(&mut file, &Clock::new(limits, stop)));
        }
        file.seek(SeekFrom::Start(0)).map_err(|_| Refused::Broken)?;
        if entry_count(&mut file, len)? > ENTRIES_MAX as u64 {
            return Err(Refused::TooLarge);
        }
        let zip = ZipArchive::new(file).map_err(|_| Refused::Broken)?;
        if zip.len() > ENTRIES_MAX {
            return Err(Refused::TooLarge);
        }
        let memory = Memory::new(limits, Clock::new(limits, stop));
        Ok(Package { zip, spent: 0, limits: *limits, memory, parsed: HashMap::new(), rels: HashMap::new() })
    }

    /// The budget of the answer made from this file. There is one answer, so it is asked for once.
    pub fn budget(&self) -> Budget {
        Budget::new(&self.limits, self.memory.clock.clone())
    }

    pub fn has(&self, name: &str) -> bool {
        self.zip.index_for_name(name).is_some()
    }

    pub fn names(&self) -> impl Iterator<Item = std::borrow::Cow<'_, str>> {
        self.zip.file_names().filter_map(Result::ok)
    }

    /// The bytes of a part, none when there is no such part.
    pub fn bytes(&mut self, name: &str) -> Result<Option<Vec<u8>>, Refused> {
        let entry = match self.zip.by_name(name) {
            Ok(entry) => entry,
            Err(ZipError::FileNotFound) => return Ok(None),
            Err(ZipError::UnsupportedArchive(why)) if why.contains("assword") => return Err(Refused::Encrypted),
            Err(_) => return Err(Refused::Broken),
        };
        if entry.encrypted() {
            return Err(Refused::Encrypted);
        }
        let room = PART_MAX.min(TOTAL_MAX.saturating_sub(self.spent));
        let mut out = Vec::new();
        entry.take(room + 1).read_to_end(&mut out).map_err(|_| Refused::Broken)?;
        if out.len() as u64 > room {
            return Err(Refused::TooLarge);
        }
        self.spent += out.len() as u64;
        Ok(Some(out))
    }

    /// A part's bytes when they are no more than `room`, outside what the document may give:
    /// a picture that is only looked at never stops the document from opening.
    pub fn peek(&mut self, name: &str, room: usize) -> Option<Vec<u8>> {
        let entry = self.zip.by_name(name).ok().filter(|e| !e.encrypted())?;
        let mut out = Vec::new();
        entry.take(room as u64 + 1).read_to_end(&mut out).ok()?;
        (out.len() <= room).then_some(out)
    }

    /// A part as a tree, read once however often it is named.
    pub fn xml(&mut self, name: &str) -> Result<Option<Rc<Node>>, Refused> {
        if let Some(node) = self.parsed.get(name) {
            return Ok(Some(node.clone()));
        }
        let Some(bytes) = self.bytes(name)? else { return Ok(None) };
        let node = Rc::new(xml::parse(&bytes, &mut self.memory)?);
        self.parsed.insert(name.to_string(), node.clone());
        Ok(Some(node))
    }

    pub fn need(&mut self, name: &str) -> Result<Rc<Node>, Refused> {
        self.xml(name)?.ok_or(Refused::Broken)
    }

    /// The part the file opens with: the one of the `usual` name, else the one the package names.
    pub fn main(&mut self, usual: &str) -> Result<String, Refused> {
        if self.has(usual) {
            return Ok(usual.to_string());
        }
        let named = self.rels("")?.values().find(|r| r.kind == "officeDocument" && !r.external).map(|r| r.target.clone());
        named.ok_or(Refused::Broken)
    }

    /// The relationships of a part, their targets made into names of entries, gathered once.
    pub fn rels(&mut self, part: &str) -> Result<Rc<Rels>, Refused> {
        if let Some(rels) = self.rels.get(part) {
            return Ok(rels.clone());
        }
        let (folder, file) = part.rsplit_once('/').unwrap_or(("", part));
        let name = if folder.is_empty() { format!("_rels/{file}.rels") } else { format!("{folder}/_rels/{file}.rels") };
        let mut out = Rels::new();
        let root = self.xml(&name)?;
        for rel in root.iter().flat_map(|r| r.elements()) {
            let (Some(id), Some(target)) = (rel.attr("Id"), rel.attr("Target")) else { continue };
            let external = rel.attr("TargetMode") == Some("External");
            let target = if external { target.to_string() } else { resolve(folder, target) };
            let kind = rel.attr("Type").and_then(|t| t.rsplit('/').next()).unwrap_or("").to_string();
            self.memory.hold(REL_BYTES + id.len() + target.len() + kind.len())?;
            out.insert(id.to_string(), Rel { target, external, kind });
        }
        let out = Rc::new(out);
        self.rels.insert(part.to_string(), out.clone());
        Ok(out)
    }
}

/// The count the zip's end record gives, looked at before the directory is read into memory.
fn entry_count(file: &mut File, len: u64) -> Result<u64, Refused> {
    let tail_len = len.min(22 + 65_535 + 20 + 56);
    file.seek(SeekFrom::Start(len - tail_len)).map_err(|_| Refused::Broken)?;
    let mut tail = Vec::new();
    file.take(tail_len).read_to_end(&mut tail).map_err(|_| Refused::Broken)?;
    let at = tail.windows(4).rposition(|w| w == b"PK\x05\x06").ok_or(Refused::Broken)?;
    let count = tail.get(at + 10..at + 12).and_then(|b| b.try_into().ok()).map(u16::from_le_bytes).ok_or(Refused::Broken)?;
    let mut count = u64::from(count);
    if let Some(z64) = tail.windows(4).rposition(|w| w == b"PK\x06\x06") {
        if let Some(bytes) = tail.get(z64 + 32..z64 + 40).and_then(|b| b.try_into().ok()) {
            count = count.max(u64::from_le_bytes(bytes));
        }
    }
    file.seek(SeekFrom::Start(0)).map_err(|_| Refused::Broken)?;
    Ok(count)
}

/// `target` as written in a relationship of a part in `folder`. It names an entry of the zip and
/// nothing else, however many `..` it has.
fn resolve(folder: &str, target: &str) -> String {
    let mut pieces: Vec<&str> = if target.starts_with('/') { Vec::new() } else { folder.split('/').filter(|p| !p.is_empty()).collect() };
    for piece in target.split('/') {
        match piece {
            "" | "." => {}
            ".." => {
                pieces.pop();
            }
            other => pieces.push(other),
        }
    }
    pieces.join("/")
}

/// The kind a picture's first bytes say it is; only these ever leave the package.
fn picture(bytes: &[u8]) -> Option<&'static str> {
    let start = bytes.get(..256.min(bytes.len()))?;
    if start.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if start.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if start.starts_with(b"GIF87a") || start.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if start.starts_with(b"RIFF") && start.get(8..12) == Some(&b"WEBP"[..]) {
        Some("image/webp")
    } else if start.starts_with(b"BM") {
        Some("image/bmp")
    } else if String::from_utf8_lossy(start).trim_start_matches('\u{feff}').trim_start().starts_with("<svg")
        || (start.starts_with(b"<?xml") && bytes.get(..2048.min(bytes.len())).is_some_and(|b| b.windows(4).any(|w| w == b"<svg")))
    {
        Some("image/svg+xml")
    } else {
        None
    }
}

/// Whether the page can draw a picture part, by its name (the bytes are checked when asked).
pub fn drawable(name: &str) -> bool {
    let extension = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    matches!(extension.as_str(), "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "svg" | "emf" | "wmf")
}

/// A picture inside an office file, by its entry name. An EMF or WMF comes out as SVG.
pub fn media(file: File, part: &str) -> Result<(&'static str, Vec<u8>), Refused> {
    let bytes = Package::open(file, &Limits::default(), Stop::default())?.bytes(part)?.ok_or(Refused::Broken)?;
    if metafile::is_metafile(&bytes) {
        let svg = metafile::to_svg(&bytes).ok_or(Refused::Broken)?;
        return Ok(("image/svg+xml", svg.into_bytes()));
    }
    let kind = picture(&bytes).ok_or(Refused::Broken)?;
    Ok((kind, bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn cfb_finds_the_utf16_marker_at_every_block_boundary_and_stops_early() {
        let clock = Clock::new(&Limits::default(), Stop::default());
        let marker: Vec<u8> = "EncryptedPackage".encode_utf16().flat_map(u16::to_le_bytes).collect();
        for split in 0..=marker.len() {
            let mut bytes = CFB.to_vec();
            bytes.resize(CFB_CHUNK - split, 0);
            bytes.extend_from_slice(&marker);
            bytes.resize(CFB_CHUNK * 8, 0);
            let mut file = Cursor::new(bytes);
            assert_eq!(what_cfb(&mut file, &clock), Refused::Encrypted);
            let blocks = if split == marker.len() { 1 } else { 2 };
            assert_eq!(file.position(), (blocks * CFB_CHUNK) as u64);
        }
    }

    #[test]
    fn cfb_does_not_match_partial_names_or_read_after_cancellation() {
        let stop = Stop::default();
        let clock = Clock::new(&Limits::default(), stop.clone());
        let mut bytes = CFB.to_vec();
        bytes.resize(CFB_CHUNK - 1, 0);
        bytes.extend("EncryptedPackag".encode_utf16().flat_map(u16::to_le_bytes));
        let mut file = Cursor::new(bytes);
        assert_eq!(what_cfb(&mut file, &clock), Refused::OldFormat);
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        assert_eq!(what_cfb(&mut file, &clock), Refused::TooLarge);
        assert_eq!(file.position(), 0);
    }
}
