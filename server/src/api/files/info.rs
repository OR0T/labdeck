//! Detailed file metadata (Get Info): owner, group, permissions, symlink target, and bounded dir size.

use std::collections::HashSet;
use std::ffi::CStr;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, UNIX_EPOCH};

use axum::extract::Query;
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::auth::Authed;
use crate::error::ApiError;

use super::safety::{decode_path, io_error, is_mount_point, resolve_no_follow, CancelOnDrop};

const DIR_SIZE_MAX_ENTRIES: usize = 50_000;
const DIR_SIZE_TIME_BUDGET: Duration = Duration::from_secs(5);

#[derive(Deserialize)]
pub struct InfoQuery {
    pub path: String,
}

fn user_name(uid: u32) -> String {
    let mut buf = vec![0u8; 4096];
    let mut pwd = std::mem::MaybeUninit::<libc::passwd>::uninit();
    let mut result: *mut libc::passwd = std::ptr::null_mut();
    let rc = unsafe {
        libc::getpwuid_r(
            uid,
            pwd.as_mut_ptr(),
            buf.as_mut_ptr() as *mut libc::c_char,
            buf.len(),
            &mut result,
        )
    };
    if rc == 0 && !result.is_null() {
        let name = unsafe { CStr::from_ptr((*result).pw_name) };
        if let Ok(s) = name.to_str() {
            return s.to_string();
        }
    }
    uid.to_string()
}

fn group_name(gid: u32) -> String {
    let mut buf = vec![0u8; 4096];
    let mut grp = std::mem::MaybeUninit::<libc::group>::uninit();
    let mut result: *mut libc::group = std::ptr::null_mut();
    let rc = unsafe {
        libc::getgrgid_r(
            gid,
            grp.as_mut_ptr(),
            buf.as_mut_ptr() as *mut libc::c_char,
            buf.len(),
            &mut result,
        )
    };
    if rc == 0 && !result.is_null() {
        let name = unsafe { CStr::from_ptr((*result).gr_name) };
        if let Ok(s) = name.to_str() {
            return s.to_string();
        }
    }
    gid.to_string()
}

fn dir_stats(root: &Path, cancelled: &Arc<AtomicBool>) -> (u64, usize, bool) {
    let started = Instant::now();
    let mut total = 0u64;
    let mut count = 0usize;
    let mut seen_dirs: HashSet<(u64, u64)> = HashSet::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        if cancelled.load(Ordering::Relaxed) || started.elapsed() >= DIR_SIZE_TIME_BUDGET {
            return (total, count, true);
        }
        if let Ok(dmeta) = std::fs::symlink_metadata(&dir) {
            if !seen_dirs.insert((dmeta.dev(), dmeta.ino())) {
                continue;
            }
        }
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for entry in rd.flatten() {
            if count.is_multiple_of(256)
                && (cancelled.load(Ordering::Relaxed) || started.elapsed() >= DIR_SIZE_TIME_BUDGET)
            {
                return (total, count, true);
            }
            count += 1;
            if count > DIR_SIZE_MAX_ENTRIES {
                return (total, DIR_SIZE_MAX_ENTRIES, true);
            }
            let p = entry.path();
            let Ok(meta) = std::fs::symlink_metadata(&p) else { continue };
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.is_dir() {
                if stack.len() < DIR_SIZE_MAX_ENTRIES {
                    stack.push(p);
                }
            } else {
                total = total.saturating_add(meta.len());
            }
        }
    }
    (total, count, false)
}

fn to_secs(time: std::io::Result<std::time::SystemTime>) -> u64 {
    time.ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs())
}

pub async fn info(Authed(_): Authed, Query(query): Query<InfoQuery>) -> Result<Json<Value>, ApiError> {
    let decoded = decode_path(&query.path)?;
    let path = resolve_no_follow(&decoded).await?;
    let inspected = path.clone();
    let (_cancel_guard, cancel_flag) = CancelOnDrop::new();
    let data = tokio::task::spawn_blocking(move || -> std::io::Result<Value> {
        let lmeta = std::fs::symlink_metadata(&inspected)?;
        let symlink = lmeta.file_type().is_symlink();
        let symlink_target = if symlink {
            std::fs::read_link(&inspected).ok().map(|p| p.to_string_lossy().into_owned())
        } else {
            None
        };
        let target_meta = if symlink { std::fs::metadata(&inspected).ok() } else { Some(lmeta.clone()) };
        let kind = match &target_meta {
            Some(m) if m.is_dir() => "dir",
            Some(m) if m.is_file() => "file",
            _ => "other",
        };
        let (dir_size, item_count, dir_truncated) = if !symlink && lmeta.is_dir() {
            let (s, c, t) = dir_stats(&inspected, &cancel_flag);
            (Some(s), Some(c), Some(t))
        } else {
            (None, None, None)
        };
        let uid = lmeta.uid();
        let gid = lmeta.gid();
        let name = inspected
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "/".to_string());
        Ok(json!({
            "path": inspected.to_string_lossy(),
            "name": name,
            "kind": kind,
            "symlink": symlink,
            "symlink_target": symlink_target,
            "broken": symlink && target_meta.is_none(),
            "size": lmeta.len(),
            "blocks_size": lmeta.blocks().saturating_mul(512),
            "dir_size": dir_size,
            "item_count": item_count,
            "dir_truncated": dir_truncated,
            "mode": lmeta.mode() & 0o7777,
            "uid": uid,
            "gid": gid,
            "owner": user_name(uid),
            "group": group_name(gid),
            "modified": to_secs(lmeta.modified()),
            "accessed": to_secs(lmeta.accessed()),
            "created": to_secs(lmeta.created()),
            "mount_point": is_mount_point(&inspected),
        }))
    })
    .await
    .map_err(|_| ApiError::internal("정보를 읽지 못했습니다."))?
    .map_err(io_error)?;
    Ok(Json(data))
}
