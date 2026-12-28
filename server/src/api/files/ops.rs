//! Mutating file operations: mkdir, touch, rename, move, copy, duplicate, chmod, and permanent delete.

use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::fd::AsRawFd;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Component, Path, PathBuf};

use axum::extract::State;
use axum::http::StatusCode;
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::app::AppState;
use crate::auth::Authed;
use crate::error::{ApiError, Body as JsonBody};

use super::safety::{
    canonicalize_loose, check_not_into_self, check_nothing_mounted_below, check_not_protected_root, check_not_state_dir, resolve_deletable, check_outside_state_dir, decode_path,
    encode_raw_path, fold_korean_nfd, io_error, random_tag, reject_parent_dir_components, resolve_existing,
    resolve_no_follow, stat_stamp, stat_times, validate_name, with_path_locks, write_error, DirFd,
};

const COPY_CHUNK: usize = 64 * 1024;

#[derive(Deserialize)]
pub struct SinglePath {
    pub path: String,
    #[serde(default)]
    pub recursive: bool,
}

/// Safely creates directory components under an existing ancestor using pinned `DirFd`
/// (`O_NOFOLLOW | O_DIRECTORY`), rejecting `..` and checking `state_dir` at every step.
pub fn mkdir_all_safe(path: &Path, state_dir: &Path) -> Result<PathBuf, ApiError> {
    reject_parent_dir_components(path)?;
    check_outside_state_dir(path, state_dir)?;

    // Walk up until we find the deepest existing ancestor.
    let mut missing: Vec<OsString> = Vec::new();
    let mut cur = path;
    while std::fs::symlink_metadata(cur).is_err() {
        let name = cur
            .file_name()
            .ok_or_else(|| ApiError::bad_request("bad_path", "경로가 올바르지 않습니다."))?;
        if name.len() > 255 || name.as_bytes().contains(&0) {
            return Err(ApiError::bad_request("bad_name", "이름이 올바르지 않습니다."));
        }
        missing.push(name.to_os_string());
        cur = cur.parent().ok_or_else(|| ApiError::bad_request("bad_path", "경로가 올바르지 않습니다."))?;
    }

    let canon_base = std::fs::canonicalize(cur).map_err(io_error)?;
    let mut full = canon_base.clone();
    check_outside_state_dir(&full, state_dir)?;
    let mut dirfd = DirFd::open_verified(&canon_base).map_err(write_error)?;

    for seg in missing.into_iter().rev() {
        full.push(&seg);
        check_outside_state_dir(&full, state_dir)?;
        match dirfd.mkdir_at(&seg, 0o777) {
            Ok(()) => dirfd.sync(),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(write_error(e)),
        }
        dirfd = dirfd.open_dir_nofollow(&seg).map_err(write_error)?;
    }
    Ok(full)
}

pub async fn mkdir(
    State(state): State<AppState>,
    Authed(_): Authed,
    JsonBody(body): JsonBody<SinglePath>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    let decoded = decode_path(&body.path)?;
    let state_dir = state.config.state_dir.clone();
    if body.recursive {
        let created = tokio::task::spawn_blocking(move || mkdir_all_safe(&decoded, &state_dir))
            .await
            .map_err(|_| ApiError::internal("폴더를 만들지 못했습니다."))??;
        return Ok((StatusCode::CREATED, Json(json!({"path": created.to_string_lossy()}))));
    }
    let dest = resolve_no_follow(&decoded).await?;
    check_not_state_dir(&dest, &state_dir)?;
    let created = tokio::task::spawn_blocking(move || -> Result<PathBuf, ApiError> {
        let parent = dest.parent().ok_or_else(|| ApiError::bad_request("bad_path", "경로가 올바르지 않습니다."))?;
        let name = dest.file_name().ok_or_else(|| ApiError::bad_request("bad_name", "이름이 올바르지 않습니다."))?;
        with_path_locks(vec![dest.clone()], || {
            let pfd = DirFd::open_verified(parent).map_err(write_error)?;
            check_not_state_dir(&dest, &state_dir)?;
            pfd.mkdir_at(name, 0o777).map_err(write_error)?;
            pfd.sync();
            Ok(dest.clone())
        })
    })
    .await
    .map_err(|_| ApiError::internal("폴더를 만들지 못했습니다."))??;
    Ok((StatusCode::CREATED, Json(json!({"path": created.to_string_lossy()}))))
}

pub async fn touch(
    State(state): State<AppState>,
    Authed(_): Authed,
    JsonBody(body): JsonBody<SinglePath>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    let decoded = decode_path(&body.path)?;
    let dest = resolve_no_follow(&decoded).await?;
    let state_dir = state.config.state_dir.clone();
    check_not_state_dir(&dest, &state_dir)?;
    let created = tokio::task::spawn_blocking(move || -> Result<PathBuf, ApiError> {
        let parent = dest.parent().ok_or_else(|| ApiError::bad_request("bad_path", "경로가 올바르지 않습니다."))?;
        let name = dest.file_name().ok_or_else(|| ApiError::bad_request("bad_name", "이름이 올바르지 않습니다."))?;
        with_path_locks(vec![dest.clone()], || {
            let pfd = DirFd::open_verified(parent).map_err(write_error)?;
            check_not_state_dir(&dest, &state_dir)?;
            let file = pfd.create_new_file(name, 0o666).map_err(write_error)?;
            file.sync_all().map_err(write_error)?;
            pfd.sync();
            Ok(dest.clone())
        })
    })
    .await
    .map_err(|_| ApiError::internal("파일을 만들지 못했습니다."))??;
    Ok((StatusCode::CREATED, Json(json!({"path": created.to_string_lossy()}))))
}

#[derive(Deserialize)]
pub struct RenameBody {
    pub path: String,
    pub new_name: String,
    #[serde(default)]
    pub overwrite: bool,
    pub expected_stamp: Option<String>,
}

/// Checks if `src_name` and `dst_name` fold to the same name (case-only or Korean NFC/NFD-only)
/// and refer to the same inode on a case-/normalization-insensitive filesystem where `dst_name`
/// is NOT a separate exact-byte directory entry.
pub fn is_same_entry_spelling_rename(
    pfd: &DirFd,
    src_name: &OsStr,
    dst_name: &OsStr,
    src_st: &libc::stat,
    dst_st: &libc::stat,
) -> bool {
    if src_name == dst_name || src_st.st_dev != dst_st.st_dev || src_st.st_ino != dst_st.st_ino {
        return false;
    }
    let src_fold = fold_korean_nfd(&src_name.to_string_lossy());
    let dst_fold = fold_korean_nfd(&dst_name.to_string_lossy());
    if src_fold != dst_fold {
        return false;
    }
    // Distinguish an insensitive FS alias from two distinct hard links to the same inode:
    // if `dst_name` appears verbatim in readdir, it is a distinct directory entry.
    match pfd.list_names() {
        Ok(names) => !names.iter().any(|n| n.as_os_str() == dst_name),
        Err(_) => false,
    }
}

pub async fn rename(
    State(state): State<AppState>,
    Authed(_): Authed,
    JsonBody(body): JsonBody<RenameBody>,
) -> Result<Json<Value>, ApiError> {
    let decoded = decode_path(&body.path)?;
    let src = resolve_no_follow(&decoded).await?;
    let homes = state.config.homes();
    let state_dir = state.config.state_dir.clone();
    check_not_protected_root(&src, &homes, &state_dir)?;
    let new_name = validate_name(&body.new_name)?;
    let parent = src
        .parent()
        .ok_or_else(|| ApiError::bad_request("bad_path", "경로가 올바르지 않습니다."))?
        .to_path_buf();
    let src_name = src
        .file_name()
        .ok_or_else(|| ApiError::bad_request("bad_path", "경로가 올바르지 않습니다."))?
        .to_os_string();
    let dest = parent.join(&new_name);
    check_not_state_dir(&dest, &state_dir)?;

    let expected_stamp = body.expected_stamp;
    // Undo (when expected_stamp is set) must never overwrite.
    let overwrite = if expected_stamp.is_some() { false } else { body.overwrite };

    let (old_path, new_path, stamp) = tokio::task::spawn_blocking(move || -> Result<(PathBuf, PathBuf, String), ApiError> {
        with_path_locks(vec![src.clone(), dest.clone()], || {
            let pfd = DirFd::open_verified(&parent).map_err(write_error)?;
            check_not_protected_root(&src, &homes, &state_dir)?;
            check_not_state_dir(&dest, &state_dir)?;

            let src_st = pfd.lstat_at(&src_name).map_err(io_error)?;
            if let Some(ref exp) = expected_stamp {
                if stat_stamp(&src_st) != *exp {
                    return Err(ApiError::conflict(
                        "changed",
                        "항목이 이후에 변경되어 되돌릴 수 없습니다.",
                    ));
                }
            }
            if src_name == new_name {
                return Ok((src, dest, stat_stamp(&src_st)));
            }

            let src_is_dir = (src_st.st_mode & libc::S_IFMT) == libc::S_IFDIR;
            if let Ok(dst_st) = pfd.lstat_at(&new_name) {
                if is_same_entry_spelling_rename(&pfd, &src_name, &new_name, &src_st, &dst_st) {
                    // Two-step rename so case-only / NFC-NFD-only renames take effect on insensitive FS.
                    let tmp = OsString::from(format!(".labdeck-ren-{}", random_tag()));
                    pfd.rename_at(&src_name, &pfd, &tmp, true).map_err(write_error)?;
                    if let Err(err) = pfd.rename_at(&tmp, &pfd, &new_name, true) {
                        let _ = pfd.rename_at(&tmp, &pfd, &src_name, false);
                        return Err(write_error(err));
                    }
                    pfd.sync();
                    let final_st = pfd.lstat_at(&new_name).map_err(io_error)?;
                    return Ok((src, dest, stat_stamp(&final_st)));
                }
                let dst_is_dir = (dst_st.st_mode & libc::S_IFMT) == libc::S_IFDIR;
                if !overwrite || src_is_dir != dst_is_dir {
                    return Err(ApiError::conflict_with(
                        "exists",
                        "같은 이름의 항목이 이미 있습니다.",
                        vec![new_name.to_string_lossy().into_owned()],
                    ));
                }
                if dst_is_dir && !pfd.is_dir_empty(&new_name).unwrap_or(false) {
                    return Err(ApiError::conflict("not_empty", "폴더가 비어 있지 않습니다."));
                }
            }

            pfd.rename_at(&src_name, &pfd, &new_name, !overwrite).map_err(|e| {
                if e.kind() == std::io::ErrorKind::AlreadyExists {
                    ApiError::conflict_with(
                        "exists",
                        "같은 이름의 항목이 이미 있습니다.",
                        vec![new_name.to_string_lossy().into_owned()],
                    )
                } else {
                    write_error(e)
                }
            })?;
            pfd.sync();
            let final_st = pfd.lstat_at(&new_name).map_err(io_error)?;
            Ok((src, dest, stat_stamp(&final_st)))
        })
    })
    .await
    .map_err(|_| ApiError::internal("이름을 바꾸지 못했습니다."))??;

    let mut payload = json!({
        "old_path": old_path.to_string_lossy(),
        "path": new_path.to_string_lossy(),
        "stamp": stamp,
    });
    if let Some(raw) = encode_raw_path(&new_path) {
        payload["raw"] = Value::String(raw);
    }
    Ok(Json(payload))
}

#[derive(Deserialize)]
pub struct TransferBody {
    pub items: Vec<String>,
    pub dest: String,
    #[serde(default)]
    pub overwrite: bool,
    pub expected_stamps: Option<Vec<String>>,
}

/// Copies data from `reader` to `writer`, preserving holes on sparse files using
/// `SEEK_DATA`/`SEEK_HOLE` when supported. Returns logical bytes covered.
fn copy_file_data_sparse(
    reader: &mut std::fs::File,
    writer: &mut std::fs::File,
    src_st: &libc::stat,
) -> std::io::Result<u64> {
    let total_size = src_st.st_size.max(0) as u64;
    if total_size == 0 {
        return Ok(0);
    }
    let is_sparse = (src_st.st_blocks.max(0) as u64).saturating_mul(512) < total_size;
    let mut buf = vec![0u8; COPY_CHUNK];

    if is_sparse {
        let rfd = reader.as_raw_fd();
        let mut offset: i64 = 0;
        let end = src_st.st_size;
        let mut used_sparse = false;

        while offset < end {
            let data_start = unsafe { libc::lseek(rfd, offset, libc::SEEK_DATA) };
            if data_start < 0 {
                let err = std::io::Error::last_os_error();
                if err.raw_os_error() == Some(libc::ENXIO) {
                    // Remaining tail is a hole.
                    break;
                }
                if !used_sparse {
                    // SEEK_DATA unsupported: fall back to standard linear copy from 0.
                    reader.seek(SeekFrom::Start(0))?;
                    writer.seek(SeekFrom::Start(0))?;
                    let copied = std::io::copy(reader, writer)?;
                    return Ok(copied);
                }
                return Err(err);
            }
            used_sparse = true;
            let hole_start = unsafe { libc::lseek(rfd, data_start, libc::SEEK_HOLE) };
            if hole_start < 0 {
                return Err(std::io::Error::last_os_error());
            }
            let extent_end = hole_start.min(end);
            reader.seek(SeekFrom::Start(data_start as u64))?;
            writer.seek(SeekFrom::Start(data_start as u64))?;
            let mut rem = (extent_end - data_start) as u64;
            while rem > 0 {
                let want = (rem as usize).min(buf.len());
                let n = reader.read(&mut buf[..want])?;
                if n == 0 {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::Interrupted,
                        "source file changed during copy",
                    ));
                }
                writer.write_all(&buf[..n])?;
                rem -= n as u64;
            }
            offset = extent_end;
        }
        writer.set_len(total_size)?;
        return Ok(total_size);
    }

    let mut copied = 0u64;
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        writer.write_all(&buf[..n])?;
        copied = copied.saturating_add(n as u64);
    }
    Ok(copied)
}

fn stat_changed(before: &libc::stat, after: &libc::stat) -> bool {
    before.st_dev != after.st_dev
        || before.st_ino != after.st_ino
        || before.st_size != after.st_size
        || before.st_mtime != after.st_mtime
        || before.st_mtime_nsec != after.st_mtime_nsec
}

/// Copies a regular file atomically from `(src_dir, src_name)` to `(dst_dir, dst_name)`.
/// Preserves permissions, nanosecond timestamps, sparse holes, and detects mid-copy modifications.
pub fn copy_file_atomic_dirfd(
    src_dir: &DirFd,
    src_name: &OsStr,
    dst_dir: &DirFd,
    dst_name: &OsStr,
    overwrite: bool,
    hardlinks: Option<&mut HashMap<(u64, u64), PathBuf>>,
    dst_full_path: Option<&Path>,
) -> Result<(), ApiError> {
    let (mut reader, before) = src_dir.open_regular_read(src_name).map_err(|e| {
        if e.kind() == std::io::ErrorKind::Unsupported {
            write_error(e)
        } else {
            io_error(e)
        }
    })?;

    // Preserve hard links within a directory copy when possible.
    if before.st_nlink > 1 {
        if let Some(hl_map) = hardlinks {
            let key = (before.st_dev, before.st_ino);
            if let Some(existing) = hl_map.get(&key) {
                if let Some(dst_full) = dst_full_path {
                    if !overwrite && std::fs::hard_link(existing, dst_full).is_ok() {
                        dst_dir.sync();
                        return Ok(());
                    }
                }
            } else if let Some(dst_full) = dst_full_path {
                hl_map.insert(key, dst_full.to_path_buf());
            }
        }
    }

    let tmp_name = OsString::from(format!(".labdeck-copy-{}.part", random_tag()));
    let copy_res = (|| -> Result<(), ApiError> {
        let mut writer = dst_dir.create_new_file(&tmp_name, 0o600).map_err(write_error)?;
        let copied = copy_file_data_sparse(&mut reader, &mut writer, &before).map_err(|e| {
            if e.kind() == std::io::ErrorKind::Interrupted {
                ApiError::conflict("changed", "복사 중에 원본 파일이 변경되어 작업을 중단했습니다.")
            } else {
                write_error(e)
            }
        })?;

        // Detect if the source file changed during copy (by fd AND by directory entry).
        let mut after_fd: libc::stat = unsafe { std::mem::zeroed() };
        if unsafe { libc::fstat(reader.as_raw_fd(), &mut after_fd) } != 0 {
            return Err(io_error(std::io::Error::last_os_error()));
        }
        let after_dir = src_dir.lstat_at(src_name).map_err(io_error)?;
        if copied != before.st_size.max(0) as u64
            || stat_changed(&before, &after_fd)
            || stat_changed(&before, &after_dir)
        {
            return Err(ApiError::conflict(
                "changed",
                "복사 중에 원본 파일이 변경되어 작업을 중단했습니다.",
            ));
        }

        // Preserve permissions and nanosecond timestamps on the open destination fd.
        if unsafe { libc::fchmod(writer.as_raw_fd(), (before.st_mode & 0o7777) as libc::mode_t) } != 0 {
            return Err(write_error(std::io::Error::last_os_error()));
        }
        let times = stat_times(&before);
        let _ = unsafe { libc::futimens(writer.as_raw_fd(), times.as_ptr()) };
        writer.sync_all().map_err(write_error)?;
        drop(writer);

        if overwrite {
            if let Ok(dst_st) = dst_dir.lstat_at(dst_name) {
                if (dst_st.st_mode & libc::S_IFMT) == libc::S_IFDIR {
                    return Err(ApiError::conflict("exists", "파일로 폴더를 덮어쓸 수 없습니다."));
                }
            }
        }
        dst_dir.rename_at(&tmp_name, dst_dir, dst_name, !overwrite).map_err(write_error)?;
        dst_dir.sync();
        Ok(())
    })();

    if copy_res.is_err() {
        let _ = dst_dir.unlink_at(&tmp_name, false);
    }
    copy_res
}

fn copy_symlink_atomic_dirfd(
    src_dir: &DirFd,
    src_name: &OsStr,
    src_st: &libc::stat,
    dst_dir: &DirFd,
    dst_name: &OsStr,
    overwrite: bool,
) -> Result<(), ApiError> {
    let target = src_dir.readlink_at(src_name).map_err(io_error)?;
    if overwrite {
        if let Ok(dst_st) = dst_dir.lstat_at(dst_name) {
            if (dst_st.st_mode & libc::S_IFMT) == libc::S_IFDIR {
                return Err(ApiError::conflict("exists", "심볼릭 링크로 폴더를 덮어쓸 수 없습니다."));
            }
        }
        let tmp = OsString::from(format!(".labdeck-link-{}.part", random_tag()));
        dst_dir.symlink_at(&target, &tmp).map_err(write_error)?;
        let [atime, mtime] = stat_times(src_st);
        let _ = dst_dir.utimens_nofollow(&tmp, atime, mtime);
        if let Err(err) = dst_dir.rename_at(&tmp, dst_dir, dst_name, false) {
            let _ = dst_dir.unlink_at(&tmp, false);
            return Err(write_error(err));
        }
        dst_dir.sync();
        Ok(())
    } else {
        dst_dir.symlink_at(&target, dst_name).map_err(write_error)?;
        let [atime, mtime] = stat_times(src_st);
        let _ = dst_dir.utimens_nofollow(dst_name, atime, mtime);
        dst_dir.sync();
        Ok(())
    }
}

fn copy_dir_contents(
    src_dir: &DirFd,
    dst_dir: &DirFd,
    dst_dir_path: &Path,
    hardlinks: &mut HashMap<(u64, u64), PathBuf>,
) -> Result<(), ApiError> {
    let names = src_dir.list_names().map_err(io_error)?;
    for name in names {
        let st = src_dir.lstat_at(&name).map_err(io_error)?;
        let ftype = st.st_mode & libc::S_IFMT;
        let child_dst_path = dst_dir_path.join(&name);
        if ftype == libc::S_IFLNK {
            copy_symlink_atomic_dirfd(src_dir, &name, &st, dst_dir, &name, false)?;
        } else if ftype == libc::S_IFDIR {
            dst_dir.mkdir_at(&name, 0o700).map_err(write_error)?;
            let sub_src = src_dir.open_dir_nofollow(&name).map_err(io_error)?;
            let sub_dst = dst_dir.open_dir_nofollow(&name).map_err(write_error)?;
            copy_dir_contents(&sub_src, &sub_dst, &child_dst_path, hardlinks)?;
            sub_dst.sync();
            drop(sub_dst);
            let _ = dst_dir.chmod_nofollow(&name, st.st_mode & 0o7777);
            let [atime, mtime] = stat_times(&st);
            let _ = dst_dir.utimens_nofollow(&name, atime, mtime);
        } else if ftype == libc::S_IFREG {
            copy_file_atomic_dirfd(
                src_dir,
                &name,
                dst_dir,
                &name,
                false,
                Some(hardlinks),
                Some(&child_dst_path),
            )?;
        } else {
            // Never silently skip FIFOs, sockets, or device nodes (which would be lost on cross-FS move!).
            return Err(ApiError::bad_request(
                "unsupported",
                "특수 파일(FIFO, 소켓, 장치 파일)이 포함되어 있어 이 작업을 진행할 수 없습니다.",
            ));
        }
    }
    Ok(())
}

/// Recursively copies `src` to `dest` without following symlinks, using pinned `DirFd`.
/// Never silently replaces a non-empty directory or replaces a folder with a file (or vice versa).
pub fn copy_recursive_dirfd(
    src_parent: &DirFd,
    src_name: &OsStr,
    dst_parent: &DirFd,
    dst_parent_path: &Path,
    dst_name: &OsStr,
    overwrite: bool,
) -> Result<(), ApiError> {
    let st = src_parent.lstat_at(src_name).map_err(io_error)?;
    let ftype = st.st_mode & libc::S_IFMT;
    if ftype == libc::S_IFLNK {
        return copy_symlink_atomic_dirfd(src_parent, src_name, &st, dst_parent, dst_name, overwrite);
    }
    if ftype == libc::S_IFREG {
        return copy_file_atomic_dirfd(src_parent, src_name, dst_parent, dst_name, overwrite, None, None);
    }
    if ftype != libc::S_IFDIR {
        return Err(ApiError::bad_request(
            "unsupported",
            "특수 파일(FIFO, 소켓, 장치 파일)은 복사하거나 이동할 수 없습니다.",
        ));
    }

    // Check existing destination BEFORE doing expensive copy work.
    if let Ok(dst_st) = dst_parent.lstat_at(dst_name) {
        let dst_is_dir = (dst_st.st_mode & libc::S_IFMT) == libc::S_IFDIR;
        if !overwrite || !dst_is_dir {
            return Err(ApiError::conflict("exists", "같은 이름의 항목이 이미 있습니다."));
        }
        if !dst_parent.is_dir_empty(dst_name).unwrap_or(false) {
            return Err(ApiError::conflict("not_empty", "비어 있지 않은 폴더는 덮어쓸 수 없습니다."));
        }
    }

    // Copy into a temporary sibling directory first so partial failures never corrupt `dest`.
    let tmp_name = OsString::from(format!(".labdeck-dir-{}.part", random_tag()));
    let tmp_path = dst_parent_path.join(&tmp_name);
    dst_parent.mkdir_at(&tmp_name, 0o700).map_err(write_error)?;

    let res = (|| -> Result<(), ApiError> {
        let src_sub = src_parent.open_dir_nofollow(src_name).map_err(io_error)?;
        let tmp_sub = dst_parent.open_dir_nofollow(&tmp_name).map_err(write_error)?;
        let mut hardlinks = HashMap::new();
        copy_dir_contents(&src_sub, &tmp_sub, &tmp_path, &mut hardlinks)?;
        tmp_sub.sync();
        drop(tmp_sub);
        let _ = dst_parent.chmod_nofollow(&tmp_name, st.st_mode & 0o7777);
        let [atime, mtime] = stat_times(&st);
        let _ = dst_parent.utimens_nofollow(&tmp_name, atime, mtime);

        if let Ok(dst_st) = dst_parent.lstat_at(dst_name) {
            let dst_is_dir = (dst_st.st_mode & libc::S_IFMT) == libc::S_IFDIR;
            if !overwrite || !dst_is_dir {
                return Err(ApiError::conflict("exists", "같은 이름의 항목이 이미 있습니다."));
            }
            if !dst_parent.is_dir_empty(dst_name).unwrap_or(false) {
                return Err(ApiError::conflict("not_empty", "비어 있지 않은 폴더는 덮어쓸 수 없습니다."));
            }
            // Empty directory replacement: rename atomically (Linux rename replaces an empty dir).
            dst_parent.rename_at(&tmp_name, dst_parent, dst_name, false).map_err(write_error)?;
        } else {
            dst_parent.rename_at(&tmp_name, dst_parent, dst_name, true).map_err(write_error)?;
        }
        dst_parent.sync();
        Ok(())
    })();

    if res.is_err() {
        let _ = dst_parent.remove_tree_at(&tmp_name, true);
    }
    res
}

/// Moves `src` to `dest` without following symlinks, using pinned `DirFd`.
/// Across filesystems (`EXDEV`), completes and fsyncs the full copy (preserving times, perms,
/// hard links, sparseness, rejecting special files and mid-copy edits) BEFORE removing `src`.
pub fn move_entry_blocking(src: &Path, dest: &Path, overwrite: bool) -> Result<String, ApiError> {
    let src_parent_path = src
        .parent()
        .ok_or_else(|| ApiError::bad_request("bad_path", "경로가 올바르지 않습니다."))?;
    let src_name = src
        .file_name()
        .ok_or_else(|| ApiError::bad_request("bad_path", "경로가 올바르지 않습니다."))?;
    let dst_parent_path = dest
        .parent()
        .ok_or_else(|| ApiError::bad_request("bad_path", "경로가 올바르지 않습니다."))?;
    let dst_name = dest
        .file_name()
        .ok_or_else(|| ApiError::bad_request("bad_path", "경로가 올바르지 않습니다."))?;

    let src_parent = DirFd::open_verified(src_parent_path).map_err(write_error)?;
    let dst_parent = DirFd::open_verified(dst_parent_path).map_err(write_error)?;

    let src_st = src_parent.lstat_at(src_name).map_err(io_error)?;
    let src_is_dir = (src_st.st_mode & libc::S_IFMT) == libc::S_IFDIR;
    if let Ok(dst_st) = dst_parent.lstat_at(dst_name) {
        let dst_is_dir = (dst_st.st_mode & libc::S_IFMT) == libc::S_IFDIR;
        if !overwrite || src_is_dir != dst_is_dir {
            return Err(ApiError::conflict_with(
                "exists",
                "같은 이름의 항목이 이미 있습니다.",
                vec![dst_name.to_string_lossy().into_owned()],
            ));
        }
        if dst_is_dir && !dst_parent.is_dir_empty(dst_name).unwrap_or(false) {
            return Err(ApiError::conflict("not_empty", "비어 있지 않은 폴더는 덮어쓸 수 없습니다."));
        }
    }

    match src_parent.rename_at(src_name, &dst_parent, dst_name, !overwrite) {
        Ok(()) => {
            dst_parent.sync();
            src_parent.sync();
            let final_st = dst_parent.lstat_at(dst_name).map_err(io_error)?;
            Ok(stat_stamp(&final_st))
        }
        Err(err) if err.raw_os_error() == Some(libc::EXDEV) => {
            if src_is_dir {
                check_nothing_mounted_below(src)?;
            }
            copy_recursive_dirfd(&src_parent, src_name, &dst_parent, dst_parent_path, dst_name, overwrite)?;
            // Confirm source identity didn't swap before removing it.
            let after_src = src_parent.lstat_at(src_name).map_err(io_error)?;
            if after_src.st_dev != src_st.st_dev || after_src.st_ino != src_st.st_ino {
                return Err(ApiError::conflict("changed", "이동 중에 원본이 변경되었습니다."));
            }
            let all_gone = src_parent.remove_copied_at(src_name, &dst_parent, dst_name).map_err(write_error)?;
            src_parent.sync();
            if !all_gone {
                return Err(ApiError::conflict(
                    "left_behind",
                    "옮기는 동안 원래 폴더에 새로 생기거나 바뀐 파일이 있어 그 파일은 원래 자리에 남겨 두었습니다. 나머지는 모두 옮겼습니다.",
                ));
            }
            let final_st = dst_parent.lstat_at(dst_name).map_err(io_error)?;
            Ok(stat_stamp(&final_st))
        }
        Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => Err(ApiError::conflict_with(
            "exists",
            "같은 이름의 항목이 이미 있습니다.",
            vec![dst_name.to_string_lossy().into_owned()],
        )),
        Err(err) => Err(write_error(err)),
    }
}

/// Two items of one name from different folders would end as one file, the last of them.
fn check_not_twice<'a>(mut taken: impl Iterator<Item = &'a PathBuf>, target: &Path) -> Result<(), ApiError> {
    if taken.any(|other| other == target) {
        return Err(ApiError::conflict("same_name", "이름이 같은 항목이 둘 이상 있습니다. 하나씩 옮기거나 복사해 주세요."));
    }
    Ok(())
}

pub async fn move_items(
    State(state): State<AppState>,
    Authed(_): Authed,
    JsonBody(body): JsonBody<TransferBody>,
) -> Result<Json<Value>, ApiError> {
    if body.items.is_empty() {
        return Err(ApiError::bad_request("empty", "옮길 항목을 선택해 주세요."));
    }
    if let Some(ref stamps) = body.expected_stamps {
        if stamps.len() != body.items.len() {
            return Err(ApiError::bad_request("bad_request", "요청 형식이 올바르지 않습니다."));
        }
    }
    let dest_dir = resolve_existing(&decode_path(&body.dest)?).await?;
    if !tokio::fs::metadata(&dest_dir).await.map_err(io_error)?.is_dir() {
        return Err(ApiError::bad_request("not_a_folder", "대상 경로가 폴더가 아닙니다."));
    }
    let homes = state.config.homes();
    let state_dir = state.config.state_dir.clone();
    check_outside_state_dir(&dest_dir, &state_dir)?;

    let mut pairs: Vec<(PathBuf, PathBuf, Option<String>)> = Vec::with_capacity(body.items.len());
    let mut conflicts: Vec<String> = Vec::new();
    let overwrite = if body.expected_stamps.is_some() { false } else { body.overwrite };

    for (idx, raw) in body.items.iter().enumerate() {
        let src = resolve_no_follow(&decode_path(raw)?).await?;
        check_not_protected_root(&src, &homes, &state_dir)?;
        check_not_into_self(&src, &dest_dir)?;
        let name = src.file_name().ok_or_else(|| ApiError::bad_request("bad_path", "경로가 올바르지 않습니다."))?;
        let target = dest_dir.join(name);
        check_not_state_dir(&target, &state_dir)?;
        if src == target {
            continue;
        }
        check_not_twice(pairs.iter().map(|(_, taken, _)| taken), &target)?;
        if !overwrite && tokio::fs::symlink_metadata(&target).await.is_ok() {
            conflicts.push(name.to_string_lossy().into_owned());
        }
        let exp = body.expected_stamps.as_ref().and_then(|v| v.get(idx).cloned());
        pairs.push((src, target, exp));
    }

    if !conflicts.is_empty() {
        return Err(ApiError::conflict_with(
            "exists",
            "대상 폴더에 같은 이름의 항목이 이미 있습니다.",
            conflicts,
        ));
    }

    let moved = tokio::task::spawn_blocking(move || -> Result<Vec<Value>, ApiError> {
        let mut lock_paths = Vec::with_capacity(pairs.len() * 2);
        for (src, target, _) in &pairs {
            lock_paths.push(src.clone());
            lock_paths.push(target.clone());
        }
        with_path_locks(lock_paths, || {
            // Pre-check all expected_stamps atomically under lock before moving anything.
            for (src, _, exp) in &pairs {
                if let Some(exp_stamp) = exp {
                    let parent = src.parent().ok_or_else(|| ApiError::bad_request("bad_path", "경로가 올바르지 않습니다."))?;
                    let name = src.file_name().ok_or_else(|| ApiError::bad_request("bad_path", "경로가 올바르지 않습니다."))?;
                    let pfd = DirFd::open_verified(parent).map_err(write_error)?;
                    let st = pfd.lstat_at(name).map_err(io_error)?;
                    if stat_stamp(&st) != *exp_stamp {
                        return Err(ApiError::conflict(
                            "changed",
                            "항목이 이후에 변경되어 되돌릴 수 없습니다.",
                        ));
                    }
                }
            }
            let mut out = Vec::with_capacity(pairs.len());
            for (src, target, _) in pairs {
                let stamp = move_entry_blocking(&src, &target, overwrite)?;
                let mut item = json!({
                    "from": src.to_string_lossy(),
                    "to": target.to_string_lossy(),
                    "stamp": stamp,
                });
                if let Some(raw) = encode_raw_path(&target) {
                    item["to_raw"] = Value::String(raw);
                }
                if let Some(raw) = encode_raw_path(&src) {
                    item["from_raw"] = Value::String(raw);
                }
                out.push(item);
            }
            Ok(out)
        })
    })
    .await
    .map_err(|_| ApiError::internal("옮기기 작업을 완료하지 못했습니다."))??;

    Ok(Json(json!({"moved": moved})))
}

pub async fn copy_items(
    State(state): State<AppState>,
    Authed(_): Authed,
    JsonBody(body): JsonBody<TransferBody>,
) -> Result<Json<Value>, ApiError> {
    if body.items.is_empty() {
        return Err(ApiError::bad_request("empty", "복사할 항목을 선택해 주세요."));
    }
    let dest_dir = resolve_existing(&decode_path(&body.dest)?).await?;
    if !tokio::fs::metadata(&dest_dir).await.map_err(io_error)?.is_dir() {
        return Err(ApiError::bad_request("not_a_folder", "대상 경로가 폴더가 아닙니다."));
    }
    check_outside_state_dir(&dest_dir, &state.config.state_dir)?;

    let mut pairs: Vec<(PathBuf, PathBuf)> = Vec::with_capacity(body.items.len());
    let mut conflicts: Vec<String> = Vec::new();
    for raw in &body.items {
        let src = resolve_no_follow(&decode_path(raw)?).await?;
        check_not_into_self(&src, &dest_dir)?;
        let name = src.file_name().ok_or_else(|| ApiError::bad_request("bad_path", "경로가 올바르지 않습니다."))?;
        let target = if src.parent() == Some(dest_dir.as_path()) && !body.overwrite {
            unique_copy_path(&dest_dir, name, std::fs::symlink_metadata(&src).map(|m| m.is_dir()).unwrap_or(false))
        } else {
            dest_dir.join(name)
        };
        check_not_state_dir(&target, &state.config.state_dir)?;
        check_not_twice(pairs.iter().map(|(_, taken)| taken), &target)?;
        if !body.overwrite && tokio::fs::symlink_metadata(&target).await.is_ok() {
            conflicts.push(name.to_string_lossy().into_owned());
        }
        pairs.push((src, target));
    }

    if !conflicts.is_empty() {
        return Err(ApiError::conflict_with(
            "exists",
            "대상 폴더에 같은 이름의 항목이 이미 있습니다.",
            conflicts,
        ));
    }

    let overwrite = body.overwrite;
    let copied = tokio::task::spawn_blocking(move || -> Result<Vec<Value>, ApiError> {
        let mut lock_paths = Vec::with_capacity(pairs.len() * 2);
        for (src, target) in &pairs {
            lock_paths.push(src.clone());
            lock_paths.push(target.clone());
        }
        with_path_locks(lock_paths, || {
            let mut out = Vec::with_capacity(pairs.len());
            for (src, target) in pairs {
                let src_parent_path = src.parent().ok_or_else(|| ApiError::bad_request("bad_path", "경로가 올바르지 않습니다."))?;
                let src_name = src.file_name().ok_or_else(|| ApiError::bad_request("bad_path", "경로가 올바르지 않습니다."))?;
                let dst_parent_path = target.parent().ok_or_else(|| ApiError::bad_request("bad_path", "경로가 올바르지 않습니다."))?;
                let dst_name = target.file_name().ok_or_else(|| ApiError::bad_request("bad_path", "경로가 올바르지 않습니다."))?;
                let src_parent = DirFd::open_verified(src_parent_path).map_err(write_error)?;
                let dst_parent = DirFd::open_verified(dst_parent_path).map_err(write_error)?;
                copy_recursive_dirfd(&src_parent, src_name, &dst_parent, dst_parent_path, dst_name, overwrite)?;
                out.push(json!({"from": src.to_string_lossy(), "to": target.to_string_lossy()}));
            }
            Ok(out)
        })
    })
    .await
    .map_err(|_| ApiError::internal("복사 작업을 완료하지 못했습니다."))??;

    Ok(Json(json!({"copied": copied})))
}

#[derive(Deserialize)]
pub struct ItemsBody {
    pub items: Vec<String>,
}

fn split_stem_ext(name: &OsStr, is_dir: bool) -> (Vec<u8>, Vec<u8>) {
    let bytes = name.as_bytes();
    if is_dir {
        return (bytes.to_vec(), Vec::new());
    }
    if let Some(dot) = bytes.iter().rposition(|&b| b == b'.') {
        if dot > 0 {
            return (bytes[..dot].to_vec(), bytes[dot..].to_vec());
        }
    }
    (bytes.to_vec(), Vec::new())
}

pub fn unique_copy_path(folder: &Path, name: &OsStr, is_dir: bool) -> PathBuf {
    let (mut stem, mut ext) = split_stem_ext(name, is_dir);
    if ext.len() > 100 {
        stem.append(&mut ext);
    }
    for n in 1..10_000usize {
        let mark = if n == 1 { " copy".to_string() } else { format!(" copy {n}") };
        let mut candidate = stem.clone();
        // A name holds 255 bytes: a long one gives up its last letters, whole ones.
        while candidate.len() + mark.len() + ext.len() > 255 {
            while candidate.pop().is_some_and(|b| b & 0xC0 == 0x80) {}
        }
        candidate.extend_from_slice(mark.as_bytes());
        candidate.extend_from_slice(&ext);
        let path = folder.join(OsString::from_vec(candidate));
        if std::fs::symlink_metadata(&path).is_err() {
            return path;
        }
    }
    folder.join(format!("copy-{}", random_tag()))
}

pub async fn duplicate(
    State(state): State<AppState>,
    Authed(_): Authed,
    JsonBody(body): JsonBody<ItemsBody>,
) -> Result<Json<Value>, ApiError> {
    if body.items.is_empty() {
        return Err(ApiError::bad_request("empty", "복제할 항목을 선택해 주세요."));
    }
    let mut srcs = Vec::with_capacity(body.items.len());
    for raw in &body.items {
        let src = resolve_no_follow(&decode_path(raw)?).await?;
        check_not_state_dir(&src, &state.config.state_dir)?;
        let parent = src.parent().ok_or_else(|| ApiError::bad_request("bad_path", "경로가 올바르지 않습니다."))?;
        check_outside_state_dir(parent, &state.config.state_dir)?;
        srcs.push(src);
    }

    let copied = tokio::task::spawn_blocking(move || -> Result<Vec<Value>, ApiError> {
        let mut out = Vec::with_capacity(srcs.len());
        for src in srcs {
            let parent = src.parent().ok_or_else(|| ApiError::bad_request("bad_path", "경로가 올바르지 않습니다."))?;
            let name = src.file_name().ok_or_else(|| ApiError::bad_request("bad_path", "경로가 올바르지 않습니다."))?;
            let pfd = DirFd::open_verified(parent).map_err(write_error)?;
            let st = pfd.lstat_at(name).map_err(io_error)?;
            let is_dir = (st.st_mode & libc::S_IFMT) == libc::S_IFDIR;
            let target = unique_copy_path(parent, name, is_dir);
            let dst_name = target.file_name().ok_or_else(|| ApiError::bad_request("bad_path", "경로가 올바르지 않습니다."))?;
            copy_recursive_dirfd(&pfd, name, &pfd, parent, dst_name, false)?;
            out.push(json!({"from": src.to_string_lossy(), "to": target.to_string_lossy()}));
        }
        Ok(out)
    })
    .await
    .map_err(|_| ApiError::internal("복제 작업을 완료하지 못했습니다."))??;

    Ok(Json(json!({"copied": copied})))
}

#[derive(Deserialize)]
pub struct ChmodBody {
    pub path: String,
    pub mode: u32,
}

pub async fn chmod(
    State(state): State<AppState>,
    Authed(_): Authed,
    JsonBody(body): JsonBody<ChmodBody>,
) -> Result<Json<Value>, ApiError> {
    let decoded = decode_path(&body.path)?;
    let path = resolve_no_follow(&decoded).await?;
    let state_dir = state.config.state_dir.clone();
    check_not_state_dir(&path, &state_dir)?;
    let mode = body.mode & 0o7777;
    let out_path = tokio::task::spawn_blocking(move || -> Result<PathBuf, ApiError> {
        let parent = path.parent().ok_or_else(|| ApiError::bad_request("bad_path", "경로가 올바르지 않습니다."))?;
        let name = path.file_name().ok_or_else(|| ApiError::bad_request("bad_name", "이름이 올바르지 않습니다."))?;
        with_path_locks(vec![path.clone()], || {
            let pfd = DirFd::open_verified(parent).map_err(write_error)?;
            check_not_state_dir(&path, &state_dir)?;
            let st = pfd.lstat_at(name).map_err(io_error)?;
            if (st.st_mode & libc::S_IFMT) == libc::S_IFLNK {
                return Err(ApiError::bad_request("symlink", "심볼릭 링크의 권한은 바꿀 수 없습니다."));
            }
            pfd.chmod_nofollow(name, mode).map_err(|e| {
                if e.raw_os_error() == Some(libc::ELOOP) {
                    ApiError::bad_request("symlink", "심볼릭 링크의 권한은 바꿀 수 없습니다.")
                } else {
                    write_error(e)
                }
            })?;
            Ok(path.clone())
        })
    })
    .await
    .map_err(|_| ApiError::internal("권한을 바꾸지 못했습니다."))??;

    Ok(Json(json!({"path": out_path.to_string_lossy(), "mode": mode})))
}

#[derive(Deserialize)]
pub struct PermanentDeleteBody {
    pub items: Vec<String>,
    #[serde(default)]
    pub confirm: bool,
}

pub async fn delete_permanent(
    State(state): State<AppState>,
    Authed(_): Authed,
    JsonBody(body): JsonBody<PermanentDeleteBody>,
) -> Result<Json<Value>, ApiError> {
    if !body.confirm {
        return Err(ApiError::bad_request("confirm_required", "영구 삭제하려면 확인이 필요합니다."));
    }
    if body.items.is_empty() {
        return Err(ApiError::bad_request("empty", "삭제할 항목을 선택해 주세요."));
    }
    let homes = state.config.homes();
    let state_dir = state.config.state_dir.clone();
    let mut targets = Vec::with_capacity(body.items.len());
    for raw in &body.items {
        let decoded = decode_path(raw)?;
        let target = resolve_deletable(decoded, &homes, &state_dir).await?;
        targets.push(target);
    }

    let deleted = tokio::task::spawn_blocking(move || -> Result<Vec<String>, ApiError> {
        let mut out = Vec::with_capacity(targets.len());
        for target in targets {
            with_path_locks(vec![target.clone()], || {
                check_not_protected_root(&target, &homes, &state_dir)?;
                let parent = target.parent().ok_or_else(|| ApiError::bad_request("bad_path", "경로가 올바르지 않습니다."))?;
                let name = target.file_name().ok_or_else(|| ApiError::bad_request("bad_name", "이름이 올바르지 않습니다."))?;
                let pfd = DirFd::open_verified(parent).map_err(write_error)?;
                let st = pfd.lstat_at(name).map_err(io_error)?;
                if (st.st_mode & libc::S_IFMT) == libc::S_IFDIR {
                    check_nothing_mounted_below(&target)?;
                    pfd.remove_tree_at(name, false).map_err(write_error)?;
                } else {
                    pfd.unlink_at(name, false).map_err(write_error)?;
                }
                pfd.sync();
                out.push(target.to_string_lossy().into_owned());
                Ok::<(), ApiError>(())
            })?;
        }
        Ok(out)
    })
    .await
    .map_err(|_| ApiError::internal("삭제하지 못했습니다."))??;

    Ok(Json(json!({"deleted": deleted})))
}

// Keep unused imports clean if needed.
#[allow(dead_code)]
fn _unused_marker(_: &Component<'_>, _: &Path) {
    let _ = canonicalize_loose;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cross_fs_move_aborts_and_keeps_source_if_file_changes_mid_copy() {
        let src_dir = tempfile::tempdir_in("/tmp").unwrap();
        let dst_dir = tempfile::tempdir_in("/dev/shm").unwrap();
        let src_file = src_dir.path().join("growing.bin");
        // Write 16 MiB so the cross-FS copy takes a few ms, allowing a concurrent writer to modify it.
        std::fs::write(&src_file, vec![0x11u8; 16 * 1024 * 1024]).unwrap();

        let writer_path = src_file.clone();
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stop_w = stop.clone();
        let writer = std::thread::spawn(move || {
            let mut n = 0u8;
            while !stop_w.load(std::sync::atomic::Ordering::Relaxed) {
                n = n.wrapping_add(1);
                if let Ok(mut f) = std::fs::OpenOptions::new().write(true).open(&writer_path) {
                    let _ = f.seek(SeekFrom::Start(0));
                    let _ = f.write_all(&[n; 64]);
                    let _ = f.flush();
                }
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        });

        let mut caught_change = false;
        for i in 0..20 {
            let dest_file = dst_dir.path().join(format!("out_{i}.bin"));
            match move_entry_blocking(&src_file, &dest_file, false) {
                Err(e) if e.code == "changed" => {
                    caught_change = true;
                    // Source MUST still exist intact and destination MUST NOT exist!
                    assert!(src_file.exists(), "source was deleted despite mid-copy change!");
                    assert!(!dest_file.exists(), "partial destination left behind!");
                    break;
                }
                Ok(_) => {
                    // Move happened between ticks before writer touched it; recreate and retry.
                    std::fs::write(&src_file, vec![0x11u8; 16 * 1024 * 1024]).unwrap();
                }
                Err(e) => panic!("unexpected error: {e:?}"),
            }
        }
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        let _ = writer.join();
        assert!(caught_change, "expected mid-copy modification to be detected");
    }
}
