//! Taking new releases by itself: the supervisor asks GitHub now and then for the latest
//! release, and when it is newer than the running one, puts its program in place of this one
//! and starts again.
//!
//! A release carries one program built for every x86-64 Linux (`labdeck-x86_64-linux`) and its
//! SHA-256 (`labdeck-x86_64-linux.sha256`). curl does the fetching, as every server has it.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

/// Where the latest release is asked for. `LABDECK_UPDATE_URL` names another place (tests).
pub fn source() -> String {
    std::env::var("LABDECK_UPDATE_URL").unwrap_or_else(|_| {
        let repository = env!("CARGO_PKG_REPOSITORY").trim_start_matches("https://github.com/");
        format!("https://api.github.com/repos/{repository}/releases/latest")
    })
}

pub const ASSET: &str = "labdeck-x86_64-linux";
/// The first look after the supervisor starts (`LABDECK_UPDATE_AFTER` seconds, else a minute),
/// and the time between two.
pub fn first() -> Duration {
    Duration::from_secs(std::env::var("LABDECK_UPDATE_AFTER").ok().and_then(|text| text.parse().ok()).unwrap_or(60))
}
pub const EVERY: Duration = Duration::from_secs(6 * 3600);
/// How long a new release may take until it answers (`LABDECK_UPDATE_WITHIN` seconds, else a minute).
pub fn within() -> Duration {
    Duration::from_secs(std::env::var("LABDECK_UPDATE_WITHIN").ok().and_then(|text| text.parse().ok()).unwrap_or(60))
}

/// The program a new release took the place of, kept beside it until the new one has proved itself.
fn previous(program: &Path) -> PathBuf {
    program.with_file_name(".labdeck.previous")
}

/// The version that did not come up here. It is not taken again, and the page says so.
fn refused_note(state_dir: &Path) -> PathBuf {
    state_dir.join("update-refused")
}

pub fn refused(state_dir: &Path) -> Option<String> {
    Some(std::fs::read_to_string(refused_note(state_dir)).ok()?.trim().to_string()).filter(|text| version(text).is_some())
}

/// The new release works: what it replaced is not needed any more.
pub fn keep(program: &Path, state_dir: &Path) {
    let _ = std::fs::remove_file(previous(program));
    let _ = std::fs::remove_file(refused_note(state_dir));
}

/// Puts the program back that `offered` replaced, and remembers not to take `offered` again.
pub fn put_back(program: &Path, state_dir: &Path, offered: &str) -> Result<(), String> {
    // Whatever else fails, such as a full disk, the program that works comes back first.
    std::fs::rename(previous(program), program).map_err(|e| format!("cannot put the previous program back: {e}"))?;
    // Without the note the page says nothing; the supervisor remembers for as long as it runs.
    let _ = std::fs::write(refused_note(state_dir), offered);
    Ok(())
}

/// `1.2.3` or `v1.2.3` as three numbers.
fn version(text: &str) -> Option<(u64, u64, u64)> {
    let mut parts = text.trim().trim_start_matches('v').split('.').map(|part| part.parse::<u64>().ok());
    let found = (parts.next()??, parts.next()??, parts.next()??);
    parts.next().is_none().then_some(found)
}

/// True when `offered` is a later version than `running`.
pub fn newer(offered: &str, running: &str) -> bool {
    matches!((version(offered), version(running)), (Some(offered), Some(running)) if offered > running)
}

fn fetch(url: &str, to: Option<&Path>) -> Result<Vec<u8>, String> {
    let mut curl = Command::new("curl");
    curl.args(["-q", "-fsSL", "--proto", "=https,file", "--max-time", "600", "-H", "Accept: application/vnd.github+json", "-A", "labdeck-update"]);
    if let Some(to) = to {
        curl.arg("-o").arg(to);
    }
    let out = curl.arg(url).output().map_err(|e| format!("curl: {e}"))?;
    if !out.status.success() {
        return Err(format!("{url}: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(out.stdout)
}

fn sha256(file: &Path) -> Result<String, String> {
    use sha2::Digest;
    let bytes = std::fs::read(file).map_err(|e| e.to_string())?;
    Ok(hex::encode(sha2::Sha256::digest(&bytes)))
}

/// Why nothing is taken here, if something rules it out.
pub fn ruled_out(program: &Path) -> Option<&'static str> {
    if std::env::consts::ARCH != "x86_64" || std::env::consts::OS != "linux" {
        return Some("releases are built for x86-64 Linux only");
    }
    // A program built in a checkout is the developer's own.
    if program.components().any(|part| part.as_os_str() == "target") {
        return Some("a build of a checkout");
    }
    None
}

/// Looks for a newer release and, if there is one, puts it in place of `program`. Returns the
/// version taken, or None when the running one is the latest or the latest was `refused` here.
pub fn take(program: &Path, running: &str, refused: Option<&str>, from: &str) -> Result<Option<String>, String> {
    let answer: serde_json::Value = serde_json::from_slice(&fetch(from, None)?).map_err(|e| format!("the release list: {e}"))?;
    let tag = answer["tag_name"].as_str().ok_or("the release has no tag")?;
    if !newer(tag, running) {
        return Ok(None);
    }
    let offered = tag.trim_start_matches('v').to_string();
    if refused == Some(offered.as_str()) {
        return Ok(None);
    }
    let link = |name: &str| {
        answer["assets"].as_array().and_then(|assets| assets.iter().find(|asset| asset["name"] == name)).and_then(|asset| asset["browser_download_url"].as_str()).map(str::to_string)
    };
    let (Some(binary), Some(summed)) = (link(ASSET), link(&format!("{ASSET}.sha256"))) else {
        return Err(format!("release {tag} has no {ASSET}"));
    };
    let listed = String::from_utf8_lossy(&fetch(&summed, None)?).split_whitespace().next().unwrap_or("").to_ascii_lowercase();
    // Fetched beside the program, so it is put in place by a rename on the same disk.
    let folder = program.parent().ok_or("the program has no folder")?;
    let fresh: PathBuf = folder.join(".labdeck.new");
    let result = (|| {
        fetch(&binary, Some(&fresh))?;
        if sha256(&fresh)? != listed {
            return Err(format!("release {tag}: the program's SHA-256 is not the one listed"));
        }
        std::fs::set_permissions(&fresh, std::os::unix::fs::PermissionsExt::from_mode(0o755)).map_err(|e| e.to_string())?;
        // It has to run here and be the version it says.
        let said = Command::new(&fresh).arg("--version").output().map_err(|e| format!("the new program does not run: {e}"))?;
        let said = String::from_utf8_lossy(&said.stdout).trim().to_string();
        if said != format!("labdeck {offered}") {
            return Err(format!("the new program says '{said}', not labdeck {offered}"));
        }
        std::fs::copy(program, previous(program)).map_err(|e| format!("cannot keep the program that runs now: {e}"))?;
        std::fs::rename(&fresh, program).map_err(|e| format!("cannot replace {}: {e}", program.display()))
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&fresh);
        let _ = std::fs::remove_file(previous(program));
    }
    result.map(|()| Some(offered))
}

#[cfg(test)]
mod tests {
    use super::newer;

    #[test]
    fn only_a_later_version_is_newer() {
        assert!(newer("v1.1.0", "1.0.2"));
        assert!(newer("1.0.10", "1.0.9"));
        assert!(newer("v2.0.0", "1.9.9"));
        assert!(!newer("v1.0.2", "1.0.2"));
        assert!(!newer("v1.0.1", "1.0.2"));
        assert!(!newer("v1.1", "1.0.2"));
        assert!(!newer("nightly", "1.0.2"));
    }
}
