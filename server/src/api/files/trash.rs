//! FreeDesktop.org Trash specification support (home trash, mount trash, restore, empty)
//! with strict symlink-free DirFd checks and hostile `.trashinfo` path rejection.

use std::ffi::{OsStr, OsString};
use std::io::{Read, Write};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};
use std::time::UNIX_EPOCH;

use axum::extract::State;
use axum::http::StatusCode;
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::app::AppState;
use crate::auth::Authed;
use crate::error::{ApiError, Body as JsonBody};

use super::ops::{mkdir_all_safe, move_entry_blocking};
use super::safety::{
    canonicalize_loose, check_not_protected_root, check_not_state_dir, resolve_deletable, check_outside_state_dir, check_nothing_mounted_below, decode_path, io_error, is_mount_point,
    random_tag, stat_stamp, with_path_locks, write_error, DirFd,
};

pub fn home_trash_dir(home: &Path) -> PathBuf {
    home.join(".local/share/Trash")
}

fn current_uid() -> u32 {
    unsafe { libc::getuid() }
}

/// Opens a directory chain under an already-canonical `base` without following ANY symlinks.
/// When `create` is true, creates missing segments with `0o700`.
/// Rejects symlinks (`ELOOP`) and verifies the final directory is owned by `expected_uid`.
fn open_nofollow_chain(
    base: &Path,
    segments: &[&OsStr],
    expected_uid: u32,
    create: bool,
) -> Result<DirFd, ApiError> {
    let mut cur = DirFd::open_verified(base).map_err(write_error)?;
    for &seg in segments {
        match cur.open_dir_nofollow(seg) {
            Ok(next) => cur = next,
            Err(err) if create && err.kind() == std::io::ErrorKind::NotFound => {
                cur.mkdir_at(seg, 0o700).map_err(write_error)?;
                cur.sync();
                cur = cur.open_dir_nofollow(seg).map_err(write_error)?;
            }
            Err(err) if err.raw_os_error() == Some(libc::ELOOP) || err.raw_os_error() == Some(libc::ENOTDIR) => {
                return Err(ApiError::new(
                    StatusCode::FORBIDDEN,
                    "bad_trash",
                    "휴지통 경로에 심볼릭 링크가 있어 작업을 중단했습니다.",
                ));
            }
            Err(err) => return Err(write_error(err)),
        }
    }
    let st = cur.fstat().map_err(io_error)?;
    if st.st_uid != expected_uid {
        return Err(ApiError::new(
            StatusCode::FORBIDDEN,
            "bad_trash",
            "휴지통 소유자가 일치하지 않습니다.",
        ));
    }
    Ok(cur)
}

/// Opens verified `(trash_fd, files_fd, info_fd)` for a trash directory, refusing if
/// the trash directory or its `files`/`info` subdirectories are symlinks or owned by another user.
fn open_verified_trash_layout(
    base: &Path,
    rel_segments: &[&OsStr],
    expected_uid: u32,
    create: bool,
) -> Result<(DirFd, DirFd, DirFd), ApiError> {
    let trash_fd = open_nofollow_chain(base, rel_segments, expected_uid, create)?;
    let open_sub = |sub: &str| -> Result<DirFd, ApiError> {
        let seg = OsStr::new(sub);
        let fd = match trash_fd.open_dir_nofollow(seg) {
            Ok(d) => d,
            Err(err) if create && err.kind() == std::io::ErrorKind::NotFound => {
                trash_fd.mkdir_at(seg, 0o700).map_err(write_error)?;
                trash_fd.sync();
                trash_fd.open_dir_nofollow(seg).map_err(write_error)?
            }
            Err(err) if err.raw_os_error() == Some(libc::ELOOP) || err.raw_os_error() == Some(libc::ENOTDIR) => {
                return Err(ApiError::new(
                    StatusCode::FORBIDDEN,
                    "bad_trash",
                    "휴지통 하위 폴더가 심볼릭 링크여서 작업을 중단했습니다.",
                ));
            }
            Err(err) => return Err(write_error(err)),
        };
        let st = fd.fstat().map_err(io_error)?;
        if st.st_uid != expected_uid {
            return Err(ApiError::new(
                StatusCode::FORBIDDEN,
                "bad_trash",
                "휴지통 소유자가 일치하지 않습니다.",
            ));
        }
        Ok(fd)
    };
    let files_fd = open_sub("files")?;
    let info_fd = open_sub("info")?;
    Ok((trash_fd, files_fd, info_fd))
}

fn open_home_trash(canon_home: &Path, create: bool) -> Result<(DirFd, DirFd, DirFd), ApiError> {
    open_verified_trash_layout(
        canon_home,
        &[OsStr::new(".local"), OsStr::new("share"), OsStr::new("Trash")],
        current_uid(),
        create,
    )
}

/// Finds the mount root (topdir) for `path` by walking up until `st_dev` changes.
fn find_mount_root(path: &Path) -> Option<PathBuf> {
    let dev = std::fs::symlink_metadata(path).ok()?.dev();
    let mut cur = path.to_path_buf();
    while let Some(parent) = cur.parent() {
        if parent == cur {
            break;
        }
        match std::fs::symlink_metadata(parent) {
            Ok(pmeta) if pmeta.dev() == dev => cur = parent.to_path_buf(),
            _ => break,
        }
    }
    Some(cur)
}

/// A trash folder, the disk its paths are relative to when it is not the home's, and its
/// `files` and `info`.
type Opened = (PathBuf, Option<PathBuf>, DirFd, DirFd);

/// Resolves the appropriate verified trash directory for `target` per the FreeDesktop.org Trash spec.
/// Returns `(trash_dir, relative_base, files_fd, info_fd)`.
fn trash_for(target: &Path, canon_home: &Path) -> Result<Opened, ApiError> {
    let uid = current_uid();
    let home_trash = home_trash_dir(canon_home);
    let (home_trash_fd, home_files_fd, home_info_fd) = open_home_trash(canon_home, true)?;

    let target_dev = std::fs::symlink_metadata(target).map_err(io_error)?.dev();
    let home_dev = home_trash_fd.fstat().map_err(io_error)?.st_dev;
    if target_dev == home_dev {
        return Ok((home_trash, None, home_files_fd, home_info_fd));
    }

    let topdir = find_mount_root(target).unwrap_or_else(|| PathBuf::from("/"));
    let canon_top = std::fs::canonicalize(&topdir).unwrap_or(topdir);

    // 1) Try $topdir/.Trash/$uid if $topdir/.Trash exists, is not a symlink, and has the sticky bit.
    let shared_trash = canon_top.join(".Trash");
    if let Ok(meta) = std::fs::symlink_metadata(&shared_trash) {
        if !meta.file_type().is_symlink() && meta.is_dir() && (meta.mode() & 0o1000 != 0) {
            let uid_s = uid.to_string();
            if let Ok((_, ffd, ifd)) = open_verified_trash_layout(
                &canon_top,
                &[OsStr::new(".Trash"), OsStr::new(&uid_s)],
                uid,
                true,
            ) {
                return Ok((shared_trash.join(&uid_s), Some(canon_top), ffd, ifd));
            }
        }
    }

    // 2) Try $topdir/.Trash-$uid
    let user_seg = format!(".Trash-{uid}");
    if let Ok((_, ffd, ifd)) = open_verified_trash_layout(&canon_top, &[OsStr::new(&user_seg)], uid, true) {
        return Ok((canon_top.join(&user_seg), Some(canon_top), ffd, ifd));
    }

    Err(ApiError::new(
        StatusCode::UNPROCESSABLE_ENTITY,
        "trash_unavailable",
        "이 파일 시스템에는 휴지통을 만들 수 없습니다. 영구 삭제하시겠습니까?",
    ))
}

/// Validates a client-supplied `trash_dir` for restore: must be either `home_trash` or a
/// legitimate mount-local trash (`$topdir/.Trash/$uid` or `$topdir/.Trash-$uid`).
fn open_validated_trash_for_restore(
    given: Option<&str>,
    canon_home: &Path,
) -> Result<Opened, ApiError> {
    let uid = current_uid();
    let home_trash = home_trash_dir(canon_home);
    let Some(raw) = given else {
        let (_, ffd, ifd) = open_home_trash(canon_home, false)?;
        return Ok((home_trash, None, ffd, ifd));
    };
    let decoded = decode_path(raw)?;
    if decoded == home_trash {
        let (_, ffd, ifd) = open_home_trash(canon_home, false)?;
        return Ok((home_trash, None, ffd, ifd));
    }

    let uid_str = uid.to_string();
    let user_trash_name = format!(".Trash-{uid}");
    if let (Some(parent), Some(name)) = (decoded.parent(), decoded.file_name()) {
        if name == OsStr::new(&user_trash_name) && is_mount_point(parent) {
            let canon_top = std::fs::canonicalize(parent).map_err(io_error)?;
            let (_, ffd, ifd) = open_verified_trash_layout(&canon_top, &[name], uid, false)?;
            return Ok((canon_top.join(name), Some(canon_top), ffd, ifd));
        }
        if name == OsStr::new(&uid_str) && parent.file_name() == Some(OsStr::new(".Trash")) {
            if let Some(topdir) = parent.parent() {
                if is_mount_point(topdir) {
                    if let Ok(tmeta) = std::fs::symlink_metadata(parent) {
                        if !tmeta.file_type().is_symlink() && tmeta.is_dir() && (tmeta.mode() & 0o1000 != 0) {
                            let canon_top = std::fs::canonicalize(topdir).map_err(io_error)?;
                            let (_, ffd, ifd) =
                                open_verified_trash_layout(&canon_top, &[OsStr::new(".Trash"), name], uid, false)?;
                            return Ok((canon_top.join(".Trash").join(name), Some(canon_top), ffd, ifd));
                        }
                    }
                }
            }
        }
    }

    Err(ApiError::new(
        StatusCode::FORBIDDEN,
        "bad_trash",
        "유효한 휴지통 경로가 아닙니다.",
    ))
}

fn percent_encode_path(path: &Path) -> String {
    let mut out = String::new();
    for &b in path.as_os_str().as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~' | b'/') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn percent_decode_path(encoded: &str) -> Option<PathBuf> {
    let bytes = encoded.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(s) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(val) = u8::from_str_radix(s, 16) {
                    out.push(val);
                    i += 3;
                    continue;
                }
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    if out.is_empty() || out.contains(&0) {
        return None;
    }
    Some(PathBuf::from(OsString::from_vec(out)))
}

fn deletion_date_now() -> String {
    let now = unsafe { libc::time(std::ptr::null_mut()) };
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    unsafe {
        libc::localtime_r(&now, &mut tm);
    }
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}",
        tm.tm_year + 1900,
        tm.tm_mon + 1,
        tm.tm_mday,
        tm.tm_hour,
        tm.tm_min,
        tm.tm_sec
    )
}

fn sanitize_trash_id(name: &OsStr) -> String {
    let lossy = name.to_string_lossy();
    // Room for ".9999.trashinfo" within the 255 bytes a name may have.
    let mut bytes = 0;
    let cleaned: String = lossy
        .chars()
        .map(|c| if c == '/' || c == '\0' || c == '\n' || c == '\r' { '_' } else { c })
        .take_while(|c| {
            bytes += c.len_utf8();
            bytes <= 240
        })
        .collect();
    if cleaned.is_empty() || cleaned == "." || cleaned == ".." {
        format!("item-{}", random_tag())
    } else {
        cleaned
    }
}

fn reserve_trashinfo(
    files_fd: &DirFd,
    info_fd: &DirFd,
    base_name: &OsStr,
    stored_path: &Path,
) -> std::io::Result<(String, OsString)> {
    let base = sanitize_trash_id(base_name);
    let encoded_path = percent_encode_path(stored_path);
    let date = deletion_date_now();
    let content = format!("[Trash Info]\nPath={encoded_path}\nDeletionDate={date}\n");

    for n in 0..10_000usize {
        let id = if n == 0 { base.clone() } else { format!("{base}.{n}") };
        let info_name = OsString::from(format!("{id}.trashinfo"));
        let id_os = OsStr::new(&id);
        if files_fd.lstat_at(id_os).is_ok() {
            continue;
        }
        match info_fd.create_new_file(&info_name, 0o600) {
            Ok(mut file) => {
                file.write_all(content.as_bytes())?;
                file.sync_all()?;
                info_fd.sync();
                return Ok((id, info_name));
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(std::io::Error::new(std::io::ErrorKind::AlreadyExists, "cannot reserve trash entry"))
}

fn parse_trashinfo(text: &str) -> Option<(PathBuf, String)> {
    let mut path = None;
    let mut date = String::new();
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("Path=") {
            path = percent_decode_path(rest.trim());
        } else if let Some(rest) = line.strip_prefix("DeletionDate=") {
            date = rest.trim().to_string();
        }
    }
    path.map(|p| (p, date))
}

/// Validates a `.trashinfo` restore destination against traversal (`..`), absolute paths in
/// mount-local trash, protected roots, `state_dir`, Trash itself, and other users' files/dirs.
fn validate_restore_target(
    raw_orig: &Path,
    trash_dir: &Path,
    topdir: Option<&Path>,
    canon_home: &Path,
    homes: &[PathBuf],
    state_dir: &Path,
) -> Result<PathBuf, ApiError> {
    let bad = |msg: &str| ApiError::new(StatusCode::FORBIDDEN, "bad_restore_path", msg);

    if raw_orig.as_os_str().is_empty() || raw_orig.as_os_str().as_bytes().contains(&0) {
        return Err(bad("복원 경로가 올바르지 않습니다."));
    }
    for comp in raw_orig.components() {
        if matches!(comp, Component::ParentDir | Component::CurDir) {
            return Err(bad("복원 경로에 '..' 또는 '.'을 포함할 수 없습니다."));
        }
    }

    let orig = match topdir {
        Some(mount_root) => {
            // FreeDesktop spec: mount-local trash MUST store relative paths inside $topdir.
            if raw_orig.is_absolute() {
                return Err(bad("마운트 휴지통의 복원 경로는 상대 경로여야 합니다."));
            }
            let joined = mount_root.join(raw_orig);
            let canon_mount = canonicalize_loose(mount_root);
            if !canonicalize_loose(&joined).starts_with(&canon_mount) {
                return Err(bad("복원 경로가 마운트 범위를 벗어납니다."));
            }
            joined
        }
        None => {
            if raw_orig.is_absolute() {
                raw_orig.to_path_buf()
            } else {
                canon_home.join(raw_orig)
            }
        }
    };

    check_not_protected_root(&orig, homes, state_dir)?;
    check_not_state_dir(&orig, state_dir)?;

    let canon_trash = canonicalize_loose(trash_dir);
    let canon_orig = canonicalize_loose(&orig);
    if canon_orig == canon_trash || canon_orig.starts_with(&canon_trash) || canon_trash.starts_with(&canon_orig) {
        return Err(bad("휴지통 내부로는 복원할 수 없습니다."));
    }

    // Ownership verification: never restore into or over another user's file or directory.
    let uid = current_uid();
    if let Ok(meta) = std::fs::symlink_metadata(&orig) {
        if meta.uid() != uid {
            return Err(bad("다른 사용자의 파일이나 폴더 위에는 복원할 수 없습니다."));
        }
    }
    let mut anc = orig.parent().ok_or_else(|| bad("복원 경로가 올바르지 않습니다."))?;
    let mut found_owned_ancestor = false;
    loop {
        if let Ok(meta) = std::fs::symlink_metadata(anc) {
            if meta.uid() != uid {
                return Err(bad("다른 사용자 소유의 경로로는 복원할 수 없습니다."));
            }
            if let Ok(canon_anc) = std::fs::canonicalize(anc) {
                check_outside_state_dir(&canon_anc, state_dir)?;
                if let Ok(cmeta) = std::fs::metadata(&canon_anc) {
                    if cmeta.uid() != uid {
                        return Err(bad("다른 사용자 소유의 경로로는 복원할 수 없습니다."));
                    }
                }
            }
            found_owned_ancestor = true;
            break;
        }
        match anc.parent() {
            Some(p) if p != anc => anc = p,
            _ => break,
        }
    }
    if !found_owned_ancestor {
        return Err(bad("복원할 상위 폴더를 확인할 수 없습니다."));
    }

    Ok(orig)
}

#[derive(Deserialize)]
pub struct TrashBody {
    pub items: Vec<String>,
}

/// The trash folders of other disks that something was put into from here, as JSON.
const PLACES_KEY: &str = "files.trash_dirs";

fn other_places(state: &AppState) -> Vec<String> {
    state.store.meta(PLACES_KEY).ok().flatten().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
}

/// Every trash to list and empty: the account's own, and those of other disks that can be
/// reached now. `None` is the account's own.
fn open_places(others: &[String], canon_home: &Path) -> Result<Vec<Opened>, ApiError> {
    let mut opened = Vec::new();
    for place in std::iter::once(None).chain(others.iter().map(|place| Some(place.as_str()))) {
        match open_validated_trash_for_restore(place, canon_home) {
            Ok(found) => opened.push(found),
            Err(error) if place.is_none() && error.status != StatusCode::NOT_FOUND => return Err(error),
            Err(_) => {}
        }
    }
    Ok(opened)
}

pub async fn trash_items(
    State(state): State<AppState>,
    Authed(_): Authed,
    JsonBody(body): JsonBody<TrashBody>,
) -> Result<Json<Value>, ApiError> {
    if body.items.is_empty() {
        return Err(ApiError::bad_request("empty", "휴지통으로 보낼 항목을 선택해 주세요."));
    }
    let homes = state.config.homes();
    let canon_home = canonicalize_loose(&state.config.account);
    let state_dir = state.config.state_dir.clone();
    let mut targets = Vec::with_capacity(body.items.len());
    for raw in &body.items {
        let decoded = decode_path(raw)?;
        let target = resolve_deletable(decoded, &homes, &state_dir).await?;
        // Refuse trashing the Trash directory itself or its ancestors.
        let h_trash = home_trash_dir(&canon_home);
        if target == h_trash || h_trash.starts_with(&target) {
            return Err(ApiError::new(
                StatusCode::FORBIDDEN,
                "protected",
                "휴지통 폴더 자체는 지울 수 없습니다.",
            ));
        }
        targets.push(target);
    }

    let trashed = tokio::task::spawn_blocking(move || -> Result<Vec<Value>, ApiError> {
        let mut out = Vec::with_capacity(targets.len());
        for target in targets {
            with_path_locks(vec![target.clone()], || {
                check_not_protected_root(&target, &homes, &state_dir)?;
                let (trash_dir, topdir, files_fd, info_fd) = trash_for(&target, &canon_home)?;
                if let (Some(_), Some(place)) = (&topdir, trash_dir.to_str()) {
                    let mut places = other_places(&state);
                    if !places.iter().any(|known| known == place) {
                        places.push(place.to_string());
                        let _ = state.store.set_meta(PLACES_KEY, &json!(places).to_string());
                    }
                }
                let parent = target
                    .parent()
                    .ok_or_else(|| ApiError::bad_request("bad_path", "경로가 올바르지 않습니다."))?;
                let name = target
                    .file_name()
                    .ok_or_else(|| ApiError::bad_request("bad_path", "경로가 올바르지 않습니다."))?;
                let src_parent = DirFd::open_verified(parent).map_err(write_error)?;
                let stored_path = match &topdir {
                    Some(root) => target.strip_prefix(root).unwrap_or(&target).to_path_buf(),
                    None => target.clone(),
                };
                let (id, info_name) =
                    reserve_trashinfo(&files_fd, &info_fd, name, &stored_path).map_err(write_error)?;
                let id_os = OsStr::new(&id);
                if let Err(err) = src_parent.rename_at(name, &files_fd, id_os, true) {
                    let _ = info_fd.unlink_at(&info_name, false);
                    return Err(write_error(err));
                }
                files_fd.sync();
                src_parent.sync();
                let st = files_fd.lstat_at(id_os).map_err(io_error)?;
                out.push(json!({
                    "from": target.to_string_lossy(),
                    "trash_id": id,
                    "trash_dir": trash_dir.to_string_lossy(),
                    "stamp": stat_stamp(&st),
                }));
                Ok::<(), ApiError>(())
            })?;
        }
        Ok(out)
    })
    .await
    .map_err(|_| ApiError::internal("휴지통으로 보내지 못했습니다."))??;

    Ok(Json(json!({"trashed": trashed})))
}

fn rows_of((trash_dir, topdir, files_fd, info_fd): &Opened) -> Vec<(String, Value)> {
    let mut rows = Vec::new();
    let Ok(names) = info_fd.list_names() else { return rows };
    for fname in names {
        let fname_str = fname.to_string_lossy();
        let Some(id) = fname_str.strip_suffix(".trashinfo") else { continue };
        let Ok((mut f, _)) = info_fd.open_regular_read(&fname) else { continue };
        let mut text = String::new();
        if f.read_to_string(&mut text).is_err() {
            continue;
        }
        let Some((orig, deleted_at)) = parse_trashinfo(&text) else { continue };
        let orig = topdir.as_ref().map_or(orig.clone(), |disk| disk.join(orig));
        let id_os = OsStr::new(id);
        let Ok(st) = files_fd.lstat_at(id_os) else { continue };
        let ftype = st.st_mode & libc::S_IFMT;
        let symlink = ftype == libc::S_IFLNK;
        let kind = if symlink {
            "other"
        } else if ftype == libc::S_IFDIR {
            "dir"
        } else if ftype == libc::S_IFREG {
            "file"
        } else {
            "other"
        };
        let size = if ftype == libc::S_IFREG { st.st_size.max(0) as u64 } else { 0 };
        let modified = st.st_mtime.max(0) as u64;
        let display_name = orig
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| id.to_string());
        rows.push((
            deleted_at.clone(),
            json!({
                "id": id,
                "name": display_name,
                "original_path": orig.to_string_lossy(),
                "deleted_at": deleted_at,
                "kind": kind,
                "symlink": symlink,
                "size": size,
                "modified": modified,
                "trash_dir": trash_dir.to_string_lossy(),
            }),
        ));
    }
    rows
}

pub async fn list_trash(State(state): State<AppState>, Authed(_): Authed) -> Result<Json<Value>, ApiError> {
    let canon_home = canonicalize_loose(&state.config.account);
    let others = other_places(&state);
    let items = tokio::task::spawn_blocking(move || -> Result<Vec<Value>, ApiError> {
        let mut rows: Vec<(String, Value)> = open_places(&others, &canon_home)?.iter().flat_map(rows_of).collect();
        rows.sort_by(|a, b| b.0.cmp(&a.0));
        Ok(rows.into_iter().map(|(_, v)| v).collect())
    })
    .await
    .map_err(|_| ApiError::internal("휴지통을 읽지 못했습니다."))??;

    Ok(Json(json!({"items": items})))
}

#[derive(Deserialize)]
pub struct RestoreItem {
    pub id: String,
    pub trash_dir: Option<String>,
    pub expected_stamp: Option<String>,
}

#[derive(Deserialize)]
pub struct RestoreBody {
    pub items: Vec<RestoreItem>,
    #[serde(default)]
    pub overwrite: bool,
}

pub async fn restore_trash(
    State(state): State<AppState>,
    Authed(_): Authed,
    JsonBody(body): JsonBody<RestoreBody>,
) -> Result<Json<Value>, ApiError> {
    if body.items.is_empty() {
        return Err(ApiError::bad_request("empty", "복원할 항목을 선택해 주세요."));
    }
    let homes = state.config.homes();
    let canon_home = canonicalize_loose(&state.config.account);
    let state_dir = state.config.state_dir.clone();
    let overwrite_req = body.overwrite;

    let restored = tokio::task::spawn_blocking(move || -> Result<Vec<Value>, ApiError> {
        let mut out = Vec::with_capacity(body.items.len());
        for item in body.items {
            if item.id.is_empty()
                || item.id.contains('/')
                || item.id.contains('\0')
                || item.id == "."
                || item.id == ".."
            {
                return Err(ApiError::bad_request("bad_id", "잘못된 휴지통 항목입니다."));
            }
            let overwrite = if item.expected_stamp.is_some() { false } else { overwrite_req };
            let (trash_dir, topdir, files_fd, info_fd) =
                open_validated_trash_for_restore(item.trash_dir.as_deref(), &canon_home)?;
            let info_name = OsString::from(format!("{}.trashinfo", item.id));
            let id_os = OsStr::new(&item.id);

            let (mut info_file, _) = info_fd.open_regular_read(&info_name).map_err(io_error)?;
            let mut text = String::new();
            info_file.read_to_string(&mut text).map_err(io_error)?;
            let (raw_orig, _) = parse_trashinfo(&text)
                .ok_or_else(|| ApiError::bad_request("bad_trashinfo", "휴지통 메타데이터가 손상되었습니다."))?;

            let data_st = files_fd.lstat_at(id_os).map_err(io_error)?;
            if let Some(ref exp) = item.expected_stamp {
                if stat_stamp(&data_st) != *exp {
                    return Err(ApiError::conflict(
                        "changed",
                        "휴지통 항목이 변경되어 되돌릴 수 없습니다.",
                    ));
                }
            }

            let orig = validate_restore_target(&raw_orig, &trash_dir, topdir.as_deref(), &canon_home, &homes, &state_dir)?;
            let data_path = trash_dir.join("files").join(&item.id);

            with_path_locks(vec![data_path.clone(), orig.clone()], || {
                if let Some(parent) = orig.parent() {
                    mkdir_all_safe(parent, &state_dir)?;
                }
                move_entry_blocking(&data_path, &orig, overwrite)?;
                let _ = info_fd.unlink_at(&info_name, false);
                info_fd.sync();
                out.push(json!({"id": item.id, "path": orig.to_string_lossy()}));
                Ok::<(), ApiError>(())
            })?;
        }
        Ok(out)
    })
    .await
    .map_err(|_| ApiError::internal("복원하지 못했습니다."))??;

    Ok(Json(json!({"restored": restored})))
}

fn empty_one((trash_dir, _, files_fd, info_fd): &Opened) -> Result<usize, ApiError> {
    check_nothing_mounted_below(&trash_dir.join("files"))?;
    let mut count = 0usize;
    let mut first_err: Option<std::io::Error> = None;

    // Remove each item in files/ first, and ONLY remove its matching .trashinfo after
    // the data entry is confirmed gone. Never follow symlinks at any depth.
    let file_entries = files_fd.list_names().map_err(write_error)?;
    for name in file_entries {
        let st = match files_fd.lstat_at(&name) {
            Ok(s) => s,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => {
                first_err.get_or_insert(e);
                continue;
            }
        };
        let rm_res = if (st.st_mode & libc::S_IFMT) == libc::S_IFDIR {
            files_fd.remove_tree_at(&name, false)
        } else {
            files_fd.unlink_at(&name, false)
        };
        match rm_res {
            Ok(()) => {
                count += 1;
                let mut info_name = name.clone();
                info_name.push(".trashinfo");
                let _ = info_fd.unlink_at(&info_name, false);
            }
            Err(e) => {
                first_err.get_or_insert(e);
            }
        }
    }

    // Clean up any already-orphaned .trashinfo whose files/<id> does not exist.
    if let Ok(info_entries) = info_fd.list_names() {
        for fname in info_entries {
            let s = fname.to_string_lossy();
            if let Some(id) = s.strip_suffix(".trashinfo") {
                if let Err(e) = files_fd.lstat_at(OsStr::new(id)) {
                    if e.kind() == std::io::ErrorKind::NotFound {
                        let _ = info_fd.unlink_at(&fname, false);
                    }
                }
            }
        }
    }

    files_fd.sync();
    info_fd.sync();

    if let Some(err) = first_err {
        return Err(write_error(err));
    }
    Ok(count)
}

pub async fn empty_trash(State(state): State<AppState>, Authed(_): Authed) -> Result<Json<Value>, ApiError> {
    let canon_home = canonicalize_loose(&state.config.account);
    let others = other_places(&state);
    let removed = tokio::task::spawn_blocking(move || -> Result<usize, ApiError> {
        // One that fails does not keep the others full.
        let emptied: Vec<_> = open_places(&others, &canon_home)?.iter().map(empty_one).collect();
        emptied.into_iter().sum()
    })
    .await
    .map_err(|_| ApiError::internal("휴지통을 비우지 못했습니다."))??;

    Ok(Json(json!({"removed": removed})))
}

#[allow(dead_code)]
fn _unused_epoch() -> std::time::SystemTime {
    UNIX_EPOCH
}
