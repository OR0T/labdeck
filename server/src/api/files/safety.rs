//! Path resolution, pinned DirFd (`openat`/`O_NOFOLLOW`), protected folders, bind-mount detection,
//! per-path operation locks, cancellation flags, and Hangul NFD/NFC normalization.

use std::collections::{HashMap, HashSet};
use std::ffi::{CString, OsStr, OsString};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use axum::http::StatusCode;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;

use crate::error::ApiError;

pub fn io_error(error: std::io::Error) -> ApiError {
    if error.raw_os_error() == Some(libc::ELOOP) {
        return ApiError::conflict("symlink", "경로 중간에 심볼릭 링크가 감지되어 작업을 중단했습니다.");
    }
    match error.kind() {
        std::io::ErrorKind::NotFound => ApiError::not_found("그런 파일이나 폴더가 없습니다."),
        std::io::ErrorKind::PermissionDenied => {
            ApiError::new(StatusCode::FORBIDDEN, "forbidden", "읽을 권한이 없습니다.")
        }
        _ => ApiError::internal("파일을 읽지 못했습니다."),
    }
}

pub fn write_error(error: std::io::Error) -> ApiError {
    match error.raw_os_error() {
        Some(libc::ENOSPC) => {
            return ApiError::new(StatusCode::INSUFFICIENT_STORAGE, "no_space", "디스크 공간이 부족합니다.");
        }
        Some(libc::ELOOP) => {
            return ApiError::conflict("symlink", "경로 중간에 심볼릭 링크가 감지되어 작업을 중단했습니다.");
        }
        Some(libc::EISDIR) | Some(libc::ENOTDIR) => {
            return ApiError::conflict("exists", "파일과 폴더를 서로 덮어쓸 수 없습니다.");
        }
        _ => {}
    }
    match error.kind() {
        std::io::ErrorKind::NotFound => ApiError::not_found("그런 파일이나 폴더가 없습니다."),
        std::io::ErrorKind::PermissionDenied => {
            ApiError::new(StatusCode::FORBIDDEN, "forbidden", "이 폴더에 쓸 권한이 없습니다.")
        }
        std::io::ErrorKind::AlreadyExists => ApiError::conflict("exists", "같은 이름의 항목이 이미 있습니다."),
        std::io::ErrorKind::DirectoryNotEmpty => {
            ApiError::conflict("not_empty", "폴더가 비어 있지 않습니다.")
        }
        std::io::ErrorKind::Unsupported => {
            ApiError::bad_request("unsupported", "특수 파일(FIFO, 소켓, 장치 파일)은 이 작업을 지원하지 않습니다.")
        }
        _ => ApiError::internal("파일 작업을 완료하지 못했습니다."),
    }
}

/// Encodes a non-UTF-8 path as `b64:<url-safe-base64>` so JSON clients can round-trip exact bytes.
pub fn encode_raw_path(path: &Path) -> Option<String> {
    if path.to_str().is_some() {
        return None;
    }
    Some(format!("b64:{}", URL_SAFE_NO_PAD.encode(path.as_os_str().as_bytes())))
}

/// Decodes either a plain absolute UTF-8 path or a `b64:...` raw Unix path.
pub fn decode_path(raw: &str) -> Result<PathBuf, ApiError> {
    if let Some(encoded) = raw.strip_prefix("b64:") {
        let bytes = URL_SAFE_NO_PAD
            .decode(encoded)
            .map_err(|_| ApiError::bad_request("bad_path", "경로 형식이 올바르지 않습니다."))?;
        if bytes.is_empty() || bytes[0] != b'/' || bytes.contains(&0) {
            return Err(ApiError::bad_request("bad_path", "경로는 /로 시작해야 합니다."));
        }
        return Ok(PathBuf::from(OsString::from_vec(bytes)));
    }
    if !raw.starts_with('/') || raw.contains('\0') {
        return Err(ApiError::bad_request("bad_path", "경로는 /로 시작해야 합니다."));
    }
    Ok(PathBuf::from(raw))
}

/// Rejects any path containing `..` components (used for recursive mkdir / upload mkdirs).
pub fn reject_parent_dir_components(path: &Path) -> Result<(), ApiError> {
    if !path.is_absolute() {
        return Err(ApiError::bad_request("bad_path", "경로는 /로 시작해야 합니다."));
    }
    for comp in path.components() {
        if matches!(comp, Component::ParentDir) {
            return Err(ApiError::bad_request("bad_path", "경로에 '..'을 포함할 수 없습니다."));
        }
    }
    Ok(())
}

/// Validates a single filename component (no `/`, NUL, `.`, `..`, empty, or > 255 bytes).
pub fn validate_name(raw: &str) -> Result<OsString, ApiError> {
    let bad = || ApiError::bad_request("bad_name", "이름이 올바르지 않습니다.");
    let bytes = if let Some(encoded) = raw.strip_prefix("b64:") {
        URL_SAFE_NO_PAD.decode(encoded).map_err(|_| bad())?
    } else {
        raw.as_bytes().to_vec()
    };
    if bytes.is_empty() || bytes.len() > 255 || bytes.contains(&b'/') || bytes.contains(&0) {
        return Err(bad());
    }
    if bytes == b"." || bytes == b".." {
        return Err(bad());
    }
    Ok(OsString::from_vec(bytes))
}

/// Resolves an existing path, following symlinks (used for browsing and reading).
pub async fn resolve_existing(path: &Path) -> Result<PathBuf, ApiError> {
    if !path.is_absolute() {
        return Err(ApiError::bad_request("bad_path", "경로는 /로 시작해야 합니다."));
    }
    tokio::fs::canonicalize(path).await.map_err(io_error)
}

/// Resolves the parent directory canonically while leaving the final component unfollowed.
/// Used for delete, move, rename, chmod, info, mkdir, touch, and upload so symlinks are acted
/// on themselves rather than followed.
pub async fn resolve_no_follow(path: &Path) -> Result<PathBuf, ApiError> {
    if !path.is_absolute() {
        return Err(ApiError::bad_request("bad_path", "경로는 /로 시작해야 합니다."));
    }
    if path == Path::new("/") {
        return Ok(PathBuf::from("/"));
    }
    // Reject trailing `..` or `.` explicitly.
    if matches!(path.components().next_back(), Some(Component::ParentDir | Component::CurDir)) {
        return Err(ApiError::bad_request("bad_name", "이름이 올바르지 않습니다."));
    }
    let name = path.file_name().ok_or_else(|| ApiError::bad_request("bad_name", "이름이 올바르지 않습니다."))?;
    if name.len() > 255 || name.as_bytes().contains(&0) {
        return Err(ApiError::bad_request("bad_name", "이름이 올바르지 않습니다."));
    }
    let parent = path.parent().ok_or_else(|| ApiError::bad_request("bad_path", "경로가 올바르지 않습니다."))?;
    let canon_parent = tokio::fs::canonicalize(parent).await.map_err(io_error)?;
    Ok(canon_parent.join(name))
}

/// Purely lexical normalization of an absolute path (resolves `.` and `..` without touching disk).
pub fn normalize_lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::from("/");
    for comp in path.components() {
        match comp {
            Component::RootDir => out = PathBuf::from("/"),
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            Component::Normal(seg) => out.push(seg),
            Component::Prefix(_) => {}
        }
    }
    out
}

/// Canonicalizes `path` even if its tail does not exist yet, properly resolving `..`, `.`,
/// and existing symlinks at every step.
pub fn canonicalize_loose(path: &Path) -> PathBuf {
    if let Ok(canon) = std::fs::canonicalize(path) {
        return canon;
    }
    let mut cur = PathBuf::from("/");
    for comp in path.components() {
        match comp {
            Component::RootDir => cur = PathBuf::from("/"),
            Component::CurDir => {}
            Component::ParentDir => {
                if let Ok(canon) = std::fs::canonicalize(&cur) {
                    cur = canon;
                }
                cur.pop();
            }
            Component::Normal(seg) => {
                cur.push(seg);
                if let Ok(canon) = std::fs::canonicalize(&cur) {
                    cur = canon;
                }
            }
            Component::Prefix(_) => {}
        }
    }
    cur
}

fn cstr_from_os(s: &OsStr) -> std::io::Result<CString> {
    CString::new(s.as_bytes()).map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidInput, "NUL in path"))
}

/// A directory file descriptor opened with `O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC`.
/// Operations on `DirFd` cannot be redirected by swapping an ancestor directory for a symlink.
pub struct DirFd(OwnedFd);

impl DirFd {
    /// Opens an already-canonical absolute directory path by walking component-by-component
    /// from `/` with `O_NOFOLLOW | O_DIRECTORY | O_CLOEXEC`. Fails with `ELOOP` if any
    /// component along the path was swapped for a symlink.
    pub fn open_verified(canon_dir: &Path) -> std::io::Result<Self> {
        if !canon_dir.is_absolute() {
            return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "path must be absolute"));
        }
        let root_c = CString::new("/").unwrap();
        let fd = unsafe { libc::open(root_c.as_ptr(), libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC) };
        if fd < 0 {
            return Err(std::io::Error::last_os_error());
        }
        let mut cur = DirFd(unsafe { OwnedFd::from_raw_fd(fd) });
        for comp in canon_dir.components() {
            match comp {
                Component::RootDir | Component::CurDir => {}
                Component::Normal(seg) => {
                    cur = cur.open_dir_nofollow(seg)?;
                }
                Component::ParentDir | Component::Prefix(_) => {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::InvalidInput,
                        "non-canonical component in verified path",
                    ));
                }
            }
        }
        Ok(cur)
    }

    pub fn as_raw_fd(&self) -> libc::c_int {
        self.0.as_raw_fd()
    }

    pub fn fstat(&self) -> std::io::Result<libc::stat> {
        let mut st: libc::stat = unsafe { std::mem::zeroed() };
        if unsafe { libc::fstat(self.as_raw_fd(), &mut st) } != 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(st)
    }

    pub fn lstat_at(&self, name: &OsStr) -> std::io::Result<libc::stat> {
        let cname = cstr_from_os(name)?;
        let mut st: libc::stat = unsafe { std::mem::zeroed() };
        if unsafe { libc::fstatat(self.as_raw_fd(), cname.as_ptr(), &mut st, libc::AT_SYMLINK_NOFOLLOW) } != 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(st)
    }

    pub fn open_dir_nofollow(&self, name: &OsStr) -> std::io::Result<Self> {
        let cname = cstr_from_os(name)?;
        let fd = unsafe {
            libc::openat(
                self.as_raw_fd(),
                cname.as_ptr(),
                libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
            )
        };
        if fd < 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(DirFd(unsafe { OwnedFd::from_raw_fd(fd) }))
    }

    /// Opens a regular file without following symlinks and without blocking on FIFOs.
    /// Returns `Err(Unsupported)` if the entry is not a regular file (e.g., FIFO, socket, device).
    pub fn open_regular_read(&self, name: &OsStr) -> std::io::Result<(std::fs::File, libc::stat)> {
        let cname = cstr_from_os(name)?;
        let fd = unsafe {
            libc::openat(
                self.as_raw_fd(),
                cname.as_ptr(),
                libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC,
            )
        };
        if fd < 0 {
            return Err(std::io::Error::last_os_error());
        }
        let owned = unsafe { OwnedFd::from_raw_fd(fd) };
        let mut st: libc::stat = unsafe { std::mem::zeroed() };
        if unsafe { libc::fstat(owned.as_raw_fd(), &mut st) } != 0 {
            return Err(std::io::Error::last_os_error());
        }
        if (st.st_mode & libc::S_IFMT) != libc::S_IFREG {
            return Err(std::io::Error::new(std::io::ErrorKind::Unsupported, "not a regular file"));
        }
        Ok((std::fs::File::from(owned), st))
    }

    pub fn create_new_file(&self, name: &OsStr, mode: u32) -> std::io::Result<std::fs::File> {
        let cname = cstr_from_os(name)?;
        let fd = unsafe {
            libc::openat(
                self.as_raw_fd(),
                cname.as_ptr(),
                libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_NOFOLLOW | libc::O_CLOEXEC,
                mode as libc::c_uint,
            )
        };
        if fd < 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(std::fs::File::from(unsafe { OwnedFd::from_raw_fd(fd) }))
    }

    pub fn mkdir_at(&self, name: &OsStr, mode: u32) -> std::io::Result<()> {
        let cname = cstr_from_os(name)?;
        if unsafe { libc::mkdirat(self.as_raw_fd(), cname.as_ptr(), mode as libc::mode_t) } != 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(())
    }

    pub fn symlink_at(&self, target: &OsStr, name: &OsStr) -> std::io::Result<()> {
        let ctarget = cstr_from_os(target)?;
        let cname = cstr_from_os(name)?;
        if unsafe { libc::symlinkat(ctarget.as_ptr(), self.as_raw_fd(), cname.as_ptr()) } != 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(())
    }

    pub fn unlink_at(&self, name: &OsStr, is_dir: bool) -> std::io::Result<()> {
        let cname = cstr_from_os(name)?;
        let flags = if is_dir { libc::AT_REMOVEDIR } else { 0 };
        if unsafe { libc::unlinkat(self.as_raw_fd(), cname.as_ptr(), flags) } != 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(())
    }

    /// Renames `(self, old_name)` to `(new_dir, new_name)`.
    /// When `noreplace` is true, uses Linux `renameat2(..., RENAME_NOREPLACE)` for kernel-atomic
    /// refusal if the target already exists.
    pub fn rename_at(
        &self,
        old_name: &OsStr,
        new_dir: &DirFd,
        new_name: &OsStr,
        noreplace: bool,
    ) -> std::io::Result<()> {
        let cold = cstr_from_os(old_name)?;
        let cnew = cstr_from_os(new_name)?;
        if noreplace {
            let rc = unsafe {
                libc::syscall(
                    libc::SYS_renameat2,
                    self.as_raw_fd(),
                    cold.as_ptr(),
                    new_dir.as_raw_fd(),
                    cnew.as_ptr(),
                    libc::RENAME_NOREPLACE as libc::c_uint,
                )
            };
            if rc == 0 {
                return Ok(());
            }
            let err = std::io::Error::last_os_error();
            if matches!(err.raw_os_error(), Some(libc::ENOSYS) | Some(libc::EINVAL) | Some(libc::EOPNOTSUPP)) {
                // Fallback for filesystems without RENAME_NOREPLACE: verify non-existence then rename.
                if new_dir.lstat_at(new_name).is_ok() {
                    return Err(std::io::Error::from_raw_os_error(libc::EEXIST));
                }
                if unsafe { libc::renameat(self.as_raw_fd(), cold.as_ptr(), new_dir.as_raw_fd(), cnew.as_ptr()) } != 0
                {
                    return Err(std::io::Error::last_os_error());
                }
                return Ok(());
            }
            return Err(err);
        }
        if unsafe { libc::renameat(self.as_raw_fd(), cold.as_ptr(), new_dir.as_raw_fd(), cnew.as_ptr()) } != 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(())
    }

    pub fn readlink_at(&self, name: &OsStr) -> std::io::Result<OsString> {
        let cname = cstr_from_os(name)?;
        let mut buf = vec![0u8; 4096];
        loop {
            let n = unsafe {
                libc::readlinkat(
                    self.as_raw_fd(),
                    cname.as_ptr(),
                    buf.as_mut_ptr() as *mut libc::c_char,
                    buf.len(),
                )
            };
            if n < 0 {
                return Err(std::io::Error::last_os_error());
            }
            let n = n as usize;
            if n < buf.len() {
                buf.truncate(n);
                return Ok(OsString::from_vec(buf));
            }
            buf.resize(buf.len() * 2, 0);
        }
    }

    pub fn chgrp_nofollow(&self, name: &OsStr, group: libc::gid_t) {
        if let Ok(cname) = CString::new(name.as_bytes()) {
            unsafe { libc::fchownat(self.as_raw_fd(), cname.as_ptr(), libc::uid_t::MAX, group, libc::AT_SYMLINK_NOFOLLOW) };
        }
    }

    pub fn chmod_nofollow(&self, name: &OsStr, mode: u32) -> std::io::Result<()> {
        let st = self.lstat_at(name)?;
        if (st.st_mode & libc::S_IFMT) == libc::S_IFLNK {
            return Err(std::io::Error::from_raw_os_error(libc::ELOOP));
        }
        let cname = cstr_from_os(name)?;
        let fd = unsafe {
            libc::openat(
                self.as_raw_fd(),
                cname.as_ptr(),
                libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC,
            )
        };
        if fd >= 0 {
            let owned = unsafe { OwnedFd::from_raw_fd(fd) };
            if unsafe { libc::fchmod(owned.as_raw_fd(), mode as libc::mode_t) } != 0 {
                return Err(std::io::Error::last_os_error());
            }
            return Ok(());
        }
        let err = std::io::Error::last_os_error();
        if err.raw_os_error() == Some(libc::EACCES) {
            // Owner changing permissions on a 0o000 file: re-verify not symlink and use pinned dirfd.
            let st2 = self.lstat_at(name)?;
            if (st2.st_mode & libc::S_IFMT) == libc::S_IFLNK {
                return Err(std::io::Error::from_raw_os_error(libc::ELOOP));
            }
            if unsafe { libc::fchmodat(self.as_raw_fd(), cname.as_ptr(), mode as libc::mode_t, 0) } != 0 {
                return Err(std::io::Error::last_os_error());
            }
            return Ok(());
        }
        Err(err)
    }

    pub fn utimens_nofollow(&self, name: &OsStr, atime: libc::timespec, mtime: libc::timespec) -> std::io::Result<()> {
        let cname = cstr_from_os(name)?;
        let times = [atime, mtime];
        if unsafe { libc::utimensat(self.as_raw_fd(), cname.as_ptr(), times.as_ptr(), libc::AT_SYMLINK_NOFOLLOW) } != 0
        {
            return Err(std::io::Error::last_os_error());
        }
        Ok(())
    }

    pub fn list_names(&self) -> std::io::Result<Vec<OsString>> {
        let dup_fd = unsafe { libc::fcntl(self.as_raw_fd(), libc::F_DUPFD_CLOEXEC, 0) };
        if dup_fd < 0 {
            return Err(std::io::Error::last_os_error());
        }
        let dirp = unsafe { libc::fdopendir(dup_fd) };
        if dirp.is_null() {
            let err = std::io::Error::last_os_error();
            unsafe { libc::close(dup_fd) };
            return Err(err);
        }
        let mut names = Vec::new();
        loop {
            unsafe {
                *libc::__errno_location() = 0;
            }
            let ent = unsafe { libc::readdir(dirp) };
            if ent.is_null() {
                let err = unsafe { *libc::__errno_location() };
                unsafe { libc::closedir(dirp) };
                if err != 0 {
                    return Err(std::io::Error::from_raw_os_error(err));
                }
                return Ok(names);
            }
            let cstr = unsafe { std::ffi::CStr::from_ptr((*ent).d_name.as_ptr()) };
            let bytes = cstr.to_bytes();
            if bytes != b"." && bytes != b".." {
                names.push(OsString::from_vec(bytes.to_vec()));
            }
        }
    }

    pub fn is_dir_empty(&self, name: &OsStr) -> std::io::Result<bool> {
        let sub = self.open_dir_nofollow(name)?;
        Ok(sub.list_names()?.is_empty())
    }

    /// Removes `name` and all below it without following symlinks. Stays on the file system
    /// `name` is on: a folder where another one is mounted is refused, with what it holds.
    /// `make_writable` is for this module's own unfinished copies: it opens folders kept shut.
    pub fn remove_tree_at(&self, name: &OsStr, make_writable: bool) -> std::io::Result<()> {
        let dev = self.lstat_at(name)?.st_dev;
        self.remove_tree_on(name, make_writable, dev)
    }

    fn remove_tree_on(&self, name: &OsStr, make_writable: bool, dev: libc::dev_t) -> std::io::Result<()> {
        let st = self.lstat_at(name)?;
        if (st.st_mode & libc::S_IFMT) != libc::S_IFDIR {
            return self.unlink_at(name, false);
        }
        if st.st_dev != dev {
            return Err(std::io::Error::from_raw_os_error(libc::EBUSY));
        }
        if make_writable {
            let _ = self.chmod_nofollow(name, 0o700);
        }
        let sub = self.open_dir_nofollow(name)?;
        // The folder opened, not the name: something may have been mounted there meanwhile.
        if sub.fstat()?.st_dev != dev {
            return Err(std::io::Error::from_raw_os_error(libc::EBUSY));
        }
        let children = sub.list_names()?;
        for child in children {
            sub.remove_tree_on(&child, make_writable, dev)?;
        }
        drop(sub);
        self.unlink_at(name, true)
    }

    /// Removes from the source of a finished move what its copy holds. A file that is not in the
    /// copy, or is no longer what was copied, was written while the copy was made: it stays, and
    /// so do the folders it is in. Returns whether all of the source is gone.
    pub fn remove_copied_at(&self, name: &OsStr, copy_dir: &DirFd, copy_name: &OsStr) -> std::io::Result<bool> {
        let st = self.lstat_at(name)?;
        let Ok(copy) = copy_dir.lstat_at(copy_name) else { return Ok(false) };
        if (st.st_mode & libc::S_IFMT) != (copy.st_mode & libc::S_IFMT) {
            return Ok(false);
        }
        if (st.st_mode & libc::S_IFMT) != libc::S_IFDIR {
            // Some file systems keep times in coarser steps than the one copied from.
            let same_time = st.st_mtime == copy.st_mtime
                && (st.st_mtime_nsec == copy.st_mtime_nsec
                    || (copy.st_mtime_nsec % 100 == 0 && copy.st_mtime_nsec <= st.st_mtime_nsec));
            if st.st_size != copy.st_size || !same_time {
                return Ok(false);
            }
            self.unlink_at(name, false)?;
            return Ok(true);
        }
        let sub = self.open_dir_nofollow(name)?;
        let copy_sub = copy_dir.open_dir_nofollow(copy_name)?;
        let mut all = true;
        for child in sub.list_names()? {
            all &= sub.remove_copied_at(&child, &copy_sub, &child)?;
        }
        drop(sub);
        if !all {
            return Ok(false);
        }
        match self.unlink_at(name, true) {
            Ok(()) => Ok(true),
            Err(e) if e.raw_os_error() == Some(libc::ENOTEMPTY) => Ok(false),
            Err(e) => Err(e),
        }
    }

    pub fn sync(&self) {
        let _ = unsafe { libc::fsync(self.as_raw_fd()) };
    }
}

/// Opens a regular file at `path` (following symlinks ONLY if `follow` is true) without ever
/// blocking on a FIFO, and confirms via `fstat` that it is a regular file.
pub fn open_regular_nonblock(path: &Path, follow: bool) -> std::io::Result<(std::fs::File, libc::stat)> {
    let cpath = cstr_from_os(path.as_os_str())?;
    let mut flags = libc::O_RDONLY | libc::O_NONBLOCK | libc::O_CLOEXEC;
    if !follow {
        flags |= libc::O_NOFOLLOW;
    }
    let fd = unsafe { libc::open(cpath.as_ptr(), flags) };
    if fd < 0 {
        return Err(std::io::Error::last_os_error());
    }
    let owned = unsafe { OwnedFd::from_raw_fd(fd) };
    let mut st: libc::stat = unsafe { std::mem::zeroed() };
    if unsafe { libc::fstat(owned.as_raw_fd(), &mut st) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    if (st.st_mode & libc::S_IFMT) != libc::S_IFREG {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "not a regular file"));
    }
    Ok((std::fs::File::from(owned), st))
}

/// Unescapes octal escapes (`\040`, `\011`, `\012`, `\134`) from `/proc/self/mountinfo`.
fn unescape_mountinfo(raw: &str) -> Vec<u8> {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 3 < bytes.len() {
            if let Ok(s) = std::str::from_utf8(&bytes[i + 1..i + 4]) {
                if let Ok(val) = u8::from_str_radix(s, 8) {
                    out.push(val);
                    i += 4;
                    continue;
                }
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    out
}

/// Parses mount-point paths from Linux `/proc/self/mountinfo` text (includes bind mounts).
pub fn parse_mountinfo_paths(content: &str) -> HashSet<PathBuf> {
    let mut out = HashSet::new();
    for line in content.lines() {
        let mut fields = line.split(' ');
        // mountinfo columns: 0:id 1:parent_id 2:major:minor 3:root 4:mount_point ...
        let Some(mp) = fields.nth(4) else { continue };
        let path = PathBuf::from(OsString::from_vec(unescape_mountinfo(mp)));
        out.insert(path);
    }
    out
}

/// The first place below `dir`, itself left out, where something is mounted.
fn mounted_below<'a>(mounts: &'a HashSet<PathBuf>, dir: &Path) -> Option<&'a PathBuf> {
    mounts.iter().filter(|m| m.as_path() != dir && m.starts_with(dir)).min()
}

/// Refuses a folder that something is mounted in: removing it for good would empty what is
/// mounted there, such as a colleague's folder or a remote disk.
pub fn check_nothing_mounted_below(dir: &Path) -> Result<(), ApiError> {
    let dir = std::fs::canonicalize(dir).unwrap_or_else(|_| normalize_lexical(dir));
    match mounted_below(&proc_mount_points(), &dir) {
        None => Ok(()),
        Some(_) => Err(ApiError::new(
            axum::http::StatusCode::FORBIDDEN,
            "protected",
            "폴더 안에 다른 디스크나 원격 폴더가 연결되어 있어 지우지 않았습니다. 연결을 해제한 뒤 다시 시도해 주세요.",
        )),
    }
}

fn proc_mount_points() -> HashSet<PathBuf> {
    std::fs::read_to_string("/proc/self/mountinfo")
        .map(|s| parse_mountinfo_paths(&s))
        .unwrap_or_default()
}

/// Returns true when `path` is `/`, has a different `st_dev` than its parent, or is listed
/// as a mount point (including same-filesystem bind mounts) in `/proc/self/mountinfo`.
pub fn is_mount_point(path: &Path) -> bool {
    let lex = normalize_lexical(path);
    if lex == Path::new("/") {
        return true;
    }
    let Ok(meta) = std::fs::symlink_metadata(&lex) else {
        return false;
    };
    if meta.file_type().is_symlink() {
        return false;
    }
    if let Some(parent) = lex.parent() {
        if let Ok(pmeta) = std::fs::symlink_metadata(parent) {
            if meta.dev() != pmeta.dev() {
                return true;
            }
        }
    } else {
        return true;
    }
    let mounts = proc_mount_points();
    if mounts.contains(&lex) {
        return true;
    }
    if let Ok(canon) = std::fs::canonicalize(&lex) {
        if mounts.contains(&canon) {
            return true;
        }
    }
    false
}

fn ancestor_inodes(path: &Path) -> HashSet<(u64, u64)> {
    let mut set = HashSet::new();
    for variant in [normalize_lexical(path), canonicalize_loose(path)] {
        let mut cur = variant.as_path();
        loop {
            if let Ok(m) = std::fs::symlink_metadata(cur) {
                set.insert((m.dev(), m.ino()));
            }
            if let Ok(m) = std::fs::metadata(cur) {
                set.insert((m.dev(), m.ino()));
            }
            match cur.parent() {
                Some(p) if p != cur => cur = p,
                _ => break,
            }
        }
    }
    set
}

fn target_has_ancestor_inode(path: &Path, needle: (u64, u64)) -> bool {
    for variant in [normalize_lexical(path), canonicalize_loose(path)] {
        let mut cur = variant.as_path();
        loop {
            if let Ok(m) = std::fs::symlink_metadata(cur) {
                if (m.dev(), m.ino()) == needle {
                    return true;
                }
            }
            if let Ok(m) = std::fs::metadata(cur) {
                if (m.dev(), m.ino()) == needle {
                    return true;
                }
            }
            match cur.parent() {
                Some(p) if p != cur => cur = p,
                _ => break,
            }
        }
    }
    false
}

fn state_dir_protected() -> ApiError {
    ApiError::new(StatusCode::FORBIDDEN, "protected", "labdeck 상태 폴더는 수정하거나 지울 수 없습니다.")
}

/// Refuses labdeck's own state folder and everything in it, including via `..`, `//`, symlinks,
/// `/proc/self/root`, or same-inode bind mounts. For a folder that something is put into: the
/// folders above the state folder, such as the home folder, take files as any other.
pub fn check_outside_state_dir(path: &Path, state_dir: &Path) -> Result<(), ApiError> {
    let states = [canonicalize_loose(state_dir), normalize_lexical(state_dir)];
    let mut targets = vec![canonicalize_loose(path), normalize_lexical(path)];
    if let (Some(parent), Some(name)) = (path.parent(), path.file_name()) {
        targets.push(canonicalize_loose(parent).join(name));
    }
    if targets.iter().any(|t| states.iter().any(|s| t.starts_with(s))) {
        return Err(state_dir_protected());
    }
    // Inode-based check catches bind-mounted aliases and /proc/self/root spellings.
    if let Ok(smeta) = std::fs::metadata(&states[0]) {
        if target_has_ancestor_inode(path, (smeta.dev(), smeta.ino())) {
            return Err(state_dir_protected());
        }
    }
    Ok(())
}

/// Refuses any replace, move, rename, chmod, or delete touching labdeck's own state folder: the
/// folder, what is in it (`check_outside_state_dir`), and the folders that hold it.
pub fn check_not_state_dir(path: &Path, state_dir: &Path) -> Result<(), ApiError> {
    check_outside_state_dir(path, state_dir)?;
    let raw_state = normalize_lexical(state_dir);
    let canon_state = canonicalize_loose(state_dir);
    let target_canon = canonicalize_loose(path);
    let target_lex = normalize_lexical(path);
    let holds = |t: &Path| canon_state.starts_with(t) || raw_state.starts_with(t);
    if holds(&target_canon) || holds(&target_lex) {
        return Err(state_dir_protected());
    }
    if let (Some(parent), Some(name)) = (path.parent(), path.file_name()) {
        if holds(&canonicalize_loose(parent).join(name)) {
            return Err(state_dir_protected());
        }
    }
    let state_anc = ancestor_inodes(state_dir);
    for meta in [std::fs::symlink_metadata(&target_lex).ok(), std::fs::metadata(&target_canon).ok()]
        .into_iter()
        .flatten()
    {
        if state_anc.contains(&(meta.dev(), meta.ino())) {
            return Err(state_dir_protected());
        }
    }
    Ok(())
}

/// Refuses deleting, moving, or renaming `/`, the user's home folders (including symlinked home
/// and raw/canonical ancestors), mount points (including bind mounts), `/proc/*/root`,
/// or labdeck's state folder.
pub fn check_not_protected_root(path: &Path, homes: &[PathBuf], state_dir: &Path) -> Result<(), ApiError> {
    check_not_state_dir(path, state_dir)?;
    let forbidden = |msg: &str| ApiError::new(StatusCode::FORBIDDEN, "protected", msg);

    let lex = normalize_lexical(path);
    let canon = canonicalize_loose(path);
    if lex == Path::new("/") || canon == Path::new("/") {
        return Err(forbidden("루트 폴더(/)는 옮기거나 지울 수 없습니다."));
    }
    // Protect /proc/<pid>/root and /proc/self/root magic links.
    if lex.starts_with("/proc") && lex.file_name() == Some(OsStr::new("root")) {
        return Err(forbidden("루트 폴더(/)는 옮기거나 지울 수 없습니다."));
    }

    for home in homes {
        if [normalize_lexical(home), canonicalize_loose(home)].iter().any(|h| h.starts_with(&lex)) {
            return Err(forbidden("홈 폴더와 그 상위 폴더는 옮기거나 지울 수 없습니다."));
        }
    }

    // Check unfollowed `(dev, ino)` against home and its raw+canonical ancestors
    // (catches symlinked home itself, bind-mounted home aliases, and /proc/self/root/<home>,
    // without blocking deletion of an unrelated user symlink pointing to a subdirectory).
    if let Ok(lmeta) = std::fs::symlink_metadata(&lex) {
        if homes.iter().any(|home| ancestor_inodes(home).contains(&(lmeta.dev(), lmeta.ino()))) {
            return Err(forbidden("홈 폴더와 그 상위 폴더는 옮기거나 지울 수 없습니다."));
        }
    }

    if is_mount_point(&lex) {
        return Err(forbidden("마운트 지점은 옮기거나 지울 수 없습니다."));
    }
    Ok(())
}

/// Resolves what is to be deleted (`resolve_no_follow`), refused as `check_not_protected_root`
/// does, as it was asked for and as it is resolved. On a thread for blocking work: a mount whose
/// server is gone holds whoever looks at it.
pub async fn resolve_deletable(asked: PathBuf, homes: &[PathBuf], state_dir: &Path) -> Result<PathBuf, ApiError> {
    let failed = |_| ApiError::internal("파일을 읽지 못했습니다.");
    let (homes, state_dir) = (homes.to_vec(), state_dir.to_path_buf());
    let (asked, homes, state_dir) = tokio::task::spawn_blocking(move || {
        check_not_protected_root(&asked, &homes, &state_dir).map(|()| (asked, homes, state_dir))
    })
    .await
    .map_err(failed)??;
    let target = resolve_no_follow(&asked).await?;
    tokio::task::spawn_blocking(move || check_not_protected_root(&target, &homes, &state_dir).map(|()| target)).await.map_err(failed)?
}

/// Refuses moving or copying a directory `src` into itself or any of its descendants.
pub fn check_not_into_self(src: &Path, dest_dir: &Path) -> Result<(), ApiError> {
    let Ok(meta) = std::fs::symlink_metadata(src) else {
        return Ok(());
    };
    if !meta.is_dir() {
        return Ok(());
    }
    let canon_src = canonicalize_loose(src);
    let canon_dest = canonicalize_loose(dest_dir);
    if canon_dest == canon_src || canon_dest.starts_with(&canon_src) {
        return Err(ApiError::bad_request(
            "into_self",
            "폴더를 자기 자신이나 하위 폴더로 옮기거나 복사할 수 없습니다.",
        ));
    }
    // Also check by inode in case of bind mounts.
    let src_id = (meta.dev(), meta.ino());
    if target_has_ancestor_inode(dest_dir, src_id) {
        return Err(ApiError::bad_request(
            "into_self",
            "폴더를 자기 자신이나 하위 폴더로 옮기거나 복사할 수 없습니다.",
        ));
    }
    Ok(())
}

pub fn random_tag() -> String {
    hex::encode(rand::random::<[u8; 4]>())
}

/// Stable entry identity & version stamp for safe Undo verification.
pub fn stat_stamp(st: &libc::stat) -> String {
    format!(
        "{}:{}:{}:{}:{}:{}",
        st.st_dev,
        st.st_ino,
        st.st_size,
        st.st_mtime,
        st.st_mtime_nsec,
        st.st_mode & 0o177777
    )
}

pub fn stat_times(st: &libc::stat) -> [libc::timespec; 2] {
    [
        libc::timespec { tv_sec: st.st_atime, tv_nsec: st.st_atime_nsec },
        libc::timespec { tv_sec: st.st_mtime, tv_nsec: st.st_mtime_nsec },
    ]
}

/// Per-path synchronous lock registry to serialize concurrent mutating requests on the same path
/// within this process (acquired in sorted path order to avoid deadlocks).
fn path_lock_table() -> &'static Mutex<HashMap<PathBuf, Arc<Mutex<()>>>> {
    static TABLE: OnceLock<Mutex<HashMap<PathBuf, Arc<Mutex<()>>>>> = OnceLock::new();
    TABLE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Runs `f` while holding per-path mutexes for all `paths` (sorted & deduplicated).
pub fn with_path_locks<R>(mut paths: Vec<PathBuf>, f: impl FnOnce() -> R) -> R {
    paths.sort();
    paths.dedup();
    let mutexes: Vec<Arc<Mutex<()>>> = {
        let mut table = path_lock_table().lock().unwrap_or_else(|p| p.into_inner());
        if table.len() > 4096 {
            table.retain(|_, v| Arc::strong_count(v) > 1);
        }
        paths
            .into_iter()
            .map(|p| table.entry(p).or_insert_with(|| Arc::new(Mutex::new(()))).clone())
            .collect()
    };
    let _guards: Vec<_> = mutexes.iter().map(|m| m.lock().unwrap_or_else(|p| p.into_inner())).collect();
    f()
}

/// Cancellation guard for blocking tasks: sets `flag` to true when the owning async future drops
/// (e.g., when the browser disconnects or navigates away).
pub struct CancelOnDrop(pub Arc<AtomicBool>);

impl CancelOnDrop {
    pub fn new() -> (Self, Arc<AtomicBool>) {
        let flag = Arc::new(AtomicBool::new(false));
        (CancelOnDrop(flag.clone()), flag)
    }
}

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// Composes Hangul NFD Jamo sequences (L + V [+ T]) into NFC syllables and lowercases,
/// so NFC Korean queries match macOS NFD filenames (and vice versa).
pub fn fold_korean_nfd(input: &str) -> String {
    const S_BASE: u32 = 0xAC00;
    const L_BASE: u32 = 0x1100;
    const V_BASE: u32 = 0x1161;
    const T_BASE: u32 = 0x11A7;
    const L_COUNT: u32 = 19;
    const V_COUNT: u32 = 21;
    const T_COUNT: u32 = 28;

    let chars: Vec<char> = input.chars().collect();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i] as u32;
        if (L_BASE..L_BASE + L_COUNT).contains(&c) && i + 1 < chars.len() {
            let v = chars[i + 1] as u32;
            if (V_BASE..V_BASE + V_COUNT).contains(&v) {
                let l_idx = c - L_BASE;
                let v_idx = v - V_BASE;
                let mut t_idx = 0u32;
                let mut step = 2;
                if i + 2 < chars.len() {
                    let t = chars[i + 2] as u32;
                    if (T_BASE + 1..T_BASE + T_COUNT).contains(&t) {
                        t_idx = t - T_BASE;
                        step = 3;
                    }
                }
                let syllable = S_BASE + (l_idx * V_COUNT + v_idx) * T_COUNT + t_idx;
                if let Some(composed) = char::from_u32(syllable) {
                    out.push(composed);
                    i += step;
                    continue;
                }
            }
        }
        // Also handle precomposed LV syllable followed by trailing Jamo T.
        if (S_BASE..S_BASE + L_COUNT * V_COUNT * T_COUNT).contains(&c)
            && (c - S_BASE).is_multiple_of(T_COUNT)
            && i + 1 < chars.len()
        {
            let t = chars[i + 1] as u32;
            if (T_BASE + 1..T_BASE + T_COUNT).contains(&t) {
                if let Some(composed) = char::from_u32(c + (t - T_BASE)) {
                    out.push(composed);
                    i += 2;
                    continue;
                }
            }
        }
        for lower in chars[i].to_lowercase() {
            out.push(lower);
        }
        i += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hangul_nfd_matches_nfc() {
        let nfd = "\u{1100}\u{1161}\u{1102}\u{1161}\u{1103}\u{1161}ABC";
        assert_eq!(fold_korean_nfd(nfd), "가나다abc");
        let with_final = "\u{1112}\u{1161}\u{11AB}\u{1100}\u{1173}\u{11AF}";
        assert_eq!(fold_korean_nfd(with_final), "한글");
    }

    #[test]
    fn root_is_mount_point() {
        assert!(is_mount_point(Path::new("/")));
    }

    #[test]
    fn parse_mountinfo_detects_bind_mounts_and_spaces() {
        let sample = "\
31 1 259:2 / / rw,relatime shared:1 - ext4 /dev/md0 rw
99 31 259:2 /opt/real /opt/cad\\040bind rw,relatime shared:1 - ext4 /dev/md0 rw
";
        let mounts = parse_mountinfo_paths(sample);
        assert!(mounts.contains(Path::new("/")));
        assert!(mounts.contains(Path::new("/opt/cad bind")));
    }

    #[test]
    fn canonicalize_loose_resolves_dotdot_in_nonexistent_tail() {
        let dir = tempfile::tempdir_in("/tmp").unwrap();
        let state = dir.path().join("state");
        std::fs::create_dir(&state).unwrap();
        let tricky = dir.path().join("no_such_dir/../state/evil");
        let resolved = canonicalize_loose(&tricky);
        assert_eq!(resolved, std::fs::canonicalize(&state).unwrap().join("evil"));
        assert!(check_not_state_dir(&tricky, &state).is_err());
    }

    #[test]
    fn dirfd_rejects_swapped_symlink_parent() {
        let dir = tempfile::tempdir_in("/tmp").unwrap();
        let real = dir.path().join("real");
        let decoy = dir.path().join("decoy");
        std::fs::create_dir(&real).unwrap();
        std::fs::create_dir(&decoy).unwrap();
        let link = dir.path().join("swapped");
        std::os::unix::fs::symlink(&real, &link).unwrap();

        let err = DirFd::open_verified(&link).err().expect("DirFd must reject symlink");
        assert!(
            matches!(err.raw_os_error(), Some(libc::ELOOP) | Some(libc::ENOTDIR)),
            "expected ELOOP or ENOTDIR, got {err:?}"
        );
    }
}

#[cfg(test)]
mod removal_tests {
    use super::*;

    #[test]
    fn a_mount_inside_a_folder_is_found_and_one_beside_it_is_not() {
        let mounts = parse_mountinfo_paths(
            "1 0 8:1 / / rw - ext4 a rw\n2 1 0:5 / /home/u/work/remote\\040disk rw - fuse.sshfs b rw\n",
        );
        assert_eq!(mounted_below(&mounts, Path::new("/home/u/work")), Some(&PathBuf::from("/home/u/work/remote disk")));
        assert_eq!(mounted_below(&mounts, Path::new("/home/u/wor")), None);
        assert_eq!(mounted_below(&mounts, Path::new("/home/u/work/remote disk")), None);
    }

    #[test]
    fn a_tree_on_another_file_system_is_not_emptied() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir(tmp.path().join("disk")).unwrap();
        std::fs::write(tmp.path().join("disk/data"), "x").unwrap();
        let dir = DirFd::open_verified(&std::fs::canonicalize(tmp.path()).unwrap()).unwrap();
        let other = dir.fstat().unwrap().st_dev + 1;
        assert!(dir.remove_tree_on(OsStr::new("disk"), false, other).is_err());
        assert!(tmp.path().join("disk/data").exists());
        dir.remove_tree_at(OsStr::new("disk"), false).unwrap();
        assert!(!tmp.path().join("disk").exists());
    }

    #[test]
    fn what_was_written_while_a_folder_was_copied_stays_in_its_source() {
        let tmp = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(tmp.path()).unwrap();
        for d in ["src/run/logs", "src/done", "copy/run/logs", "copy/done"] {
            std::fs::create_dir_all(root.join(d)).unwrap();
        }
        let old = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
        for f in ["run/a", "run/grew", "done/b"] {
            for side in ["src", "copy"] {
                let path = root.join(side).join(f);
                std::fs::write(&path, "same").unwrap();
                std::fs::File::options().write(true).open(&path).unwrap().set_modified(old).unwrap();
            }
        }
        // A job went on writing in the source after these were copied.
        std::fs::write(root.join("src/run/grew"), "same and more").unwrap();
        std::fs::write(root.join("src/run/logs/new.log"), "new").unwrap();
        let dir = DirFd::open_verified(&root).unwrap();
        assert!(!dir.remove_copied_at(OsStr::new("src"), &dir, OsStr::new("copy")).unwrap());
        assert_eq!(std::fs::read_to_string(root.join("src/run/grew")).unwrap(), "same and more");
        assert!(root.join("src/run/logs/new.log").exists());
        assert!(!root.join("src/run/a").exists() && !root.join("src/done").exists());
        assert!(root.join("copy/run/a").exists());
    }
}
