//! The slash commands and skills Claude Code would offer in a folder.
//!
//! Only file names and the `description` line of each file's front matter are read.

use std::collections::BTreeMap;
use std::io::Read;
use std::path::Path;

use serde::Serialize;

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct Command {
    pub name: String,
    pub description: String,
    pub source: &'static str,
}

/// Commands built into Claude Code that are worth typing from a phone.
const BUILTIN: &[(&str, &str)] = &[
    ("clear", "대화를 비우고 새로 시작"),
    ("compact", "대화를 요약해 줄이기"),
    ("context", "컨텍스트 사용량 보기"),
    ("cost", "쓴 토큰과 비용 보기"),
    ("help", "도움말"),
    ("model", "모델 바꾸기"),
    ("resume", "이전 대화 이어가기"),
    ("review", "변경 내용 리뷰"),
];

const MAX_COMMANDS: usize = 500;
/// How far above the working folder a project's `.claude` is looked for.
const MAX_PARENTS: usize = 8;

/// The `description` of a file's front matter, or nothing.
fn description(file: &Path) -> String {
    let mut head = vec![0u8; 4096];
    let read = std::fs::File::open(file).and_then(|mut f| f.read(&mut head)).unwrap_or(0);
    let head = String::from_utf8_lossy(&head[..read]);
    let mut lines = head.lines();
    if lines.next().map(str::trim) != Some("---") {
        return String::new();
    }
    while let Some(line) = lines.next() {
        if line.trim() == "---" {
            break;
        }
        if let Some(value) = line.strip_prefix("description:") {
            // `>` or `|`: the text is on the lines after it, further in.
            let folded = matches!(value.trim(), ">" | ">-" | ">+" | "|" | "|-" | "|+")
                .then(|| lines.by_ref().take_while(|line| line.starts_with(' ')).map(str::trim).collect::<Vec<_>>().join(" "));
            let value = folded.as_deref().unwrap_or(value).trim().trim_matches(|c| c == '"' || c == '\'');
            return value.chars().take(200).collect();
        }
    }
    String::new()
}

fn entries(dir: &Path) -> Vec<std::fs::DirEntry> {
    let mut found: Vec<_> = std::fs::read_dir(dir).map(|d| d.flatten().collect()).unwrap_or_default();
    found.sort_by_key(|e| e.file_name());
    found
}

type Found = BTreeMap<String, Command>;

fn add(found: &mut Found, name: String, file: &Path, source: &'static str) {
    if found.len() < MAX_COMMANDS {
        // The first place a name is found wins: a project's command hides the user's.
        found.entry(name.clone()).or_insert_with(|| Command { name, description: description(file), source });
    }
}

/// `commands/a.md` is `/a`; `commands/db/migrate.md` is `/db:migrate`.
fn commands_in(found: &mut Found, dir: &Path, prefix: &str, source: &'static str, depth: usize) {
    for entry in entries(dir) {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if path.is_dir() && depth < 3 {
            commands_in(found, &path, &format!("{prefix}{name}:"), source, depth + 1);
        } else if let Some(stem) = name.strip_suffix(".md") {
            add(found, format!("{prefix}{stem}"), &path, source);
        }
    }
}

fn skills_in(found: &mut Found, dir: &Path, prefix: &str, source: &'static str) {
    for entry in entries(dir) {
        let file = entry.path().join("SKILL.md");
        if file.is_file() {
            add(found, format!("{prefix}{}", entry.file_name().to_string_lossy()), &file, source);
        }
    }
}

/// `plugins/cache/<marketplace>/<plugin>/<version>/…`; the version changed last is the one in use.
fn plugins_in(found: &mut Found, cache: &Path) {
    for marketplace in entries(cache) {
        for plugin in entries(&marketplace.path()) {
            let modified = |e: &std::fs::DirEntry| e.metadata().and_then(|m| m.modified()).ok();
            let Some(version) = entries(&plugin.path()).into_iter().filter(|e| e.path().is_dir()).max_by_key(modified) else {
                continue;
            };
            let prefix = format!("{}:", plugin.file_name().to_string_lossy());
            skills_in(found, &version.path().join("skills"), &prefix, "plugin");
            commands_in(found, &version.path().join("commands"), &prefix, "plugin", 0);
        }
    }
}

/// Everything that can follow a slash for a session working in `cwd`, sorted by name.
pub fn find(claude_dir: &Path, cwd: Option<&Path>) -> Vec<Command> {
    let mut found = Found::new();
    if let Some(cwd) = cwd {
        for folder in cwd.ancestors().take(MAX_PARENTS) {
            let project = folder.join(".claude");
            if project != claude_dir {
                commands_in(&mut found, &project.join("commands"), "", "project", 0);
                skills_in(&mut found, &project.join("skills"), "", "project");
            }
        }
    }
    commands_in(&mut found, &claude_dir.join("commands"), "", "user", 0);
    skills_in(&mut found, &claude_dir.join("skills"), "", "user");
    plugins_in(&mut found, &claude_dir.join("plugins/cache"));
    for (name, text) in BUILTIN {
        found.entry(name.to_string()).or_insert_with(|| Command { name: name.to_string(), description: text.to_string(), source: "builtin" });
    }
    found.into_values().collect()
}
