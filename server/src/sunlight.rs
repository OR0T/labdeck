//! Sunlight set up for the account before labdeck starts it, so the papers screen needs nothing
//! done by hand: its Linux release is installed when it is missing and brought up to date while
//! it is not running, and labdeck's own addresses may hold its pages in a frame.

use std::collections::BTreeMap;
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, MutexGuard};

/// scripts/sunlight.sh: installs the release the site lists, or has an installed copy update itself.
const SCRIPT: &str = include_str!("../../scripts/sunlight.sh");
/// Sunlight installed by an administrator for every user (`sudo ./install.sh --system`). It is
/// started as it is: only the administrator updates it.
pub const SYSTEM: &str = "/usr/local/bin/sunlight";

/// What labdeck is doing about Sunlight for an account, while it does something or after it failed.
#[derive(Clone, Debug, PartialEq)]
pub enum Phase {
    Installing,
    Updating,
    /// The last install did not leave Sunlight in place, and why.
    Failed(String),
}

static PHASES: Mutex<BTreeMap<PathBuf, Phase>> = Mutex::new(BTreeMap::new());

fn phases() -> MutexGuard<'static, BTreeMap<PathBuf, Phase>> {
    PHASES.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub fn phase(home: &Path) -> Option<Phase> {
    phases().get(home).cloned()
}

/// Marks the account as being set up; false when it already is, so two screens opened together
/// do not install twice.
pub fn begin(home: &Path) -> bool {
    let mut phases = phases();
    if matches!(phases.get(home), Some(Phase::Installing | Phase::Updating)) {
        return false;
    }
    phases.insert(home.to_path_buf(), Phase::Updating);
    true
}

fn set(home: &Path, phase: Option<Phase>) {
    let mut phases = phases();
    match phase {
        Some(phase) => phases.insert(home.to_path_buf(), phase),
        None => phases.remove(home),
    };
}

/// The last line a program wrote, for telling why it failed.
fn last_line(written: &[u8]) -> Option<String> {
    String::from_utf8_lossy(written).lines().map(str::trim).rfind(|line| !line.is_empty()).map(str::to_string)
}

/// Installs Sunlight from `site` or brings it up to date, then lets labdeck frame it; false when
/// it is still not installed. Called only while no Sunlight runs: an update restarts a running
/// one, and its reader would lose the page it had open.
pub fn prepare(home: &Path, port: u16, site: &str) -> bool {
    let own = home.join(".local/bin/sunlight");
    if own.is_file() || !Path::new(SYSTEM).is_file() {
        let installing = !own.is_file();
        if installing {
            set(home, Some(Phase::Installing));
        }
        let out = Command::new("bash").arg("-c").arg(SCRIPT).arg("sunlight.sh").env("HOME", home).env("SUNLIGHT_SITE", site).stdin(Stdio::null()).output();
        if !own.is_file() {
            let why = match out {
                Ok(out) => last_line(&out.stderr).or_else(|| last_line(&out.stdout)).unwrap_or_else(|| format!("bash exited with {}", out.status)),
                Err(error) => format!("bash: {error}"),
            };
            set(home, Some(Phase::Failed(why)));
            return false;
        }
        // An update that could not be taken (no network, say) leaves the installed copy, which starts.
    }
    let _ = allow_frames(home, port);
    set(home, None);
    true
}

/// The addresses labdeck's pages have on this machine, from which they hold Sunlight in a frame.
pub fn origins(port: u16) -> Vec<String> {
    ["localhost", "labdeck.localhost", "127.0.0.1"].iter().map(|host| format!("http://{host}:{port}")).collect()
}

/// Adds labdeck's addresses to `frame_ancestors` in Sunlight's config.ini, beside what it holds;
/// Sunlight reads them when it starts. Returns whether the file changed.
pub fn allow_frames(home: &Path, port: u16) -> std::io::Result<bool> {
    let dir = home.join(".local/share/sunlight");
    let file = dir.join("config.ini");
    let old = match std::fs::read_to_string(&file) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(error) => return Err(error),
    };
    let Some(new) = with_frames(&old, &origins(port)) else { return Ok(false) };
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&dir)?;
    std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&file)?.write_all(new.as_bytes())?;
    Ok(true)
}

/// `text` with `wanted` added to its `frame_ancestors` line, which comes first when there is none;
/// None when every one of them is there already.
pub fn with_frames(text: &str, wanted: &[String]) -> Option<String> {
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let at = lines.iter().position(|line| line.split_once('=').is_some_and(|(key, _)| key.trim() == "frame_ancestors"));
    let mut held: Vec<String> = at.and_then(|at| lines[at].split_once('=')).map(|(_, value)| value.split_whitespace().map(str::to_string).collect()).unwrap_or_default();
    let missing: Vec<String> = wanted.iter().filter(|origin| !held.contains(origin)).cloned().collect();
    if missing.is_empty() {
        return None;
    }
    held.extend(missing);
    let line = format!("frame_ancestors={}", held.join(" "));
    match at {
        Some(at) => lines[at] = line,
        None => lines.insert(0, line),
    }
    Some(lines.join("\n") + "\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_are_added_beside_what_the_file_holds() {
        let wanted = origins(8770);
        assert_eq!(with_frames("", &wanted).unwrap(), "frame_ancestors=http://localhost:8770 http://labdeck.localhost:8770 http://127.0.0.1:8770\n");
        let text = "theme=dark\nframe_ancestors = https://a.example http://localhost:8770\n";
        assert_eq!(
            with_frames(text, &wanted).unwrap(),
            "theme=dark\nframe_ancestors=https://a.example http://localhost:8770 http://labdeck.localhost:8770 http://127.0.0.1:8770\n"
        );
        assert_eq!(with_frames("[x]\ny=1\n", &wanted).unwrap().lines().next().unwrap(), "frame_ancestors=http://localhost:8770 http://labdeck.localhost:8770 http://127.0.0.1:8770");
        let full = with_frames(text, &wanted).unwrap();
        assert_eq!(with_frames(&full, &wanted), None);
    }
}
