//! Which xpra there is on this machine, and whether it works.

use std::path::{Path, PathBuf};
use std::process::Stdio;

use serde::{Deserialize, Serialize};

use crate::config::{self, Config};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct XpraAvailability {
    pub available: bool,
    pub path: Option<String>,
    pub version: Option<String>,
    pub major: Option<u32>,
    pub html_dir: Option<String>,
    pub reason: Option<String>,
    pub install_hint: Option<String>,
}

/// Parse `xpra v6.2.2-r0M` or `xpra v5.1.4` into `(major, minor, patch)`.
pub fn parse_xpra_version(text: &str) -> Option<(u32, u32, u32)> {
    let token = text
        .split_whitespace()
        .find(|part| part.starts_with('v') && part.as_bytes().get(1).is_some_and(u8::is_ascii_digit))
        .or_else(|| text.split_whitespace().find(|part| part.as_bytes().first().is_some_and(u8::is_ascii_digit)))?;
    let trimmed = token.trim_start_matches('v');
    let numeric: String = trimmed.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
    let mut parts = numeric.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next().and_then(|p| p.parse().ok()).unwrap_or(0);
    let patch = parts.next().and_then(|p| p.parse().ok()).unwrap_or(0);
    Some((major, minor, patch))
}

/// Check if an xpra binary is actually usable (version >= 5.0 and passes a quick Python import
/// sanity check on Python 3.8 hosts where Ubuntu focal's xpra 5.1.4 crashes with `list[int]`).
fn probe_candidate(bin: &Path, html_dir: Option<&Path>) -> XpraAvailability {
    let install_hint = "micromamba create -n xpra -c conda-forge xpra=6.2.2 또는 xpra 5.0+ (Python 3.9+)와 xpra-html5를 설치한 뒤 ~/.config/labdeck/config.toml에 xpra 경로를 지정해 주세요.".to_string();
    let out = match std::process::Command::new(bin)
        .arg("--version")
        .env_remove("DISPLAY")
        .env_remove("LD_LIBRARY_PATH")
        .stdin(Stdio::null())
        .output()
    {
        Ok(out) if out.status.success() => out,
        Ok(out) => {
            let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
            return XpraAvailability {
                available: false,
                path: Some(bin.display().to_string()),
                version: None,
                major: None,
                html_dir: html_dir.map(|p| p.display().to_string()),
                reason: Some(if err.is_empty() { "xpra를 실행할 수 없습니다.".into() } else { err }),
                install_hint: Some(install_hint),
            };
        }
        Err(e) => {
            return XpraAvailability {
                available: false,
                path: Some(bin.display().to_string()),
                version: None,
                major: None,
                html_dir: html_dir.map(|p| p.display().to_string()),
                reason: Some(format!("xpra를 실행할 수 없습니다: {e}")),
                install_hint: Some(install_hint),
            };
        }
    };
    let ver_str = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let Some((major, minor, patch)) = parse_xpra_version(&ver_str) else {
        return XpraAvailability {
            available: false,
            path: Some(bin.display().to_string()),
            version: Some(ver_str),
            major: None,
            html_dir: html_dir.map(|p| p.display().to_string()),
            reason: Some("xpra 버전을 읽지 못했습니다.".into()),
            install_hint: Some(install_hint),
        };
    };
    if major < 5 {
        return XpraAvailability {
            available: false,
            path: Some(bin.display().to_string()),
            version: Some(format!("{major}.{minor}.{patch}")),
            major: Some(major),
            html_dir: html_dir.map(|p| p.display().to_string()),
            reason: Some(format!("xpra {major}.{minor}.{patch}은 너무 오래되었습니다. 5.0 이상이 필요합니다.")),
            install_hint: Some(install_hint),
        };
    }
    // On Ubuntu 20.04, system `/usr/bin/xpra` 5.1.4 runs under Python 3.8 and crashes on
    // `xpra.x11.server_keyboard_config` (`TypeError: 'type' object is not subscriptable`).
    // Detect that early so we fall back to another installed xpra or report clearly.
    if major == 5 && bin == Path::new("/usr/bin/xpra") {
        let py_ok = std::process::Command::new("/usr/bin/python3")
            .args(["-c", "import xpra.x11.server_keyboard_config"])
            .env_remove("DISPLAY")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
        if !py_ok {
            return XpraAvailability {
                available: false,
                path: Some(bin.display().to_string()),
                version: Some(format!("{major}.{minor}.{patch}")),
                major: Some(major),
                html_dir: html_dir.map(|p| p.display().to_string()),
                reason: Some("시스템 /usr/bin/xpra(5.1.4)가 Python 3.8 호환 오류로 시작되지 않습니다.".into()),
                install_hint: Some(install_hint),
            };
        }
    }
    if html_dir.is_none() {
        return XpraAvailability {
            available: false,
            path: Some(bin.display().to_string()),
            version: Some(format!("{major}.{minor}.{patch}")),
            major: Some(major),
            html_dir: None,
            reason: Some("xpra-html5 웹 클라이언트(/usr/share/xpra/www)가 설치되어 있지 않습니다.".into()),
            install_hint: Some("xpra-html5 패키지를 설치하거나 LABDECK_XPRA_HTML 경로를 지정해 주세요.".into()),
        };
    }
    XpraAvailability {
        available: true,
        path: Some(bin.display().to_string()),
        version: Some(format!("{major}.{minor}.{patch}")),
        major: Some(major),
        html_dir: html_dir.map(|p| p.display().to_string()),
        reason: None,
        install_hint: None,
    }
}

/// Looks for an xpra that works here.
pub(super) fn probe(config: &Config) -> XpraAvailability {
    let install_hint = "micromamba create -n xpra -c conda-forge xpra=6.2.2 또는 xpra 5.0+와 xpra-html5를 설치한 뒤 ~/.config/labdeck/config.toml에 xpra 경로를 적어 주세요.".to_string();
    let candidates: Vec<PathBuf> = if let Some(bin) = &config.xpra {
        let mut list = vec![bin.clone()];
        // Only fall back automatically when the default system binary was picked and is broken.
        if bin == Path::new("/usr/bin/xpra") && std::env::var_os("LABDECK_XPRA").is_none() {
            for other in config::xpra_candidates(None, &config.account) {
                if !list.contains(&other) {
                    list.push(other);
                }
            }
        }
        list
    } else {
        Vec::new()
    };
    if candidates.is_empty() {
        return XpraAvailability {
            available: false,
            path: None,
            version: None,
            major: None,
            html_dir: config.xpra_html.as_ref().map(|p| p.display().to_string()),
            reason: Some("서버에 xpra가 설치되어 있지 않습니다.".into()),
            install_hint: Some(install_hint),
        };
    }
    let mut last_failure: Option<XpraAvailability> = None;
    for bin in candidates {
        let html = config.xpra_html.clone().or_else(|| config::find_xpra_html(Some(&bin)));
        let res = probe_candidate(&bin, html.as_deref());
        if res.available {
            return res;
        }
        last_failure = Some(res);
    }
    last_failure.unwrap_or(XpraAvailability {
        available: false,
        path: None,
        version: None,
        major: None,
        html_dir: None,
        reason: Some("사용할 수 있는 xpra를 찾지 못했습니다.".into()),
        install_hint: Some(install_hint),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_xpra_versions() {
        assert_eq!(parse_xpra_version("xpra v6.2.2-r0M\n"), Some((6, 2, 2)));
        assert_eq!(parse_xpra_version("xpra v5.1.4-r0"), Some((5, 1, 4)));
        assert_eq!(parse_xpra_version("xpra v4.3"), Some((4, 3, 0)));
        assert_eq!(parse_xpra_version("not xpra"), None);
    }
}
