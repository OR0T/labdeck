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
pub const MOST: usize = 10_000;
/// How many saves are remembered with the notes.
const SAVES: usize = 50;

#[derive(Debug, Serialize)]
pub struct Paper {
    pub path: PathBuf,
    pub name: String,
    /// The folder it is in, relative to the library.
    pub folder: String,
    pub size: u64,
    pub modified: i64,
    pub notes: bool,
    /// Its id in the reader tool, once it was handed over.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reader_id: Option<String>,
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
            found.push(Paper { notes: notes_file(&path).is_file(), path, name, folder, size: meta.len(), modified, reader_id: None });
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

/// What is in a notes file.
pub enum Stored {
    None,
    Notes(Value),
    /// A file that is there but is not notes this version understands: cut short, edited
    /// by hand, or written by a newer version. It may still hold someone's notes.
    Unreadable,
}

pub fn stored(file: &Path) -> Stored {
    match std::fs::read(file) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Stored::None,
        Err(_) => Stored::Unreadable,
        Ok(bytes) => match serde_json::from_slice::<Value>(&bytes) {
            Ok(notes) if notes["version"] == 1 && notes["rev"].is_u64() && notes["pages"].is_object() => Stored::Notes(notes),
            _ => Stored::Unreadable,
        },
    }
}

/// The notes to show: empty when there are none or the file cannot be read.
pub fn read_notes(file: &Path) -> Value {
    match stored(file) {
        Stored::Notes(notes) => notes,
        _ => empty(),
    }
}

/// Moves a notes file that cannot be read out of the way, so saving does not destroy it.
pub fn set_aside(file: &Path) -> std::io::Result<()> {
    // One put aside before stays: a rename would write over it.
    let aside = (1..).map(|n| file.with_extension(if n == 1 { "json.bad".into() } else { format!("json.bad{n}") }));
    let free = aside.into_iter().find(|path| path.symlink_metadata().is_err()).expect("there is always a next number");
    std::fs::rename(file, free)
}

/// Stores the pages as the next revision, through a temporary file so a reader never
/// sees half of them.
pub fn write_notes(file: &Path, rev: u64, pages: &Value, saves: &[String], tag: &str) -> std::io::Result<()> {
    let partial = file.with_extension(format!("json.{tag}.part"));
    let stored = serde_json::to_vec(&json!({"version": 1, "rev": rev, "pages": pages, "saves": saves})).unwrap_or_default();
    std::fs::write(&partial, stored).and_then(|()| std::fs::rename(&partial, file)).inspect_err(|_| {
        let _ = std::fs::remove_file(&partial);
    })
}

/// Stores `pages` as the revision after `rev`, if `rev` is still the stored one; `None` when
/// someone else has written since. A file that cannot be read is moved aside first. `save` is the
/// name the page gave this save: the last ones stay with the notes, so a page that never heard the
/// answer can tell that they were stored.
pub fn save_notes(file: &Path, rev: u64, pages: &Value, save: Option<String>, tag: &str) -> std::io::Result<Option<u64>> {
    let kept = stored(file);
    let now = match &kept {
        Stored::Notes(notes) => notes["rev"].as_u64().unwrap_or(0),
        _ => 0,
    };
    if now != rev {
        return Ok(None);
    }
    if matches!(kept, Stored::Unreadable) {
        set_aside(file)?;
    }
    if let Some(folder) = file.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let mut saves: Vec<String> = match &kept {
        Stored::Notes(notes) => notes["saves"].as_array().into_iter().flatten().filter_map(|name| name.as_str().map(String::from)).collect(),
        _ => Vec::new(),
    };
    saves.extend(save);
    let old = saves.len().saturating_sub(SAVES);
    write_notes(file, rev + 1, pages, &saves[old..], tag).map(|()| Some(rev + 1))
}
