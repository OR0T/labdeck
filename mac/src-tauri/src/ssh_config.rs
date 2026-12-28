use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct SshHost {
    pub alias: String,
    pub hostname: Option<String>,
    pub user: Option<String>,
    pub port: Option<u16>,
    pub proxy_jump: Option<String>,
}

/// Reads concrete `Host` entries from the user's `~/.ssh/config` (and any `Include`d files).
pub fn read_default_ssh_hosts() -> Vec<SshHost> {
    #[cfg(windows)]
    let Some(home) = std::env::home_dir() else {
        return Vec::new();
    };
    #[cfg(not(windows))]
    let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else {
        return Vec::new();
    };
    let ssh_dir = home.join(".ssh");
    let config_path = ssh_dir.join("config");
    read_ssh_hosts_from_path(&config_path, &ssh_dir)
}

pub fn read_ssh_hosts_from_path(path: &Path, ssh_dir: &Path) -> Vec<SshHost> {
    let mut visited = HashSet::new();
    let mut order: Vec<String> = Vec::new();
    let mut hosts: HashMap<String, SshHost> = HashMap::new();
    parse_file(path, ssh_dir, &mut visited, &mut order, &mut hosts);
    order.into_iter().filter_map(|alias| hosts.remove(&alias)).collect()
}

fn parse_file(
    path: &Path,
    ssh_dir: &Path,
    visited: &mut HashSet<PathBuf>,
    order: &mut Vec<String>,
    hosts: &mut HashMap<String, SshHost>,
) {
    let canonical = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    if !visited.insert(canonical) {
        return;
    }
    let Ok(contents) = fs::read_to_string(path) else {
        return;
    };

    let mut active_aliases: Vec<String> = Vec::new();
    let mut in_match = false;

    for raw_line in contents.lines() {
        let line = strip_comment(raw_line).trim();
        if line.is_empty() {
            continue;
        }
        let Some((keyword, value)) = split_keyword_value(line) else {
            continue;
        };
        let kw = keyword.to_ascii_lowercase();

        match kw.as_str() {
            "include" => {
                for pattern in split_tokens(value) {
                    for included in expand_include(&pattern, ssh_dir) {
                        parse_file(&included, ssh_dir, visited, order, hosts);
                    }
                }
            }
            "match" => {
                in_match = true;
                active_aliases.clear();
            }
            "host" => {
                in_match = false;
                active_aliases.clear();
                for token in split_tokens(value) {
                    if is_concrete_alias(&token) {
                        if !hosts.contains_key(&token) {
                            order.push(token.clone());
                            hosts.insert(
                                token.clone(),
                                SshHost {
                                    alias: token.clone(),
                                    hostname: None,
                                    user: None,
                                    port: None,
                                    proxy_jump: None,
                                },
                            );
                        }
                        active_aliases.push(token);
                    }
                }
            }
            "hostname" if !in_match => {
                let val = unquote(value.trim());
                if !val.is_empty() {
                    for alias in &active_aliases {
                        if let Some(entry) = hosts.get_mut(alias) {
                            if entry.hostname.is_none() {
                                entry.hostname = Some(val.clone());
                            }
                        }
                    }
                }
            }
            "user" if !in_match => {
                let val = unquote(value.trim());
                if !val.is_empty() {
                    for alias in &active_aliases {
                        if let Some(entry) = hosts.get_mut(alias) {
                            if entry.user.is_none() {
                                entry.user = Some(val.clone());
                            }
                        }
                    }
                }
            }
            "port" if !in_match => {
                if let Ok(port) = unquote(value.trim()).parse::<u16>() {
                    for alias in &active_aliases {
                        if let Some(entry) = hosts.get_mut(alias) {
                            if entry.port.is_none() {
                                entry.port = Some(port);
                            }
                        }
                    }
                }
            }
            "proxyjump" if !in_match => {
                let val = unquote(value.trim());
                if !val.is_empty() && !val.eq_ignore_ascii_case("none") {
                    for alias in &active_aliases {
                        if let Some(entry) = hosts.get_mut(alias) {
                            if entry.proxy_jump.is_none() {
                                entry.proxy_jump = Some(val.clone());
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

fn is_concrete_alias(token: &str) -> bool {
    !token.is_empty()
        && !token.starts_with('!')
        && !token.contains('*')
        && !token.contains('?')
}

fn strip_comment(line: &str) -> &str {
    let mut in_quotes = false;
    for (idx, ch) in line.char_indices() {
        match ch {
            '"' => in_quotes = !in_quotes,
            '#' if !in_quotes => return &line[..idx],
            _ => {}
        }
    }
    line
}

fn split_keyword_value(line: &str) -> Option<(&str, &str)> {
    let idx = line.find(|c: char| c.is_ascii_whitespace() || c == '=')?;
    let keyword = &line[..idx];
    let rest = line[idx..].trim_start();
    let rest = rest.strip_prefix('=').unwrap_or(rest).trim_start();
    if keyword.is_empty() || rest.is_empty() {
        return None;
    }
    Some((keyword, rest))
}

fn split_tokens(input: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;

    for ch in input.chars() {
        match ch {
            '"' => in_quotes = !in_quotes,
            c if c.is_ascii_whitespace() && !in_quotes => {
                if !current.is_empty() {
                    tokens.push(std::mem::take(&mut current));
                }
            }
            c => current.push(c),
        }
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    tokens
}

fn unquote(s: &str) -> String {
    if s.len() >= 2 && s.starts_with('"') && s.ends_with('"') {
        s[1..s.len() - 1].to_string()
    } else {
        s.to_string()
    }
}

fn expand_include(pattern: &str, ssh_dir: &Path) -> Vec<PathBuf> {
    #[cfg(windows)]
    let expanded = match Path::new(pattern).strip_prefix("~") {
        Ok(path) => ssh_dir.parent().unwrap_or(ssh_dir).join(path),
        Err(_) => ssh_dir.join(pattern),
    };
    #[cfg(not(windows))]
    let expanded = if let Some(rest) = pattern.strip_prefix("~/") {
        if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
            home.join(rest)
        } else {
            PathBuf::from(pattern)
        }
    } else {
        let p = PathBuf::from(pattern);
        if p.is_absolute() {
            p
        } else {
            ssh_dir.join(p)
        }
    };

    let Some(file_name) = expanded.file_name().and_then(|s| s.to_str()) else {
        return Vec::new();
    };

    if !file_name.contains('*') && !file_name.contains('?') {
        return if expanded.is_file() { vec![expanded] } else { Vec::new() };
    }

    let Some(parent) = expanded.parent() else {
        return Vec::new();
    };
    let Ok(entries) = fs::read_dir(parent) else {
        return Vec::new();
    };

    let mut matched: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_file()
                && p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|name| glob_match(file_name, name))
        })
        .collect();
    matched.sort();
    matched
}

fn glob_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();
    let (mut pi, mut ti) = (0, 0);
    let (mut star, mut match_idx) = (None, 0);

    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            match_idx = ti;
            pi += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            match_idx += 1;
            ti = match_idx;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(name: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("labdeck_ssh_test_{name}_{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn parses_hosts_and_ignores_wildcards() {
        let dir = temp_dir("basic");
        let cfg = dir.join("config");
        fs::write(
            &cfg,
            r#"
# Global defaults
Host *
    ServerAliveInterval 60
    AddKeysToAgent yes

Host lab-gpu lab-gpu-alias
    HostName 10.0.0.42
    User researcher
    Port 2222
    ProxyJump bastion

Host *.internal !bad
    User ignored

Host bastion
    HostName=bastion.example.edu
    User=admin # inline comment
"#,
        )
        .unwrap();

        let hosts = read_ssh_hosts_from_path(&cfg, &dir);
        assert_eq!(hosts.len(), 3);
        assert_eq!(
            hosts[0],
            SshHost {
                alias: "lab-gpu".into(),
                hostname: Some("10.0.0.42".into()),
                user: Some("researcher".into()),
                port: Some(2222),
                proxy_jump: Some("bastion".into()),
            }
        );
        assert_eq!(hosts[1].alias, "lab-gpu-alias");
        assert_eq!(hosts[1].hostname.as_deref(), Some("10.0.0.42"));
        assert_eq!(
            hosts[2],
            SshHost {
                alias: "bastion".into(),
                hostname: Some("bastion.example.edu".into()),
                user: Some("admin".into()),
                port: None,
                proxy_jump: None,
            }
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    #[cfg(windows)]
    fn includes_from_the_user_profile_with_windows_separators() {
        let home = temp_dir("profile");
        let dir = home.join(".ssh");
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("config"), "Include \"~\\서버 목록\\*.conf\"\r\nInclude ~/.ssh/extra\r\n").unwrap();
        fs::create_dir(home.join("서버 목록")).unwrap();
        fs::write(home.join("서버 목록/a.conf"), "Host lab-a\r\n").unwrap();
        fs::write(dir.join("extra"), "Host lab-b\n").unwrap();
        let hosts = read_ssh_hosts_from_path(&dir.join("config"), &dir);
        let aliases: Vec<_> = hosts.iter().map(|h| h.alias.as_str()).collect();
        assert_eq!(aliases, ["lab-a", "lab-b"]);
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn resolves_include_globs() {
        let dir = temp_dir("include");
        let conf_d = dir.join("config.d");
        fs::create_dir_all(&conf_d).unwrap();
        fs::write(
            conf_d.join("01-lab.conf"),
            "Host server-a\n  HostName a.local\n  User alice\n",
        )
        .unwrap();
        fs::write(
            dir.join("config"),
            "Include config.d/*.conf\n\nHost server-b\n  HostName b.local\n",
        )
        .unwrap();

        let hosts = read_ssh_hosts_from_path(&dir.join("config"), &dir);
        let aliases: Vec<&str> = hosts.iter().map(|h| h.alias.as_str()).collect();
        assert_eq!(aliases, vec!["server-a", "server-b"]);

        let _ = fs::remove_dir_all(&dir);
    }
}
