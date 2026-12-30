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
        proc_start: start.parse().ok(),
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
    let (n, name) = text.strip_prefix('›').unwrap_or(text).trim_start().split_once(". ")?;
    if n.len() > 2 || n.starts_with('0') || !n.bytes().all(|c| c.is_ascii_digit()) || name.trim().is_empty() {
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

fn cursor(position: &str) -> Option<(usize, usize)> {
    let (x, y) = position.split_once(' ')?;
    Some((x.parse().ok()?, y.parse().ok()?))
}

// Read capture-pane -e. Only a faint placeholder is a hint. SGR 2 inside
// an RGB or indexed colour is a colour component, not the faint attribute.
fn input_style(screen: &str, row: usize) -> Option<(String, bool)> {
    let mut plain = String::with_capacity(screen.len());
    let (mut faint, mut hint) = (false, true);
    for (y, line) in screen.lines().enumerate() {
        for (i, part) in line.split('\x1b').enumerate() {
            let mut text = part;
            if i != 0 {
                let (sgr, rest) = part.strip_prefix('[')?.split_once('m')?;
                let mut codes = sgr.split(';');
                while let Some(code) = codes.next() {
                    match code {
                        "" | "0" | "22" => faint = false,
                        "2" => faint = true,
                        "38" | "48" | "58" => match codes.next()? {
                            "2" => { codes.nth(2)?; }
                            "5" => { codes.next()?; }
                            _ => return None,
                        },
                        _ => (),
                    }
                }
                text = rest;
            }
            if y == row && !faint && text.contains(|c| c != ' ' && c != '›') {
                hint = false;
            }
            plain.push_str(text);
        }
        plain.push('\n');
    }
    Some((plain, hint))
}

// A blank first line can still have a draft on the next line. Only a rule
// or the CLI status line, separated by padding, may follow the input.
fn ends_here(screen: &str, styled: &str, row: usize) -> bool {
    let mut below = screen.lines().skip(row + 1).map(str::trim_end);
    let Some(next) = below.next() else { return true };
    if !next.is_empty() && !(next.starts_with("──") && next.chars().all(|c| c == '─')) {
        return false;
    }
    let mut rest = below.map(str::trim_start).filter(|line| !line.is_empty());
    let Some(status) = rest.next() else { return true };
    // A narrow Codex pane can drop one or both hints and keep the warning counter.
    let shortcuts = |line: &str| {
        let (hints, warning) = line.split_once("⚠ ").map_or((line, None), |(s, w)| (s.trim_end(), Some(w)));
        if !matches!(hints, "" | "? for shortcuts" | "← for agents" | "← for agents · ? for shortcuts") {
            return false;
        }
        let Some(warning) = warning else { return !hints.is_empty() };
        let Some((count, label)) = warning.split_once(' ') else { return false };
        count.parse::<u32>().is_ok_and(|n| n > 0)
            && matches!(label, "warning · f2 to view" | "warnings · f2 to view")
    };
    let model = status.starts_with("gpt-") && status.contains(" · ");
    match rest.next() {
        None => model || shortcuts(status) || status.ends_with("% context left"),
        Some(line) => {
            // The colour TUI resets the input background instead of drawing the
            // horizontal rule. Plain text resembling a two-line footer isn't enough.
            let reset = styled.lines().nth(row + 2).is_some_and(|s| {
                s.strip_prefix("\x1b[39m").unwrap_or(s).starts_with("\x1b[49m")
            });
            (!next.is_empty() || reset) && model && shortcuts(line) && rest.next().is_none()
        }
    }
}

// Continuations start at least two columns in, even if the first line has
// scrolled off the pane. A › there belongs to the text, never to the gutter.
fn input_prompt(line: &str) -> bool {
    line.starts_with('›') || line.starts_with(" ›")
}

/// Home puts the cursor before a draft at exactly the same column as an empty input.
pub fn empty_input(styled: &str, position: &str) -> bool {
    let Some((col, row)) = cursor(position) else { return false };
    let Some((screen, hint)) = input_style(styled, row) else { return false };
    let Some(line) = screen.lines().nth(row).filter(|line| input_prompt(line)) else { return false };
    let prompt = line.trim_start_matches(' ');
    if col != line.len() - prompt.len() + 2 || !composer(&screen) || !ends_here(&screen, styled, row) {
        return false;
    }
    match prompt.trim_end_matches(' ') {
        "›" => true,
        "› Ask Codex to do anything" | "› Ask a follow-up question" => hint,
        _ => false,
    }
}

/// Called only after checking an empty composer and pasting once into the same agent.
pub fn pasted_input(styled: &str, position: &str, text: &str) -> bool {
    let Some((col, row)) = cursor(position) else { return false };
    let Some((screen, _)) = input_style(styled, row) else { return false };
    let lines: Vec<_> = screen.lines().collect();
    let Some(visible) = lines.get(..=row) else { return false };
    let Some(start) = visible.iter().rposition(|line| input_prompt(line)) else { return false };
    let first = visible[start].trim_start_matches(' ');
    let indent = visible[start].len() - first.len();
    let Some(last) = first.strip_prefix("› ") else { return false };
    if !ends_here(&screen, styled, row) { return false; }
    // Codex collapses a large paste into a single element. Its count is
    // Unicode scalar values, not UTF-8 bytes. No other text may accompany it.
    if start == row && last.starts_with("[Pasted Content ") {
        let count = text.chars().count();
        if count > 1_000 && last == format!("[Pasted Content {count} chars]") {
            return col == indent + 2 + last.len() && composer(&screen);
        }
    }
    let padding = " ".repeat(indent + 2);
    let rest = &visible[start + 1..];
    if matches_paste(last, rest, &padding, col, text, false) {
        return composer(&screen) || holds(&screen, text);
    }

    // Codex redraws › on the first *visible* row of a scrolled editor.
    // Require its full frame, a cursor on the last row and all visible text,
    // never just the last line. At full pane height it can omit the dim ↑.
    if start == 0 || rest.len() < 2 || row + 2 != lines.len() || text.chars().count() > 1_000 {
        return false;
    }
    let rule = lines[row + 1];
    if !rule.starts_with("──") || !rule.chars().all(|c| c == '─') || lines[start - 1] != rule {
        return false;
    }
    let top = if styled.lines().nth(start).is_some_and(|s| s.trim_end_matches("\x1b[0m").ends_with("\x1b[2m↑")) {
        last.strip_suffix('↑').unwrap_or(last).trim_end_matches(' ')
    } else if start == 1 {
        last
    } else {
        return false;
    };
    // A clipped first row can start at a hard break or inside a long wrapped
    // line. Do not accept a fragment cut from the middle of a short line.
    let width = rule.chars().count();
    let mut cells = 0;
    for (at, c) in text.char_indices() {
        // Two cells at the right edge are reserved for the scroll indicator.
        if at > 0 && (cells == 0 || cells + padding.len() + 2 >= width)
            && matches_paste(top, rest, &padding, col, &text[at..], true)
        {
            return true;
        }
        cells = if c == '\n' { 0 } else { cells + cell_width(c).unwrap_or(1) };
    }
    false
}

fn cell_width(c: char) -> Option<usize> {
    match c {
        ' '..='~' | '›' => Some(1),
        '가'..='힣' => Some(2),
        _ => None,
    }
}

fn matches_paste<'a>(mut last: &'a str, rest: &[&'a str], padding: &str, col: usize, text: &str, clipped: bool) -> bool {
    let Some(mut remaining) = text.strip_prefix(last) else { return false };
    let mut hidden_space = false;
    for &line in rest {
        let Some(part) = line.strip_prefix(padding).or_else(|| line.is_empty().then_some("")) else { return false };
        // A word wrap may hide a single separating space. Never trim the
        // message, indentation after a real newline, or an empty row.
        let rest = if let Some(rest) = remaining.strip_prefix('\n') {
            rest
        } else if part.is_empty() {
            return false;
        } else if remaining.starts_with(' ') && !last.is_empty()
            && !last.ends_with(char::is_whitespace) && !part.starts_with(char::is_whitespace)
        {
            hidden_space = true;
            &remaining[1..]
        } else {
            remaining
        };
        let Some(rest) = rest.strip_prefix(part) else { return false };
        last = part;
        remaining = rest;
    }
    // For clipped or word-wrapped input, require an exact end column.
    // Do not guess the width of combining marks or emoji.
    let at_end = match last.chars().try_fold(padding.len(), |x, c| Some(x + cell_width(c)?)) {
        Some(end) => col == end,
        None => !clipped && !hidden_space && col > padding.len(),
    };
    at_end && remaining.is_empty()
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
    if end + 1 != lines.len() || lines[end].contains('⌃') || lines[end].to_ascii_lowercase().contains("clear notes") {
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
            // Do not fold a second pointer or an incomplete option into another label.
            if line.starts_with('›') || line.trim_start_matches(|c: char| c.is_ascii_digit()) == "." {
                return None;
            }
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
    if choices.len() < 2
        || lines[start + 1..first].iter().any(|line| line.starts_with('›') || numbered(line).is_some())
        || lines[start..end].iter().any(|line| line.contains('…') || line.to_ascii_lowercase().contains("truncated"))
    {
        return None;
    }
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
    context.extend(lines[start + 1 + usize::from(question)..first].iter().map(|s| s.to_string()));
    if head.contains("following command") && !context.iter().any(|line| line.starts_with("$ ")) {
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
        assert!(empty_input("──\n› \n──", "2 1"));
        assert!(!empty_input("──\n› unanswered draft\n──", "16 1"));
        assert!(!empty_input("──\n› text\n──", "2 0"));
    }

    #[test]
    fn a_long_message_just_pasted_is_still_in_the_composer() {
        let text = (1..=20).map(|n| format!("{n}. step")).collect::<Vec<_>>().join("\n");
        let screen = format!("• Output\n──\n› {}\n──\n  gpt-5 · ~\n\n", text.replace('\n', "\n  "));
        assert!(holds(&screen, &text));
        assert!(pasted_input(&screen, "10 21", &text));
        assert!(!pasted_input(&screen, "10 21", &text.replace("15. step", "15. stop")));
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
    fn a_prompt_mark_in_a_continuation_is_part_of_the_draft() {
        assert!(!empty_input("› existing\n  › \n──", "4 1"));
        assert!(!empty_input("› existing\n\n  › \x1b[2mAsk a follow-up question\x1b[0m\n──", "4 2"));
        let screen = "› existing\n  › web\n──";
        assert!(!pasted_input(screen, "7 1", "web"));
        assert!(pasted_input(screen, "7 1", "existing\n› web"));
        // The first row of a tall draft may already be out of sight.
        assert!(!empty_input("  › \n──", "4 0"));
        assert!(!pasted_input("  › web\n──", "7 0", "web"));
        assert!(empty_input("› previous turn\n──\n \x1b[1m›\x1b[0m \n──", "3 2"));
    }

    #[test]
    fn a_soft_wrap_can_hide_only_one_space_between_words() {
        let screen = "› look at\n  the results\n\n  gpt-5 · ~";
        assert!(pasted_input(screen, "13 1", "look at the results"));
        assert!(pasted_input(screen, "13 1", "look at\nthe results"));
        for changed in [
            "look at  the results", "look at\tthe results", "look at\n the results",
            "look at the  results", "look at the result", "look at the results ",
        ] {
            assert!(!pasted_input(screen, "13 1", changed), "{changed:?}");
        }
        assert!(!pasted_input("› look at\n  \n  the results\n──", "13 2", "look at the results"));
        assert!(!pasted_input("› look at\n  the results\n  extra\n──", "13 1", "look at the results"));
        assert!(!pasted_input(screen, "12 1", "look at the results"));
        assert!(!pasted_input("› look at\n  e\u{301}\n──", "3 1", "look at e\u{301}"));
    }

    #[test]
    fn a_coloured_47_by_25_pane_wraps_hangul_at_a_space() {
        // Two prompt cells, 44 Hangul cells and a space fill the first row.
        let first = "한글".repeat(11);
        let screen = format!(
            "{}\x1b[1m›\x1b[0m {first}\n  결과 확인\n\n\x1b[39m\x1b[49m  gpt-5 default · ~\n  ⚠ 2 warnings · f2 to view",
            "\n".repeat(20),
        );
        assert!(pasted_input(&screen, "11 21", &format!("{first} 결과 확인")));
        assert!(!pasted_input(&screen, "6 21", &format!("{first} 결과 확인")));
        assert!(!pasted_input(&screen, "11 21", &format!("{first} 결과 변경")));
    }

    #[test]
    fn the_shortcuts_after_a_completed_turn_may_use_a_second_row() {
        let footer = "───\n  gpt-5 default · ~ · Check the first sample\n  ← for agents · ? for shortcuts      ⚠ 2 warnings · f2 to view";
        let before = format!("› \x1b[2mAsk Codex to do anything\x1b[0m\n{footer}");
        assert!(empty_input(&before, "2 0"));
        assert!(pasted_input(&format!("› reply\n{footer}"), "7 0", "reply"));
        let typing = footer.replace("← for agents · ? for shortcuts", "");
        assert!(pasted_input(&format!("› 두 번째 표본도 확인해 줘\n{typing}"), "26 0", "두 번째 표본도 확인해 줘"));
        assert!(!pasted_input(&format!("› reply\n{typing} more"), "7 0", "reply"));
        assert!(!pasted_input(&format!("› reply\n{}", typing.replace("⚠ 2", "⚠ unknown")), "7 0", "reply"));
        assert!(!empty_input(&before.replace("───", ""), "2 0"));
        assert!(!empty_input(&before.replace("← for agents", "new draft"), "2 0"));
        assert!(!empty_input(&format!("{before}\nextra"), "2 0"));
    }

    #[test]
    fn a_narrow_coloured_composer_ends_when_the_background_resets() {
        let footer = "\n\n\x1b[39m\x1b[49m  gpt-5 default · ~\n  ← for agents       ⚠ 2 warnings · f2 to view";
        let before = format!("› \x1b[2mAsk Codex to do anything\x1b[0m{footer}");
        assert!(empty_input(&before, "2 0"));
        assert!(!empty_input(&before.replace("\x1b[49m", ""), "2 0"));
        assert!(!empty_input(&before.replace("← for agents", "my draft"), "2 0"));
        let typing = footer.replace("← for agents", "");
        assert!(pasted_input(&format!("› reply{typing}"), "7 0", "reply"));
        assert!(!pasted_input(&format!("› reply\n  next{typing}"), "7 0", "reply"));
    }

    #[test]
    fn home_is_not_proof_of_an_empty_composer() {
        for hint in ["Ask Codex to do anything", "Ask a follow-up question"] {
            let styled = format!("\x1b[1m›\x1b[0m \x1b[2;48;2;2;10;20m{hint}\x1b[0m\n\n  gpt-5 · ~");
            assert!(empty_input(&styled, "2 0"));
            assert!(!empty_input(&styled, "3 0"));
            for style in ["", "\x1b[38;5;2m", "\x1b[48;2;0;2;2m", "\x1b[2;22m"] {
                assert!(!empty_input(&format!("› {style}{hint}"), "2 0"));
            }
            assert!(!empty_input(&format!("› \x1b[2m{hint} now"), "2 0"));
        }
        for draft in [
            "아직 작성 중", "Ask Codex", "\x1b[2mUnknown hint", "[Pasted Content 1234 chars]",
            "\n  second line", "\n\n  more text", "\n──\n› another prompt", "\n  ──my draft", "\n\n  notes · todo",
            "1. Yes\n  2. No\nPress enter to confirm or esc to cancel",
        ] {
            assert!(!empty_input(&format!("› {draft}"), "2 0"), "{draft}");
        }
    }

    #[test]
    fn enter_requires_the_visible_paste_without_any_other_draft() {
        assert!(pasted_input("› Check the first sample\n\n  gpt-5 · ~", "24 0", "Check the first sample"));
        assert!(pasted_input("\x1b[1m›\x1b[0m Check the first sample\n──\n  ? for shortcuts", "24 0", "Check the first sample"));
        assert!(pasted_input("› 두 번째 표본도 확인해 줘\n──", "26 0", "두 번째 표본도 확인해 줘"));
        assert!(pasted_input("› first\n  second\n──", "8 1", "first\nsecond"));
        assert!(pasted_input("› wrap\n  ped\n──", "5 1", "wrapped"));
        assert!(!pasted_input("› web", "2 0", "web"));
        assert!(!pasted_input("› 한글", "4 0", "한글"));
        assert!(!pasted_input("› web\n\n──", "2 1", "web"));
        for changed in [
            "› ", "› web and mine", "› my web", "› web\n  mine", "› web\n\n  another line",
            "› [Pasted Content 1000 chars]", "› web\nPress enter to confirm or esc to cancel",
        ] {
            assert!(!pasted_input(changed, "5 0", "web"), "{changed}");
        }
    }

    #[test]
    fn collapsed_pastes_require_the_exact_character_count_and_cursor() {
        let text = "한글abc".repeat(200) + "끝";
        let summary = "[Pasted Content 1001 chars]";
        let screen = format!("› \x1b[38;5;6m{summary}\x1b[39m\n──\n  gpt-5 · ~");
        assert!(pasted_input(&screen, "29 0", &text));
        assert!(!pasted_input(&screen, "28 0", &text));
        assert!(!pasted_input(&screen, "29 0", &(text.clone() + "a")));
        assert!(!pasted_input("› [Pasted Content 1000 chars]", "29 0", &"한".repeat(1000)));
        for changed in [
            format!("› {summary}x"), format!("› x{summary}"), format!("› {summary}\n  draft"),
            format!("› {summary}\n\nPress enter to confirm or esc to cancel"),
        ] {
            assert!(!pasted_input(&changed, "29 0", &text));
        }
    }

    #[test]
    fn a_scrolled_paste_needs_the_whole_visible_tail_and_editor_frame() {
        let text = "hidden\n항목 40\n  indented\n\n항목 42";
        let rule = "─".repeat(24);
        let pane = format!("{rule}\n› 항목 40\n    indented\n\n  항목 42\n{rule}");
        assert!(pasted_input(&pane, "9 4", text));
        let scrolled = format!("history\n{}", pane.replace("40", "40              \x1b[2m↑"));
        assert!(pasted_input(&scrolled, "9 5", text));
        assert!(!pasted_input(&scrolled, "8 5", text));
        assert!(!pasted_input(&scrolled, "9 5", "0123456789항목 40\n  indented\n\n항목 42"));
        assert!(!pasted_input(&scrolled, "9 5", "hidden\nextra 항목 40\n  indented\n\n항목 42"));
        for changed in [
            format!("history\n{pane}"), scrolled.replace("\x1b[2m", ""),
            scrolled.replace("40", "41"), scrolled.replace("    indented", "  indented"),
            scrolled.replace("\n\n", "\n  draft\n"), scrolled.replace('─', "-"),
            format!("{scrolled}\nPress enter to confirm or esc to cancel"),
        ] {
            assert!(!pasted_input(&changed, "9 5", text), "{changed}");
        }
    }

    #[test]
    fn only_complete_prompts_with_an_explicit_choice_are_actionable() {
        let prompt = "Would you like to run the following command?\n $ echo test\n› 1. Yes, proceed (y)\n  2. No (esc)\nPress enter to confirm or esc to cancel";
        let m = menu(prompt).unwrap();
        assert_eq!(m.context.last().unwrap(), "$ echo test");
        assert_eq!(m.at, At::Choice(1));
        assert!(!composer(prompt));
        assert!(menu(&prompt.replace("echo test", "echo …")).is_none());
        assert!(menu(&prompt.replace("$ echo test", "Reason: test")).is_none());
        assert!(menu(&prompt.replace("Yes, proceed", "Yes, always …")).is_none());
        assert!(menu(&prompt.replace("› 1.", "1. Earlier choice\n› 1.")).is_none());
        assert!(menu(&prompt.replace("2. No (esc)", "2.")).is_none());
        assert!(menu(&prompt.replace("2.", "3.")).is_none());
        assert!(menu(&prompt.replace("›", " ")).is_none());
        assert!(menu(&format!("{prompt}\n› Ask Codex")).is_none());
        let ask = "Question 1/2\nWhich file?\n  1. A\n› 2. B\ntab to add notes | enter to submit answer | esc to interrupt";
        assert_eq!(menu(ask).unwrap().at, At::Choice(2));
    }
}
