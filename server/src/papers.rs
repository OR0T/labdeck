//! The paper library: the PDFs under one folder, and the handwritten notes beside them.
//!
//! Notes for `name.pdf` are kept in `name.notes.json` in the same folder. The PDF itself is
//! only ever read.

use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use serde::Serialize;
use serde_json::{json, Value};

/// How far below the folder PDFs are looked for.
const DEPTH: usize = 4;
const MOST: usize = 2000;

#[derive(Debug, Serialize)]
pub struct Paper {
    pub path: PathBuf,
    pub name: String,
    /// The folder it is in, relative to the library.
    pub folder: String,
    pub size: u64,
    pub modified: i64,
    pub notes: bool,
}

pub fn is_pdf(path: &Path) -> bool {
    path.extension().and_then(|extension| extension.to_str()).is_some_and(|extension| extension.eq_ignore_ascii_case("pdf"))
}

/// Where the notes of a PDF are kept.
pub fn notes_file(pdf: &Path) -> PathBuf {
    pdf.with_extension("notes.json")
}

fn walk(root: &Path, folder: &Path, depth: usize, found: &mut Vec<Paper>) {
    let Ok(entries) = std::fs::read_dir(folder) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        // Links are not followed, so the walk stays inside the folder.
        let Ok(kind) = entry.file_type() else { continue };
        if name.starts_with('.') || found.len() >= MOST {
            continue;
        }
        let path = entry.path();
        if kind.is_dir() {
            if depth < DEPTH {
                walk(root, &path, depth + 1, found);
            }
        } else if kind.is_file() && is_pdf(&path) {
            let Ok(meta) = entry.metadata() else { continue };
            let modified = meta.modified().ok().and_then(|at| at.duration_since(UNIX_EPOCH).ok()).map_or(0, |since| since.as_secs() as i64);
            let folder = folder.strip_prefix(root).unwrap_or(Path::new("")).to_string_lossy().into_owned();
            found.push(Paper { notes: notes_file(&path).is_file(), path, name, folder, size: meta.len(), modified });
        }
    }
}

/// The folder as the file system names it, and its PDFs, newest first.
pub fn list(dir: &Path) -> (PathBuf, Vec<Paper>) {
    let root = dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
    let mut found = Vec::new();
    walk(&root, &root, 0, &mut found);
    found.sort_by(|a, b| b.modified.cmp(&a.modified).then_with(|| a.name.cmp(&b.name)));
    (root, found)
}

/// The PDF a request names, if it is a file inside the library once links are resolved.
pub fn resolve(dir: &Path, path: &Path) -> Option<PathBuf> {
    let root = dir.canonicalize().ok()?;
    let real = path.canonicalize().ok()?;
    (path.is_absolute() && real.starts_with(&root) && is_pdf(&real) && real.is_file()).then_some(real)
}

pub fn empty() -> Value {
    json!({"version": 1, "rev": 0, "pages": {}})
}

/// The notes of a PDF; none, or a file that is not notes, reads as empty.
pub fn read_notes(pdf: &Path) -> Value {
    std::fs::read(notes_file(pdf))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .filter(|notes| notes["rev"].is_u64() && notes["pages"].is_object())
        .unwrap_or_else(empty)
}

/// Stores the pages as the next revision, through a temporary file so a reader never
/// sees half of them.
pub fn write_notes(pdf: &Path, rev: u64, pages: &Value, tag: &str) -> std::io::Result<()> {
    let file = notes_file(pdf);
    let partial = file.with_extension(format!("json.{tag}.part"));
    let stored = serde_json::to_vec(&json!({"version": 1, "rev": rev, "pages": pages})).unwrap_or_default();
    std::fs::write(&partial, stored).and_then(|()| std::fs::rename(&partial, &file)).inspect_err(|_| {
        let _ = std::fs::remove_file(&partial);
    })
}
