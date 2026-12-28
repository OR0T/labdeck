//! Bind a Codex conversation to the foreground CLI, never to a folder's newest file.
//! The CLI may keep its open rollout in a separate app-server process. Neither a
//! node wrapper nor two terminals in the same directory should change that binding.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};

use super::locate::{self, Located, PaneProcess};
use super::menu::{At, Choice, Menu};
use super::status::{Last, LastKind, State};
use super::{reading, Info};
use crate::config::Config;

const MAX_PROCESSES: usize = 64;
const MAX_FDS: usize = 1024;
const MAX_META: u64 = 256 * 1024;

fn foreground(dir: &Path) -> Option<String> {
    use std::os::unix::fs::MetadataExt;
    // Check ownership before looking at arguments, also when running as root.
    if fs::metadata(dir).ok()?.uid() != unsafe { libc::geteuid() } { return None; }
    let stat = fs::read_to_string(dir.join("stat")).ok()?;
    let (name, rest) = stat.rsplit_once(')')?;
    if !name.ends_with("(codex") {
        return None;
    }
    let mut fields = rest.split_whitespace();
    let group = fields.nth(2)?;
    let tty = fields.nth(1)?;
    let front = fields.next()?;
    if tty == "0" || front != group {
        return None;
    }
    // Only a local interactive CLI. An exec/review command may also have a tty.
    let mut bytes = [0; 4096];
    let n = fs::File::open(dir.join("cmdline")).ok()?.read(&mut bytes).ok()?;
    // Only the start of a long line is read. A question that runs past it is still one, but options
    // that do may hide the actual command.
    let cut = n == bytes.len();
    let mut arguments = bytes[..n].strip_suffix(&[0]).or(cut.then_some(&bytes[..n]))?.split(|b| *b == 0).skip(1);
    let mut settled = !cut;
    while let Some(arg) = arguments.next() {
        match arg {
            b"exec" | b"e" | b"review" | b"app-server" | b"mcp" | b"mcp-server" | b"login" | b"logout" | b"update" | b"debug"
            | b"sandbox" | b"cloud" | b"apply" | b"a" | b"remote-control" | b"exec-server" | b"agents" | b"queue" | b"plugin"
            | b"completion" | b"doctor" | b"archive" | b"unarchive" | b"delete" | b"migrate-rollouts" | b"migrate-nfs-db"
            | b"features" | b"help" | b"--help" | b"-h" | b"--version" | b"-V" | b"--cloud" => return None,
            b"--" => {
                settled = true;
                break;
            }
            // Skip a separate value, even one called "exec". Attached values
            // (-sread-only and --sandbox=read-only) already occupy one argument.
            b"-c" | b"--config" | b"-C" | b"--cd" | b"-m" | b"--model" | b"-p" | b"--profile"
            | b"-s" | b"--sandbox" | b"-a" | b"--ask-for-approval" | b"-i" | b"--image" | b"--add-dir"
            | b"--enable" | b"--disable" | b"--local-provider" | b"--env" => {
                arguments.next()?;
            }
            _ if arg.starts_with(b"--remote") => return None,
            _ if !arg.starts_with(b"-") => {
                settled = true;
                break;
            }
            _ => (),
        }
    }
    if !settled {
        return None;
    }
    fields.nth(13).map(str::to_owned) // /proc stat field 22, starttime
}

#[test]
fn options_do_not_hide_a_noninteractive_codex_command() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("stat"), "42 (codex) S 1 42 42 12 42 0 0 0 0 0 0 0 0 0 20 0 1 0 123 0\n").unwrap();
    let chat = |args: &[&str]| {
        let line = std::iter::once("codex").chain(args.iter().copied()).map(|s| format!("{s}\0")).collect::<String>();
        std::fs::write(dir.path().join("cmdline"), line).unwrap();
        foreground(dir.path()).is_some()
    };
    for option in ["-s", "--sandbox", "-a", "--ask-for-approval", "--add-dir", "--image", "--enable", "--disable", "--local-provider"] {
        assert!(!chat(&[option, "read-only", "exec", "task"]), "{option}");
    }
    assert!(!chat(&["--sandbox=read-only", "-C", "/tmp", "e", "task"]));
    assert!(!chat(&["-sread-only", "review"]));
    assert!(!chat(&["--no-alt-screen", "--profile", "work", "app-server"]));
    assert!(!chat(&["--model", "gpt-5", "--remote=ws://host"]));
    assert!(!chat(&["-s"]));
    assert!(chat(&[]));
    assert!(chat(&["-s", "read-only", "--add-dir", "exec", "resume", "--last"]));
    assert!(chat(&["-p", "review", "explain this"]));
    assert!(chat(&["--", "exec"]));
    // A long first question is more than is read of the line; a long list of options hides what follows.
    let long = "a ".repeat(4096);
    assert!(chat(&["-s", "read-only", &long]));
    assert!(!chat(&["-c", &long, "exec", "task"]));
}

fn children(dir: &Path) -> Vec<u32> {
    // A Tokio worker can have spawned the app server.
    let mut out = Vec::new();
    for task in fs::read_dir(dir.join("task")).into_iter().flatten().flatten().take(256) {
        if let Ok(s) = fs::read_to_string(task.path().join("children")) {
            out.extend(
                s.split_whitespace()
                    .filter_map(|s| s.parse::<u32>().ok())
                    .take(MAX_PROCESSES - out.len()),
            );
        }
        if out.len() == MAX_PROCESSES {
            break;
        }
    }
    out
}

/// Search only the tree rooted at this tmux pane. A shell with a background
/// Codex is not a chat. Never walk a user's entire process tree per pane.
fn cli(proc: &Path, pane: &PaneProcess<'_>) -> Option<(u32, String)> {
    if !matches!(pane.command, "codex" | "node" | "nodejs") {
        return None;
    }
    let mut queue = vec![pane.pid];
    let mut match_ = None;
    let mut i = 0;
    while let Some(&pid) = queue.get(i) {
        i += 1;
        let dir = proc.join(pid.to_string());
        if let Some(start) = foreground(&dir) {
            if match_.is_some() {
                return None;
            }
            match_ = Some((pid, start));
        } else if i <= 8 {
            let children = children(&dir);
            if queue.len() + children.len() > MAX_PROCESSES {
                return None;
            }
            queue.extend(children);
        }
    }
    match_
}

fn rollout_id(path: &Path) -> Option<&str> {
    let name = path.file_name()?.to_str()?.strip_prefix("rollout-")?.strip_suffix(".jsonl")?;
    let id = name.get(20..)?;
    (name.as_bytes().get(19) == Some(&b'-') && locate::safe_id(id)).then_some(id)
}

fn primary(path: &Path) -> Option<bool> {
    let mut head = Vec::new();
    BufReader::new(reading::open(path).ok()?.take(MAX_META))
        .read_until(b'\n', &mut head)
        .ok()?;
    let value: serde_json::Value = serde_json::from_slice(&head).ok()?;
    let meta = &value["payload"];
    if value["type"] != "session_meta" || meta["id"].as_str()? != rollout_id(path)?.split('_').next()? {
        return None;
    }
    Some(meta["source"].get("subagent").is_none() && meta["source"] != "subagent")
}

/// Cut off unfinished subagents from earlier runs of a resumed conversation.
fn started(start: &str) -> i64 {
    let mut boot: libc::timespec = unsafe { std::mem::zeroed() };
    if unsafe { libc::clock_gettime(libc::CLOCK_BOOTTIME, &mut boot) } != 0 { return 0; }
    let ticks = unsafe { libc::sysconf(libc::_SC_CLK_TCK) }.max(1);
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    now.as_secs() as i64 - boot.tv_sec + start.parse::<i64>().unwrap_or_default() / ticks - 1
}

fn session(config: &Config, pid: u32, start: &str, cwd: &str) -> Option<Located> {
    let proc = &config.proc_dir;
    let dir = proc.join(pid.to_string());
    let mut owners = vec![pid];
    for child in children(&dir) {
        let path = proc.join(child.to_string());
        if fs::read_to_string(path.join("comm")).is_ok_and(|s| s.trim() == "codex") {
            owners.push(child);
        }
    }
    let sessions = config.account.join(".codex/sessions").canonicalize().ok();
    let mut paths = HashSet::new();
    for owner in owners {
        let files = fs::read_dir(proc.join(format!("{owner}/fd"))).ok()?;
        for (i, fd) in files.enumerate() {
            if i >= MAX_FDS {
                return None;
            }
            let Ok(path) = fs::read_link(fd.ok()?.path()) else { continue };
            if rollout_id(&path).is_none() {
                continue;
            }
            if !path.starts_with(sessions.as_ref()?) || path.canonicalize().ok()? != path || paths.len() >= 32 {
                return None;
            }
            paths.insert(path);
        }
    }
    let key = format!("{pid}-{start}");
    let (transcript, session_id) = if paths.is_empty() {
        (PathBuf::new(), format!("pending-{key}"))
    } else {
        let mut selected = None;
        for path in paths {
            if primary(&path)? {
                if selected.is_some() {
                    return None;
                }
                selected = Some(path);
            }
        }
        let path = selected?;
        let id = rollout_id(&path)?.to_owned();
        (path, id)
    };
    if foreground(&dir).as_deref()? != start {
        return None;
    }
    Some(Located {
        pid: Some(pid),
        process_id: Some(key),
        transcript,
        session_id,
        cwd: cwd.to_owned(),
        name: String::new(),
        started: started(start),
        background: 0,
        status_since: 0,
        status: None,
        waiting_for: None,
    })
}

pub(super) fn find(config: &Config, panes: &[PaneProcess<'_>], inside: &mut HashMap<u32, Located>, outside: Option<&mut Vec<Located>>) {
    let proc = &config.proc_dir;
    for pane in panes {
        if let Some((pid, start)) = cli(proc, pane) {
            inside.remove(&pane.pid);
            if let Some(found) = session(config, pid, &start, pane.path) {
                inside.insert(pane.pid, found);
            }
        }
    }
    // Only the Agents screen asks for sessions outside tmux.
    let Some(outside) = outside else { return };
    for entry in fs::read_dir(proc).into_iter().flatten().flatten() {
        let Some(pid) = entry.file_name().to_str().and_then(|s| s.parse::<u32>().ok()) else {
            continue;
        };
        let dir = entry.path();
        if !fs::read_to_string(dir.join("comm")).is_ok_and(|s| s.trim() == "codex") {
            continue;
        }
        if locate::pane_of(proc, pid, panes).is_some() {
            continue;
        }
        let Ok(cwd) = fs::read_link(dir.join("cwd")) else { continue };
        let Some(start) = foreground(&dir) else { continue };
        if let Some(found) = session(config, pid, &start, &cwd.to_string_lossy()) {
            if !found.transcript.as_os_str().is_empty() {
                outside.push(found);
            }
        }
    }
}

fn numbered(line: &str) -> Option<(bool, u32, &str)> {
    let text = line.trim_start();
    let pointed = text.starts_with('›');
    let (n, name) = text.trim_start_matches('›').trim_start().split_once(". ")?;
    if n.len() > 2 || name.trim().is_empty() {
        return None;
    }
    Some((pointed, n.parse().ok()?, name.trim()))
}

fn footer(screen: &str) -> String {
    screen
        .lines()
        .rev()
        .filter(|s| !s.trim().is_empty())
        .take_while(|s| !s.trim_start().starts_with('›') && !s.trim_start().starts_with("──"))
        .take(2)
        .map(str::trim)
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase()
}

fn submission(line: &str) -> bool {
    line.contains("enter to submit answer") || line.contains("enter to submit all")
}

fn approval(line: &str) -> bool {
    line.contains("enter to confirm") && line.contains("to cancel")
}

pub fn empty_input(screen: &str, position: &str) -> bool {
    let Some((col, row)) = position.split_once(' ') else { return false };
    let Some(line) = row.parse::<usize>().ok().and_then(|y| screen.lines().nth(y)) else { return false };
    let start = line.len() - line.trim_start().len();
    line.trim_start().starts_with('›') && col.parse::<usize>().ok() == Some(start + 2) && composer(screen)
}

/// Only paste into a visible composer. A permission, login, picker or unseen
/// screen stays in the terminal. A pasted message itself may be a numbered list.
pub fn composer(screen: &str) -> bool {
    let tail = footer(screen);
    if tail.contains("to cancel") || tail.contains("to submit") || tail.contains("to confirm") || tail.contains("to add notes") {
        return false;
    }
    for line in screen.lines().rev().filter(|s| !s.trim().is_empty()).take(12) {
        let line = line.trim_start();
        if line.starts_with('›') {
            return numbered(line).is_none() || !screen.lines().rev().take(12).any(|s| numbered(s).is_some_and(|(p, _, _)| !p));
        }
    }
    false
}

/// Whether the composer holds the message just pasted, which may be taller than `composer` looks.
pub fn holds(screen: &str, text: &str) -> bool {
    let last = screen.lines().rev().find(|s| !s.trim().is_empty()).unwrap_or_default().to_ascii_lowercase();
    if approval(&last) || submission(&last) {
        return false;
    }
    let first = text.lines().next().unwrap_or_default().trim();
    let shown = screen.lines().rev().find_map(|line| line.trim_start().strip_prefix('›')).unwrap_or_default().trim();
    // A long line is shown as far as it fits.
    !shown.is_empty() && first.starts_with(shown)
}

/// Codex shows the question or command above a numbered list, and the usable
/// keys underneath. Keep every context line when comparing a stale answer.
/// Custom bindings, text fields and clipped lists stay in the terminal.
pub fn menu(screen: &str) -> Option<Menu> {
    let lines: Vec<_> = screen.lines().map(str::trim).filter(|s| !s.is_empty()).collect();
    let end = lines.iter().rposition(|line| {
        let l = line.to_ascii_lowercase();
        approval(&l) || submission(&l)
    })?;
    if end + 1 != lines.len() || lines[end].contains("⌃") || lines[end].contains("clear notes") {
        return None;
    }
    let first = lines[..end].iter().rposition(|line| matches!(numbered(line), Some((_, 1, _))))?;
    let mut choices: Vec<Choice> = Vec::new();
    let mut at = None;
    for &line in &lines[first..end] {
        if let Some((pointed, number, text)) = numbered(line) {
            if number as usize != choices.len() + 1 {
                return None;
            }
            if pointed && at.replace(At::Choice(number)).is_some() {
                return None;
            }
            choices.push(Choice {
                number,
                label: text.into(),
                hint: String::new(),
                checked: None,
                typed: false,
                chosen: false,
            });
        } else {
            let choice = choices.last_mut()?;
            choice.label.push(' ');
            choice.label.push_str(line);
        }
    }
    let start = lines[..first].iter().rposition(|line| {
        line.starts_with("Would you like to ")
            || line.starts_with("Do you want to ")
            || line.starts_with("Question ")
            || line.starts_with("Implement this plan")
    })?;
    let head = lines[start];
    let question = head.starts_with("Question ");
    if question != submission(&lines[end].to_ascii_lowercase()) {
        return None;
    }
    let title = if question {
        lines.get(start + 1).copied().filter(|_| first > start + 1)?
    } else {
        head
    };
    let mut context = vec![head.to_string()];
    context.extend(lines[start + 1..first].iter().filter(|line| **line != title).map(|s| s.to_string()));
    if !question
        && (context.iter().any(|s| s.contains("…") || s.contains("truncated")) || (head.contains("following command") && context.len() < 2))
    {
        return None;
    }
    Some(Menu {
        title: title.into(),
        context,
        choices,
        next: false,
        last: true,
        ask: None,
        switch: false,
        at: at?,
        field: false,
    })
}

pub(super) fn judge(located: Located, last: Last, modified: i64, screen: &str) -> Info {
    let tail = footer(screen);
    let prompt = menu(screen);
    let state = if approval(&tail) {
        State::Permission
    } else if submission(&tail)
        || tail.contains("to submit")
        || tail.contains("to cancel")
        || last.kind == LastKind::QuestionOpen && !composer(screen)
    {
        State::Question
    } else if matches!(last.kind, LastKind::Nothing | LastKind::Assistant) {
        State::Done
    } else {
        State::Working
    };
    let summary = prompt.map_or(last.summary, |m| m.title);
    let plan = summary.starts_with("Implement this plan");
    Info {
        located,
        state,
        summary,
        plan,
        since: modified,
    }
}

pub fn commands() -> Vec<super::commands::Command> {
    [
        ("compact", "대화 요약"),
        ("diff", "변경 내용 보기"),
        ("fork", "이 대화에서 분기"),
        ("mcp", "연결한 도구 보기"),
        ("model", "모델과 추론 수준"),
        ("new", "새 대화"),
        ("permissions", "권한 설정"),
        ("plan", "계획 모드"),
        ("resume", "이전 대화 이어가기"),
        ("review", "변경 내용 리뷰"),
        ("skills", "스킬 보기"),
        ("status", "현재 설정과 사용량"),
    ]
    .into_iter()
    .map(|(name, description)| super::commands::Command {
        name: name.into(),
        description: description.into(),
        source: "builtin",
    })
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_composer_accepts_a_paste() {
        assert!(composer(
            "• Output\n1. text\n2. text\n──\n› Ask Codex to do anything\n──\n  gpt-5 · ~\n"
        ));
        assert!(!composer("› 1. Yes\n  2. No\nEsc to cancel"));
        assert!(!composer(
            "› Type your answer (optional)\nenter to submit answer | esc to interrupt"
        ));
        assert!(!composer("Choose a model\n› 1. test\n  2. test2"));
        assert!(!composer("$ "));
        assert!(composer("› how to cancel this?\n──\ngpt-5 · ~"));
        assert!(empty_input("──\n› Ask Codex\n──", "2 1"));
        assert!(!empty_input("──\n› unanswered draft\n──", "16 1"));
        assert!(!empty_input("──\n› text\n──", "2 0"));
    }

    #[test]
    fn a_long_message_just_pasted_is_still_in_the_composer() {
        let text = (1..=20).map(|n| format!("{n}. step")).collect::<Vec<_>>().join("\n");
        let screen = format!("• Output\n──\n› {}\n──\n  gpt-5 · ~\n\n", text.replace('\n', "\n  "));
        assert!(holds(&screen, &text));
        // Wrapped after its first words, as on a narrow pane.
        assert!(holds("› look at\n  the results\n  gpt-5 · ~", "look at the results"));
        assert!(!holds(&screen, "another message"));
        assert!(!holds(&screen, ""));
        assert!(!holds("$ ", &text));
        let prompt = "› 1. Yes\n  2. No\nPress enter to confirm or esc to cancel";
        assert!(!holds(prompt, "1. Yes"));
        assert!(!holds(&format!("› {text}\n• Ran it\n{prompt}"), &text));
    }

    #[test]
    fn only_complete_prompts_with_an_explicit_choice_are_actionable() {
        let prompt = "Would you like to run the following command?\n $ echo test\n› 1. Yes, proceed (y)\n  2. No (esc)\nPress enter to confirm or esc to cancel";
        let m = menu(prompt).unwrap();
        assert_eq!(m.context.last().unwrap(), "$ echo test");
        assert_eq!(m.at, At::Choice(1));
        assert!(!composer(prompt));
        assert!(menu(&prompt.replace("echo test", "echo …")).is_none());
        assert!(menu(&prompt.replace("2.", "3.")).is_none());
        assert!(menu(&prompt.replace("›", " ")).is_none());
        assert!(menu(&format!("{prompt}\n› Ask Codex")).is_none());
        let ask = "Question 1/2\nWhich file?\n  1. A\n› 2. B\ntab to add notes | enter to submit answer | esc to interrupt";
        assert_eq!(menu(ask).unwrap().at, At::Choice(2));
    }
}
