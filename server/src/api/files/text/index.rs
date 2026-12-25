//! A sparse line index: how many lines come before each block of the file. It grows as far
//! as it is asked, within a time, and holds 8 bytes for each MiB.

use std::collections::VecDeque;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Instant;

use super::source::Source;

pub const BLOCK: u64 = 1 << 20;
/// The end of what was scanned, kept to see whether the file was written anew.
const TAIL: u64 = 64;
const KEPT: usize = 8;

#[derive(Default)]
pub struct Index {
    /// Newlines before block `i`.
    blocks: Vec<u64>,
    scanned: u64,
    newlines: u64,
    tail: Vec<u8>,
}

fn count(bytes: &[u8]) -> u64 {
    memchr::memchr_iter(b'\n', bytes).count() as u64
}

impl Index {
    pub fn scanned(&self) -> u64 {
        self.scanned
    }

    /// Scans on until `done` says enough, the file ends or the time is up.
    pub fn advance(&mut self, source: &Source, deadline: Instant, done: impl Fn(&Index) -> bool) -> std::io::Result<()> {
        let from = self.scanned.saturating_sub(self.tail.len() as u64);
        if source.size < self.scanned || source.read(from, self.tail.len())? != self.tail {
            *self = Index::default();
        }
        while self.scanned < source.size && !done(self) {
            if self.scanned.is_multiple_of(BLOCK) {
                self.blocks.push(self.newlines);
            }
            let room = BLOCK - self.scanned % BLOCK;
            let bytes = source.read(self.scanned, room as usize)?;
            if bytes.is_empty() {
                break;
            }
            self.newlines += count(&bytes);
            self.scanned += bytes.len() as u64;
            self.tail = bytes[bytes.len().saturating_sub(TAIL as usize)..].to_vec();
            if Instant::now() >= deadline {
                break;
            }
        }
        Ok(())
    }

    /// The number, from 0, of the line that begins at `offset`; None when not scanned that far.
    pub fn line_of(&self, source: &Source, offset: u64) -> std::io::Result<Option<u64>> {
        if offset > self.scanned || offset > source.size {
            return Ok(None);
        }
        if offset == 0 {
            return Ok(Some(0));
        }
        let block = ((offset - 1) / BLOCK) as usize;
        let start = block as u64 * BLOCK;
        let Some(&before) = self.blocks.get(block) else { return Ok(None) };
        Ok(Some(before + count(&source.read(start, (offset - start) as usize)?)))
    }

    /// Where line `n`, from 0, begins; None when it is past what was scanned.
    pub fn offset_of(&self, source: &Source, n: u64) -> std::io::Result<Option<u64>> {
        if n == 0 {
            return Ok(Some(0));
        }
        if n > self.newlines {
            return Ok(None);
        }
        // The last block with fewer than n newlines before it holds the n-th.
        let block = self.blocks.partition_point(|&before| before < n).saturating_sub(1);
        let start = block as u64 * BLOCK;
        let bytes = source.read(start, BLOCK as usize)?;
        let skip = (n - self.blocks[block] - 1) as usize;
        let found = memchr::memchr_iter(b'\n', &bytes).nth(skip);
        Ok(found.map(|at| start + at as u64 + 1).filter(|&at| at < source.size))
    }

    /// Puts its number on each line the index reaches. Lines near each other are counted
    /// from one another, so a page costs no more than the blocks it lies in.
    pub fn number(&self, source: &Source, lines: &mut [super::scan::Line]) -> std::io::Result<()> {
        let mut last: Option<(u64, u64)> = None;
        for line in lines {
            let number = match last {
                Some((at, number)) if at <= line.o && line.o - at < BLOCK && line.o <= self.scanned => {
                    Some(number + count(&source.read(at, (line.o - at) as usize)?))
                }
                _ => self.line_of(source, line.o)?,
            };
            line.n = number.map(|n| n + 1);
            last = number.map(|n| (line.o, n));
        }
        Ok(())
    }

    /// How many lines the file has, once all of it was scanned.
    pub fn total(&self, source: &Source) -> Option<u64> {
        (self.scanned >= source.size).then(|| {
            let open = source.size > 0 && self.tail.last() != Some(&b'\n');
            self.newlines + open as u64
        })
    }
}

type Kept = VecDeque<((String, bool), Arc<Mutex<Index>>)>;
static INDEXES: LazyLock<Mutex<Kept>> = LazyLock::new(Default::default);

/// The index of this file, kept for the next request.
pub fn of(source: &Source) -> Arc<Mutex<Index>> {
    let key = (source.id.clone(), source.gz);
    let mut kept = INDEXES.lock().unwrap_or_else(|p| p.into_inner());
    if let Some(at) = kept.iter().position(|(k, _)| *k == key) {
        let found = kept.remove(at).expect("just found");
        let index = found.1.clone();
        kept.push_back(found);
        return index;
    }
    while kept.len() >= KEPT {
        kept.pop_front();
    }
    let index = Arc::new(Mutex::new(Index::default()));
    kept.push_back((key, index.clone()));
    index
}
