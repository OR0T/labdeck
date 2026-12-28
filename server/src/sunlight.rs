//! Sunlight set up for the account before labdeck starts it, so the papers screen needs nothing
//! done by hand: its Linux release is installed when it is missing and brought up to date, and
//! labdeck's own addresses may hold its pages in a frame.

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
    let _ = allow_frames(home, &origins(port));
    set(home, None);
    true
}

/// What came of looking for a newer Sunlight.
#[derive(Debug, PartialEq)]
pub enum Kept {
    /// The account has no Sunlight of its own: none yet, or one its administrator keeps.
    NotHere,
    Current,
    /// Sunlight has work in progress, or labdeck is already setting it up: later.
    Busy,
    Updated(String),
    Failed(String),
}

/// The version `site` lists for Linux.
fn listed(site: &str) -> Result<String, String> {
    let url = format!("{site}/linux.json");
    let out = Command::new("curl").args(["-q", "-fsS", "--proto", "=https,file", "--max-time", "30"]).arg(&url).stdin(Stdio::null()).output().map_err(|e| format!("curl: {e}"))?;
    if !out.status.success() {
        return Err(format!("cannot read {url}"));
    }
    let list: serde_json::Value = serde_json::from_slice(&out.stdout).map_err(|_| format!("{url} is not a list"))?;
    list["version"].as_str().map(str::to_string).ok_or_else(|| format!("{url} names no version"))
}

fn installed(home: &Path) -> String {
    std::fs::read_to_string(home.join(".local/opt/sunlight/current/VERSION")).unwrap_or_default().trim().to_string()
}

/// Brings the account's own Sunlight up to the version its site lists. `sunlight update`
/// restarts a running Sunlight, and a page open in it loads again, so it is done only while
/// Sunlight says it has no work in progress.
pub fn keep_current(home: &Path, port: u16, site: &str) -> Kept {
    let own = home.join(".local/bin/sunlight");
    if !own.is_file() {
        return Kept::NotHere;
    }
    let offered = match listed(site) {
        Ok(version) => version,
        Err(why) => return Kept::Failed(why),
    };
    if !crate::update::newer(&offered, &installed(home)) {
        return Kept::Current;
    }
    if !begin(home) {
        return Kept::Busy;
    }
    let ask = |what: &str| Command::new(&own).arg(what).env("HOME", home).env("SUNLIGHT_SITE", site).stdin(Stdio::null()).output();
    // `sunlight status` lists each piece of work under "진행 중:".
    let at_work = ask("status").is_ok_and(|out| String::from_utf8_lossy(&out.stdout).lines().any(|line| line.trim_start().starts_with("진행 중:")));
    if at_work {
        set(home, None);
        return Kept::Busy;
    }
    let out = ask("update");
    let _ = allow_frames(home, &origins(port));
    set(home, None);
    let now = installed(home);
    if now == offered {
        return Kept::Updated(now);
    }
    Kept::Failed(match out {
        Ok(out) => last_line(&out.stderr).or_else(|| last_line(&out.stdout)).unwrap_or_else(|| format!("still {now}")),
        Err(error) => format!("sunlight: {error}"),
    })
}

/// Looks for a newer Sunlight a while after labdeck starts and then every six hours, as labdeck
/// does for itself; one at work is looked at again half an hour later.
pub async fn keep_up(home: PathBuf, port: u16, site: String) {
    const FIRST: std::time::Duration = std::time::Duration::from_secs(10 * 60);
    const LATER: std::time::Duration = std::time::Duration::from_secs(30 * 60);
    tokio::time::sleep(FIRST).await;
    loop {
        let (looking, at) = (home.clone(), site.clone());
        let kept = tokio::task::spawn_blocking(move || keep_current(&looking, port, &at)).await;
        let wait = match kept {
            Ok(Kept::Busy) => LATER,
            Ok(Kept::Updated(version)) => {
                tracing::info!(%version, "Sunlight updated");
                crate::update::EVERY
            }
            Ok(Kept::Failed(why)) => {
                tracing::warn!(%why, "cannot update Sunlight");
                crate::update::EVERY
            }
            _ => crate::update::EVERY,
        };
        tokio::time::sleep(wait).await;
    }
}

/// The addresses labdeck's pages have on this machine, from which they hold Sunlight in a frame.
pub fn origins(port: u16) -> Vec<String> {
    ["localhost", "labdeck.localhost", "127.0.0.1"].iter().map(|host| format!("http://{host}:{port}")).collect()
}

/// Those, and the public one where tools are shown in a frame there without a tunnel.
pub fn all_origins(config: &crate::config::Config) -> Vec<String> {
    let public = config.public_host.iter().filter(|_| !config.tool_ports.is_empty()).map(|name| format!("https://{name}"));
    origins(config.port).into_iter().chain(public).collect()
}

/// Adds labdeck's addresses to `frame_ancestors` in Sunlight's config.ini, beside what it holds;
/// Sunlight reads them when it starts. Returns whether the file changed.
pub fn allow_frames(home: &Path, wanted: &[String]) -> std::io::Result<bool> {
    let dir = home.join(".local/share/sunlight");
    let file = dir.join("config.ini");
    let old = match std::fs::read_to_string(&file) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(error) => return Err(error),
    };
    let Some(new) = with_frames(&old, wanted) else { return Ok(false) };
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&dir)?;
    // Written beside it and renamed, so a full disk leaves the settings as they were. A link stays one.
    let file = std::fs::canonicalize(&file).unwrap_or(file);
    let partial = file.with_extension("ini.part");
    let written = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&partial).and_then(|mut to| to.write_all(new.as_bytes()));
    written.and_then(|()| std::fs::rename(&partial, &file)).inspect_err(|_| {
        let _ = std::fs::remove_file(&partial);
    })?;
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

    #[test]
    fn a_full_disk_does_not_cost_sunlight_its_settings() {
        let home = tempfile::tempdir().unwrap();
        let dir = home.path().join(".local/share/sunlight");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("config.ini"), "theme=dark\n").unwrap();
        // What was there is not written over: it is whole until the new file, whole too, takes its name.
        std::fs::hard_link(dir.join("config.ini"), dir.join("before")).unwrap();
        assert!(allow_frames(home.path(), &origins(8770)).unwrap());
        assert_eq!(std::fs::read_to_string(dir.join("before")).unwrap(), "theme=dark\n");
        let text = std::fs::read_to_string(dir.join("config.ini")).unwrap();
        assert!(text.contains("theme=dark\n") && text.contains("frame_ancestors="), "{text}");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2);
    }
}
