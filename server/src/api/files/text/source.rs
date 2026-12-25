//! The bytes of one text file, read by place without loading it. A gzip file is unpacked
//! once into an unnamed file in labdeck's state folder, up to a limit, and let go of when
//! nobody has read it for a while.

use std::fs::File;
use std::io::{Read, Write};
use std::os::unix::fs::{FileExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::error::ApiError;

use super::super::safety::{io_error, open_regular_nonblock, random_tag};

/// The most bytes a gzip file is unpacked to.
pub const GZ_LIMIT: u64 = 1 << 30;
const GZ_KEPT: usize = 3;
const IDLE: Duration = Duration::from_secs(5 * 60);

#[derive(Clone)]
pub struct Source {
    pub file: Arc<File>,
    pub size: u64,
    /// Names the file on disk: a rotated log gets another.
    pub id: String,
    pub gz: bool,
    /// The gzip file holds more than was unpacked, or ends badly.
    pub cut: bool,
}

impl Source {
    /// The bytes from `at`, at most `len` of them. Fewer come when the file ends sooner.
    pub fn read(&self, at: u64, len: usize) -> std::io::Result<Vec<u8>> {
        let len = len.min(self.size.saturating_sub(at) as usize);
        let mut out = vec![0u8; len];
        let mut got = 0;
        while got < len {
            match self.file.read_at(&mut out[got..], at + got as u64) {
                Ok(0) => break,
                Ok(n) => got += n,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
        out.truncate(got);
        Ok(out)
    }
}

/// The packed file as it was: its id, size and time.
type Key = (String, u64, i64, i64);

struct Unpacked {
    key: Key,
    source: Source,
    used: Instant,
}

static UNPACKED: LazyLock<Mutex<Vec<Unpacked>>> = LazyLock::new(Default::default);
/// One file is unpacked at a time: two requests for one unpack it once, and the disk has one
/// writer.
static UNPACKING: LazyLock<Arc<tokio::sync::Mutex<()>>> = LazyLock::new(Default::default);

fn unpacked() -> MutexGuard<'static, Vec<Unpacked>> {
    UNPACKED.lock().unwrap_or_else(|p| p.into_inner())
}

fn kept(key: &Key) -> Option<Source> {
    let mut all = unpacked();
    let found = all.iter_mut().find(|u| u.key == *key)?;
    found.used = Instant::now();
    Some(found.source.clone())
}

fn keep(key: Key, source: Source) {
    let mut gone = Vec::new();
    let mut all = unpacked();
    // What was unpacked from this file before it changed is of no more use.
    if let Some(at) = all.iter().position(|u| u.key.0 == key.0) {
        gone.push(all.remove(at));
    }
    while all.len() >= GZ_KEPT {
        let oldest = all.iter().enumerate().min_by_key(|(_, u)| u.used).map_or(0, |(i, _)| i);
        gone.push(all.remove(oldest));
    }
    all.push(Unpacked { key, source, used: Instant::now() });
    // Giving a large file back takes the disk a while, so the others do not wait for it.
    drop(all);
    drop(gone);
}

/// Lets go of the file if nobody has read it since `idle` before `now`, and says whether it
/// is still kept.
fn still_kept(key: &Key, now: Instant, idle: Duration) -> bool {
    let mut all = unpacked();
    let Some(at) = all.iter().position(|u| u.key == *key) else { return false };
    if now.saturating_duration_since(all[at].used) < idle {
        return true;
    }
    let gone = all.remove(at);
    drop(all);
    drop(gone);
    false
}

async fn blocking<T: Send + 'static>(work: impl FnOnce() -> Result<T, ApiError> + Send + 'static) -> Result<T, ApiError> {
    tokio::task::spawn_blocking(work).await.map_err(|_| ApiError::internal("파일을 읽지 못했습니다."))?
}

/// Opens `path`, which the caller has resolved.
pub async fn open(path: PathBuf, state_dir: PathBuf) -> Result<Source, ApiError> {
    let (plain, key) = blocking(move || look(&path)).await?;
    let Some(key) = key else { return Ok(plain) };
    if let Some(found) = kept(&key) {
        return Ok(found);
    }
    let turn = UNPACKING.clone().lock_owned().await;
    // The turn goes with the unpacking, which carries on if the request is given up.
    blocking(move || {
        let _turn = turn;
        // Another request may have unpacked it while this one waited.
        if let Some(found) = kept(&key) {
            return Ok(found);
        }
        let source = unpack(&plain, &state_dir, GZ_LIMIT)?;
        keep(key.clone(), source.clone());
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(30)).await;
                let key = key.clone();
                if !tokio::task::spawn_blocking(move || still_kept(&key, Instant::now(), IDLE)).await.unwrap_or(false) {
                    break;
                }
            }
        });
        Ok(source)
    })
    .await
}

/// The file as it lies on the disk, and what names its unpacked copy if it is packed.
fn look(path: &Path) -> Result<(Source, Option<Key>), ApiError> {
    let (file, st) = open_regular_nonblock(path, true).map_err(|e| {
        if e.kind() == std::io::ErrorKind::InvalidInput {
            ApiError::bad_request("not_a_file", "파일이 아닙니다.")
        } else {
            io_error(e)
        }
    })?;
    let size = st.st_size.max(0) as u64;
    let id = format!("{}-{}", st.st_dev, st.st_ino);
    let plain = Source { file: Arc::new(file), size, id: id.clone(), gz: false, cut: false };
    if plain.read(0, 2).map_err(io_error)? != [0x1f, 0x8b] {
        return Ok((plain, None));
    }
    Ok((plain, Some((id, size, st.st_mtime, st.st_mtime_nsec))))
}

fn unpack(packed: &Source, state_dir: &Path, limit: u64) -> Result<Source, ApiError> {
    let failed = |_| ApiError::internal("압축을 풀 자리를 만들지 못했습니다.");
    std::fs::create_dir_all(state_dir).map_err(failed)?;
    let name = state_dir.join(format!("unpacked-{}", random_tag()));
    let mut out = std::fs::OpenOptions::new().read(true).write(true).create_new(true).mode(0o600).open(&name).map_err(failed)?;
    // Unnamed from here on: the space is given back when labdeck lets go of it, however it ends.
    std::fs::remove_file(&name).map_err(failed)?;

    let mut input = &*packed.file;
    std::io::Seek::rewind(&mut input).map_err(io_error)?;
    let mut decoder = flate2::read::MultiGzDecoder::new(std::io::BufReader::new(input));
    let mut buffer = vec![0u8; 256 * 1024];
    let mut size = 0u64;
    let mut cut = false;
    loop {
        match decoder.read(&mut buffer) {
            Ok(0) => break,
            Ok(n) => {
                let take = (n as u64).min(limit - size) as usize;
                out.write_all(&buffer[..take]).map_err(super::super::safety::write_error)?;
                size += take as u64;
                if take < n {
                    cut = true;
                    break;
                }
            }
            Err(_) if size > 0 => {
                cut = true;
                break;
            }
            Err(_) => return Err(ApiError::bad_request("bad_gzip", "압축을 풀 수 없는 파일입니다.")),
        }
    }
    Ok(Source { file: Arc::new(out), size, id: packed.id.clone(), gz: true, cut })
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::{write::GzEncoder, Compression};

    fn gz(bytes: &[u8]) -> Vec<u8> {
        let mut enc = GzEncoder::new(Vec::new(), Compression::fast());
        enc.write_all(bytes).unwrap();
        enc.finish().unwrap()
    }

    #[tokio::test]
    async fn gzip_is_unpacked_and_leaves_no_file_behind() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.log.gz");
        std::fs::write(&path, gz(b"one\ntwo\n")).unwrap();
        let state = dir.path().join("state");
        let source = open(path, state.clone()).await.unwrap();
        assert!(source.gz && !source.cut);
        assert_eq!(source.read(0, 100).unwrap(), b"one\ntwo\n");
        assert_eq!(std::fs::read_dir(&state).unwrap().count(), 0);
    }

    #[test]
    fn a_bomb_stops_at_the_limit() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("b.gz");
        std::fs::write(&path, gz(&vec![b'a'; 4_000_000])).unwrap();
        let (file, st) = open_regular_nonblock(&path, true).unwrap();
        let packed = Source { file: Arc::new(file), size: st.st_size as u64, id: "x".into(), gz: false, cut: false };
        let out = unpack(&packed, dir.path(), 1000).unwrap();
        assert_eq!((out.size, out.cut), (1000, true));
    }

    #[tokio::test]
    async fn a_broken_gzip_is_refused_or_marked_cut() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("c.gz");
        std::fs::write(&path, [0x1f, 0x8b, 9, 9, 9]).unwrap();
        assert!(open(path, dir.path().into()).await.is_err());
    }

    #[tokio::test]
    async fn an_open_file_does_not_wait_for_another_to_be_unpacked() {
        let dir = tempfile::tempdir().unwrap();
        let path = |name: &str| dir.path().join(name);
        std::fs::write(path("kept.gz"), gz(b"kept\n")).unwrap();
        std::fs::write(path("new.gz"), gz(b"new\n")).unwrap();
        std::fs::write(path("plain"), b"plain\n").unwrap();
        open(path("kept.gz"), dir.path().into()).await.unwrap();
        let unpacking = UNPACKING.clone().lock_owned().await;
        let soon = Duration::from_secs(20);
        for name in ["kept.gz", "plain"] {
            let opened = tokio::time::timeout(soon, open(path(name), dir.path().into())).await;
            assert!(opened.expect(name).is_ok());
        }
        let waiting = tokio::spawn(open(path("new.gz"), dir.path().into()));
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert!(!waiting.is_finished());
        drop(unpacking);
        assert_eq!(waiting.await.unwrap().unwrap().read(0, 9).unwrap(), b"new\n");
    }

    #[test]
    fn an_unpacked_file_nobody_reads_is_let_go() {
        let file = Arc::new(tempfile::tempfile().unwrap());
        let key = |time| ("idle".to_string(), 1, time, 0);
        let source = Source { file: file.clone(), size: 0, id: "idle".into(), gz: true, cut: false };
        keep(key(1), source.clone());
        keep(key(2), source.clone());
        assert!(kept(&key(1)).is_none(), "the copy of the file as it was before goes at once");
        assert!(still_kept(&key(2), Instant::now(), IDLE));
        assert!(!still_kept(&key(2), Instant::now() + IDLE, IDLE));
        assert!(kept(&key(2)).is_none());
        drop(source);
        assert_eq!(Arc::strong_count(&file), 1, "the disk has its room back");
    }
}
