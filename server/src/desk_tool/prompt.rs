//! The workspace's terminal: what stands there, and lines given to the program that reads it.

use std::collections::HashSet;
use std::io::Write;
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::process::Stdio;
use std::time::{Duration, Instant};

use super::act::QUIET;
use super::hands::Hands;
use super::{allowed, picture, Stop, Workspace, R};

/// Of a long output the agent gets this many lines from its start and its end.
const FIRST: usize = 15;
const LAST: usize = 20;
/// The kernel cuts longer lines for programs without a line editor.
const PLAIN_LINE: usize = 4000;

#[derive(Default)]
pub struct Terminal {
    /// Prompts seen, with every number in them as `#`.
    prompts: HashSet<String>,
    pub running: Option<Run>,
    /// What an asker had been shown of the terminal when a line of theirs was refused: whatever else
    /// they decided on it is refused too.
    pub refused: HashSet<Option<u64>>,
}

/// `run` or `answer`.
pub type Send = fn(&Workspace, &mut Terminal, &str, &dyn Hands, &dyn Fn() -> bool) -> R<()>;

/// A line given to the terminal, until its output is told.
#[derive(Clone)]
pub struct Run {
    /// The row of the prompt it was given at, counted from the start of the history.
    row: usize,
    prompt: String,
    lines: usize,
    raw: Option<PathBuf>,
    start: Instant,
}

/// How a line ended.
pub enum End {
    Prompt,
    /// A program reads something that is no prompt.
    Asks(String),
    Running,
}

#[derive(PartialEq, Clone)]
struct Screen {
    history: usize,
    full: bool,
    x: usize,
    y: usize,
    wide: usize,
    shell: u32,
    other_screen: bool,
    piped: bool,
    tty: String,
    lines: Vec<String>,
}

#[derive(PartialEq, Clone, Copy)]
enum Reads {
    Yes,
    No,
    /// The system does not tell.
    Unknown,
}

pub fn tmux(workspace: &Workspace, args: &[&str], input: Option<&str>) -> R<String> {
    // Without a name tmux would take a pane of its own choice.
    if workspace.pane.is_empty() {
        return Err(Stop::new("the workspace's terminal is closed"));
    }
    let mut command = std::process::Command::new(&workspace.tmux);
    command.env_remove("TMUX");
    if let Some(socket) = &workspace.tmux_socket {
        command.args(["-L", socket]);
    }
    command.args(args).stdout(Stdio::piped()).stderr(Stdio::piped()).stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() });
    let mut child = command.spawn()?;
    if let (Some(text), Some(mut stdin)) = (input, child.stdin.take()) {
        stdin.write_all(text.as_bytes())?;
    }
    let out = child.wait_with_output()?;
    if !out.status.success() {
        return Err(Stop::new(format!("the workspace's terminal does not answer: {}", String::from_utf8_lossy(&out.stderr).trim())));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn screen(workspace: &Workspace) -> R<Screen> {
    let format = "#{history_size} #{history_limit} #{cursor_x} #{cursor_y} #{pane_pid} #{alternate_on} #{pane_pipe} #{pane_width} #{pane_tty}";
    let out = tmux(workspace, &["display-message", "-p", "-t", &workspace.pane, format, ";", "capture-pane", "-p", "-N", "-t", &workspace.pane], None)?;
    let mut lines = out.lines().map(str::to_string);
    let first = lines.next().unwrap_or_default();
    let fields: Vec<&str> = first.split(' ').collect();
    let number = |i: usize| fields.get(i).and_then(|f| f.parse::<usize>().ok());
    match (number(0), number(1), number(2), number(3), number(4)) {
        (Some(history), Some(limit), Some(x), Some(y), Some(shell)) => Ok(Screen {
            history,
            // tmux drops a tenth at a time.
            full: history * 10 >= limit * 9,
            x,
            y,
            wide: number(7).unwrap_or(0),
            shell: shell as u32,
            other_screen: number(5) == Some(1),
            piped: number(6) == Some(1),
            tty: fields.get(8).unwrap_or(&"").to_string(),
            lines: lines.collect(),
        }),
        _ => Err(Stop::new("the workspace's terminal is closed")),
    }
}

impl Screen {
    fn row(&self) -> usize {
        self.history + self.y
    }

    /// The cursor's line, before and after the cursor.
    fn line(&self) -> (String, String) {
        let line = self.lines.get(self.y).map_or("", String::as_str);
        let mut column = 0;
        let split = line.char_indices().find(|(_, c)| {
            let here = column >= self.x;
            column += if wide(*c) { 2 } else { 1 };
            here
        });
        let (before, after) = line.split_at(split.map_or(line.len(), |(i, _)| i));
        (before.trim_end().to_string(), after.to_string())
    }

    /// The cursor's line as it was written, before and after the cursor: one that is longer than
    /// the terminal is wide goes over several rows.
    fn whole_line(&self, workspace: &Workspace) -> R<(String, String)> {
        let y = self.y.to_string();
        let joined = |from: &str, to: &str| tmux(workspace, &["capture-pane", "-p", "-J", "-S", from, "-E", to, "-t", &workspace.pane], None);
        let (to, from) = (joined("-200", &y)?, joined(&y, "-")?);
        let (to, from) = (to.lines().last().unwrap_or_default().trim_end(), from.lines().next().unwrap_or_default().trim_end());
        let row = self.lines.get(self.y).map_or("", |row| row.trim_end());
        let (before, after) = self.line();
        let start = to.strip_suffix(row).unwrap_or(to);
        let end = from.strip_prefix(row).unwrap_or(from);
        Ok((format!("{start}{before}").trim_end().to_string(), after + end))
    }

    /// Whether the terminal gives whole lines to the program (`ICANON`), and shows what is typed
    /// (`ECHO`).
    fn modes(&self) -> Option<(bool, bool)> {
        let tty = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NOCTTY | libc::O_NONBLOCK).open(&self.tty).ok()?;
        // SAFETY: termios is plain data, which the call fills in for an open terminal.
        let mut modes: libc::termios = unsafe { std::mem::zeroed() };
        (unsafe { libc::tcgetattr(tty.as_raw_fd(), &mut modes) } == 0).then_some((modes.c_lflag & libc::ICANON != 0, modes.c_lflag & libc::ECHO != 0))
    }

    /// Whether the program in front waits for something from the terminal.
    fn reads(&self) -> Reads {
        // A line editor takes the keys one by one.
        if self.modes().is_some_and(|(lines, _)| !lines) {
            return Reads::Yes;
        }
        let Some(front) = in_front(self.shell) else { return Reads::Unknown };
        let mut group = vec![front];
        let mut told = false;
        while let Some(pid) = group.pop() {
            let place = std::fs::read_to_string(format!("/proc/{pid}/wchan")).unwrap_or_default();
            if place == "wait_woken" || place == "n_tty_read" {
                return Reads::Yes;
            }
            told |= !place.is_empty() && place != "0";
            let children = std::fs::read_to_string(format!("/proc/{pid}/task/{pid}/children")).unwrap_or_default();
            group.extend(children.split_whitespace().filter_map(|pid| pid.parse::<u32>().ok()));
        }
        if told { Reads::No } else { Reads::Unknown }
    }
}

/// The process group in front in the terminal of this process.
fn in_front(shell: u32) -> Option<u32> {
    let stat = std::fs::read_to_string(format!("/proc/{shell}/stat")).ok()?;
    stat[stat.rfind(')')? + 1..].split_whitespace().nth(5)?.parse().ok()
}

fn wide(c: char) -> bool {
    matches!(c as u32, 0x1100..=0x115f | 0x2e80..=0xa4cf | 0xac00..=0xd7a3 | 0xf900..=0xfaff | 0xfe30..=0xfe6f | 0xff00..=0xff60 | 0xffe0..=0xffe6 | 0x1f300..=0x1faff | 0x20000..=0x3fffd)
}

/// How many columns a text takes.
fn width(text: &str) -> usize {
    text.chars().map(|c| if wide(c) { 2 } else { 1 }).sum()
}

/// `innovus 12>` and `innovus 13>` are one prompt.
fn general(prompt: &str) -> String {
    let mut out = String::new();
    for c in prompt.trim_end().chars() {
        if !c.is_ascii_digit() {
            out.push(c);
        } else if !out.ends_with('#') {
            out.push('#');
        }
    }
    out
}

const SIGNS: [char; 6] = ['$', '#', '%', '>', '❯', '»'];

/// What zsh is in the middle of, as its prompt for the rest says it: `cmdand dquote>`.
const OPEN: [&str; 32] = [
    "for", "while", "repeat", "select", "until", "if", "then", "else", "elif", "math", "cond", "cmdor", "cmdand", "pipe", "errpipe", "foreach", "case", "function", "subsh", "cursh", "array", "quote",
    "dquote", "bquote", "cmdsubst", "mathsubst", "elif-then", "heredoc", "heredocd", "brace", "braceparam", "always",
];

/// A prompt that asks for the rest of something begun: bash's `>`, zsh's `dquote>`, MySQL's `->`
/// and `'>`, PostgreSQL's `db(#` and `db-#`, SQLite's `...>`.
fn unfinished(before: &str) -> bool {
    let line = before.trim();
    let Some(start) = line.strip_suffix(['>', '#']) else { return false };
    let state = start.trim_end_matches(['*', '!', '?']);
    let word = line.ends_with('>') && start.split_whitespace().all(|word| OPEN.contains(&word));
    word || state == "/" || state.ends_with(['-', '\'', '"', '`', '(']) || state.ends_with('$') && line.ends_with('#') || start.ends_with("...")
}

/// A line that ends as prompts do, with no such sign and a gap before that: there something is
/// typed already.
fn like_a_prompt(before: &str, after: &str) -> bool {
    let before = before.trim_end();
    let Some(start) = before.strip_suffix(SIGNS) else { return false };
    let typed = start.trim_end_matches(SIGNS).char_indices().any(|(i, c)| SIGNS.contains(&c) && start[i + c.len_utf8()..].starts_with(' '));
    // Some shells write something at the right edge.
    !typed && !unfinished(before) && (after.trim().is_empty() || after.starts_with("  "))
}

impl Terminal {
    fn known(&self, before: &str) -> bool {
        self.prompts.contains(&general(before))
    }

    /// Whether a new line can be typed here, as far as the picture of the line tells.
    fn at_prompt(&self, before: &str, after: &str) -> bool {
        (self.known(before) && after.trim().is_empty()) || like_a_prompt(before, after)
    }
}

/// The last lines and what the terminal waits for.
pub fn shell(workspace: &Workspace, terminal: &std::sync::Mutex<Terminal>, lines: usize) -> R<String> {
    let screen = screen(workspace)?;
    let (before, after) = screen.whole_line(workspace)?;
    let from = format!("-{lines}");
    let all = tmux(workspace, &["capture-pane", "-p", "-J", "-S", &from, "-t", &workspace.pane], None)?;
    let all: Vec<&str> = all.trim_end().lines().collect();
    let state = if screen.other_screen {
        "[a full-screen program is open in the terminal]".to_string()
    } else if screen.modes() == Some((true, false)) {
        "[the terminal does not show what is typed, as for a password: only the owner can answer]".to_string()
    } else if screen.reads() == Reads::No {
        "[a program is running and does not read the terminal]".to_string()
    } else if super::lock(terminal).at_prompt(&before, &after) {
        "[the prompt waits]".to_string()
    } else {
        format!("[not at an empty prompt: {:?}]", format!("{before}{}", after.trim_end()))
    };
    Ok(format!("{}\n{state}", all[all.len().saturating_sub(lines)..].join("\n")))
}

/// Puts a line in at the prompt.
pub fn run(workspace: &Workspace, terminal: &mut Terminal, line: &str, hands: &dyn Hands, gone: &dyn Fn() -> bool) -> R<()> {
    let screen = open_line(workspace, hands)?;
    let (before, after) = screen.whole_line(workspace)?;
    // A line exactly as wide as the terminal looks as if the prompt after it belonged to it.
    let (row, rest) = screen.line();
    let edge = terminal.known(&row) && rest.trim().is_empty() && after.trim().is_empty();
    // zsh goes on in the next row without the terminal knowing that it is one line.
    let goes_on = screen.y > 0 && width(&screen.lines[screen.y - 1]) + 1 >= screen.wide;
    if !edge && (goes_on || !terminal.at_prompt(&before, &after)) {
        let line = format!("{before}{}", after.trim_end());
        if line.trim().is_empty() {
            // Something typed may be above that output, so not even Enter is sent.
            return Err(Stop::new("there is no prompt at the cursor: what a program in the background printed may have covered it. Nothing was sent. Ask the owner to press Enter in the terminal"));
        }
        return Err(Stop::new(format!(
            "the terminal is not at an empty prompt: {line:?}. Nothing was sent. If the owner has typed something there, leave it and tell them; if a program asks something, use `answer`"
        )));
    }
    let before = if edge { row } else { before };
    terminal.prompts.insert(general(&before));
    // Such a line gets a space at its end.
    let space = if !line.contains('\n') && screen.wide > 0 && (screen.x + width(line)).is_multiple_of(screen.wide) { " " } else { "" };
    send(workspace, terminal, &screen, &format!("{line}{space}"), hands, gone)
}

/// Answers a program that asks something in the terminal.
pub fn answer(workspace: &Workspace, terminal: &mut Terminal, text: &str, hands: &dyn Hands, gone: &dyn Fn() -> bool) -> R<()> {
    let screen = open_line(workspace, hands)?;
    let (before, after) = screen.whole_line(workspace)?;
    // A line half typed by the owner would be run by the answer's Enter.
    let prompt_first = before.char_indices().any(|(i, c)| SIGNS.contains(&c) && (terminal.known(&before[..i + c.len_utf8()]) || before[i + c.len_utf8()..].starts_with(' ')));
    if in_front(screen.shell) == Some(screen.shell) || prompt_first || terminal.at_prompt(&before, &after) {
        return Err(Stop::new(format!("nothing asks for an answer in the terminal: {:?}. Nothing was sent. For a command use `run`", format!("{before}{}", after.trim_end()))));
    }
    send(workspace, terminal, &screen, text, hands, gone)
}

fn open_line(workspace: &Workspace, hands: &dyn Hands) -> R<Screen> {
    let screen = screen(workspace)?;
    // A shell's own line editor has no echo either, but takes the keys one by one.
    if screen.modes() == Some((true, false)) {
        return Err(Stop::new("the terminal does not show what is typed, as for a password. Nothing was sent. Only the owner can answer that"));
    }
    if screen.other_screen {
        return Err(Stop::new("a full-screen program is open in the terminal. Nothing was sent"));
    }
    if screen.reads() == Reads::No {
        return Err(Stop::new("a program is running in the terminal and does not read it. Nothing was sent. `wait` waits for it"));
    }
    // Seen or not: a key can also have changed what the next ones do.
    if hands.begun().is_some_and(|front| in_front(screen.shell) == Some(front)) {
        return Err(Stop::new("the owner has typed something at this prompt and not ended it with Enter. Nothing was sent. Leave it, and tell them"));
    }
    Ok(screen)
}

fn send(workspace: &Workspace, terminal: &mut Terminal, screen: &Screen, text: &str, hands: &dyn Hands, gone: &dyn Fn() -> bool) -> R<()> {
    if text.chars().any(|c| c.is_control() && c != '\n' && c != '\t') {
        return Err(Stop::new("control characters cannot be sent to the terminal"));
    }
    if text.lines().any(|line| line.len() > PLAIN_LINE) {
        return Err(Stop::new(format!("a line is longer than {PLAIN_LINE} characters; write it to a file")));
    }
    // The whole output, for when it is longer than the terminal's history. Someone else's pipe
    // is left alone.
    let ours = terminal.running.as_ref().is_some_and(|run| run.raw.is_some());
    forget(workspace, terminal);
    let raw = match screen.piped && !ours {
        true => None,
        false => {
            let folder = workspace.folder.join("output");
            std::fs::create_dir_all(&folder)?;
            let path = folder.join(format!("{}.raw", picture::next_number(&folder)));
            super::private_file(&path)?;
            let quoted = path.display().to_string().replace('\'', r"'\''").replace('#', "##").replace('%', "%%");
            tmux(workspace, &["pipe-pane", "-t", &workspace.pane, &format!("exec cat >> '{quoted}'")], None)?;
            Some(path)
        }
    };
    let pane = &workspace.pane;
    // One tmux server has the buffers of all workspaces.
    let mut buffers = Buffers { workspace, names: Vec::new() };
    let mut commands = String::new();
    if !text.is_empty() {
        commands = format!("paste-buffer -p -d -b {} -t {pane} ; ", buffers.add(text)?);
    }
    commands += &format!("paste-buffer -d -b {} -t {pane} ; display-message -p sent", buffers.add("\n")?);
    // tmux looks and pastes in one go, so a key of the owner's cannot come between the two.
    // Pasted, the Enter also arrives while the owner scrolls back.
    let same = format!(
        "#{{==:#{{history_size}} #{{cursor_x}} #{{cursor_y}} #{{pane_pid}} #{{alternate_on}},{} {} {} {} {}}}",
        screen.history, screen.x, screen.y, screen.shell, u8::from(screen.other_screen)
    );
    let (modes, front) = (screen.modes(), in_front(screen.shell));
    terminal.running = Some(Run { row: screen.row(), prompt: screen.line().0, lines: text.split('\n').count(), raw, start: Instant::now() });
    let sent = {
        // A pause from here on waits until the line is sent; one before is seen.
        let _sending = hands.sending();
        allowed(hands, gone).and_then(|()| {
            let same_program = (screen.modes(), in_front(screen.shell)) == (modes, front);
            if hands.last_typed().is_some_and(|ago| ago < QUIET) || !same_program {
                return Ok(String::new());
            }
            tmux(workspace, &["if-shell", "-F", "-t", pane, &same, &commands], None)
        })
    };
    let stop = match sent {
        Ok(sent) if sent.trim() == "sent" => {
            buffers.names.clear();
            return Ok(());
        }
        Ok(_) => Stop::new("something was typed or printed in the terminal just now. Nothing was sent"),
        Err(stop) => stop,
    };
    forget(workspace, terminal);
    Err(stop)
}

/// Texts for the terminal, on their way through tmux. Those that were not pasted go with this.
struct Buffers<'a> {
    workspace: &'a Workspace,
    names: Vec<String>,
}

impl Buffers<'_> {
    fn add(&mut self, text: &str) -> R<&str> {
        self.names.push(format!("labdeck-{:016x}", rand::random::<u64>()));
        let name = &self.names[self.names.len() - 1];
        tmux(self.workspace, &["load-buffer", "-b", name, "-"], Some(text))?;
        Ok(name)
    }
}

impl Drop for Buffers<'_> {
    fn drop(&mut self) {
        for name in &self.names {
            let _ = tmux(self.workspace, &["delete-buffer", "-b", name], None);
        }
    }
}

pub fn forget(workspace: &Workspace, terminal: &mut Terminal) {
    if let Some(raw) = terminal.running.take().and_then(|run| run.raw) {
        let _ = tmux(workspace, &["pipe-pane", "-t", &workspace.pane], None);
        let _ = std::fs::remove_file(raw);
    }
}

/// A labdeck that was killed left the terminal being written down, and that would go on for ever.
pub fn forget_left(workspace: &Workspace) {
    for file in std::fs::read_dir(workspace.folder.join("output")).into_iter().flatten().flatten() {
        if file.path().extension().is_some_and(|kind| kind == "raw") {
            let _ = tmux(workspace, &["pipe-pane", "-t", &workspace.pane], None);
            let _ = std::fs::remove_file(file.path());
        }
    }
}

/// Waits for the prompt to come back after a line.
pub fn wait(workspace: &Workspace, terminal: &std::sync::Mutex<Terminal>, run: &Run, limit: Duration, gone: &dyn Fn() -> bool) -> R<End> {
    let start = Instant::now();
    let mut last: Option<Screen> = None;
    let mut since = Instant::now();
    loop {
        let now = screen(workspace)?;
        if last.as_ref() != Some(&now) {
            since = Instant::now();
        }
        let quiet = since.elapsed();
        let (before, after) = now.line();
        // The old prompt stands there until the line is taken in.
        let moved = now.row() != run.row || run.start.elapsed() > Duration::from_secs(1);
        if moved && quiet > Duration::from_millis(100) {
            let reads = now.reads();
            let mut terminal = super::lock(terminal);
            // Output without an end of line has the prompt behind it.
            let back = terminal.known(&before) || general(&before).ends_with(&general(&run.prompt));
            if reads != Reads::No && !now.other_screen && after.trim().is_empty() && back {
                return Ok(End::Prompt);
            }
            let whole = || now.whole_line(workspace).is_ok_and(|(before, after)| like_a_prompt(&before, &after));
            if quiet > Duration::from_secs(1) && reads != Reads::No && !now.other_screen && like_a_prompt(&before, &after) && whole() {
                terminal.prompts.insert(general(&before));
                return Ok(End::Prompt);
            }
            if quiet > Duration::from_secs(1) && reads == Reads::Yes {
                return Ok(End::Asks(if now.other_screen { "a full-screen program is open".into() } else { before }));
            }
        }
        if start.elapsed() > limit || gone() {
            return Ok(End::Running);
        }
        last = Some(now);
        std::thread::sleep(if start.elapsed() < Duration::from_secs(2) { Duration::from_millis(20) } else { Duration::from_millis(200) });
    }
}

/// The last line of the terminal that an extended regular expression finds; while something
/// runs, only in what it printed, for the line itself often names what is waited for.
pub fn find(workspace: &Workspace, run: Option<&Run>, pattern: &str) -> R<Option<String>> {
    let text = match run {
        Some(run) => {
            let lines = printed(workspace, run, &screen(workspace)?)?;
            lines[run.lines.min(lines.len())..].join("\n")
        }
        None => tmux(workspace, &["capture-pane", "-p", "-J", "-S", "-200", "-t", &workspace.pane], None)?,
    };
    let mut grep = std::process::Command::new("grep").args(["-E", "-e", pattern]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
    // It takes no more while nobody reads what it has found, so both are done at once. One that
    // refuses the pattern does not read.
    let (stdin, text) = (grep.stdin.take(), &text);
    let out = std::thread::scope(|both| {
        both.spawn(move || stdin.map(|mut stdin| stdin.write_all(text.as_bytes())));
        grep.wait_with_output()
    })?;
    if out.status.code() == Some(2) {
        return Err(Stop::new(format!("not a pattern: {}", String::from_utf8_lossy(&out.stderr).trim())));
    }
    Ok(String::from_utf8_lossy(&out.stdout).lines().last().map(str::to_string))
}

/// The lines of the terminal from the one the line was typed in to the cursor's.
fn printed(workspace: &Workspace, run: &Run, now: &Screen) -> R<Vec<String>> {
    match &run.raw {
        // The history is full: its first lines go, and rows have other numbers.
        Some(raw) if now.full && raw.exists() => Ok(plain(&String::from_utf8_lossy(&std::fs::read(raw)?))),
        _ => {
            let from = if now.row() < run.row { 0 } else { run.row as i64 - now.history as i64 };
            let out = tmux(workspace, &["capture-pane", "-p", "-J", "-S", &from.to_string(), "-E", &now.y.to_string(), "-t", &workspace.pane], None)?;
            Ok(out.lines().map(|line| line.trim_end().to_string()).collect())
        }
    }
}

/// What the line printed so far, shortened, with a file that has all of it.
pub fn output(workspace: &Workspace, terminal: &std::sync::Mutex<Terminal>, run: &Run, ended: bool) -> R<String> {
    let now = screen(workspace)?;
    let mut lines = printed(workspace, run, &now)?;
    if ended {
        let mut terminal = super::lock(terminal);
        // Unless another line was given since.
        if terminal.running.as_ref().is_some_and(|other| other.start == run.start) {
            forget(workspace, &mut terminal);
        }
    }
    if ended {
        // The new prompt, which may stand behind the last output.
        let prompt = now.line().0;
        if let Some(last) = lines.pop() {
            let start: String = last.chars().take(last.chars().count().saturating_sub(run.prompt.chars().count())).collect();
            if general(&prompt).len() > general(&run.prompt).len() && general(&prompt).ends_with(&general(&run.prompt)) && !start.is_empty() {
                lines.push(start);
            }
        }
    }
    lines.drain(..run.lines.min(lines.len()));
    while lines.last().is_some_and(String::is_empty) {
        lines.pop();
    }
    let count = lines.len();
    if count <= FIRST + LAST {
        return Ok(format!("{}\n[{count} lines]", lines.join("\n")).trim_start().to_string());
    }
    let folder = workspace.folder.join("output");
    std::fs::create_dir_all(&folder)?;
    let path = folder.join(format!("{}.txt", picture::next_number(&folder)));
    super::private_file(&path)?.write_all((lines.join("\n") + "\n").as_bytes())?;
    picture::keep_last(&folder);
    Ok(format!("{}\n... {} lines left out ...\n{}\n[{count} lines, all in {}]", lines[..FIRST].join("\n"), count - FIRST - LAST, lines[count - LAST..].join("\n"), path.display()))
}

/// What a program printed, as lines without colours and cursor moves. Of a line written over
/// itself the last state stays.
fn plain(raw: &str) -> Vec<String> {
    let mut text = String::new();
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\x1b' => match chars.next() {
                Some('[') => while chars.next().is_some_and(|c| !('@'..='~').contains(&c)) {},
                Some(']' | 'P' | '_' | '^') => {
                    while let Some(c) = chars.next() {
                        if c == '\x07' || (c == '\x1b' && chars.next_if_eq(&'\\').is_some()) {
                            break;
                        }
                    }
                }
                Some('(' | ')') => drop(chars.next()),
                _ => {}
            },
            '\x08' => drop(text.pop()),
            c if c.is_control() && !"\n\r\t".contains(c) => {}
            c => text.push(c),
        }
    }
    text.split('\n').map(|line| line.trim_end_matches('\r').rsplit('\r').next().unwrap_or_default().trim_end().to_string()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_with_something_typed_is_no_prompt() {
        for prompt in ["user@host:~/work$ ", "$", ">>> ", "innovus 12>", "% ", "[user@host dir]$ ", "❯ ", "(base) root@pod:/# "] {
            assert!(like_a_prompt(prompt, ""), "{prompt:?}");
        }
        assert!(like_a_prompt("~ ❯", "          12:01"));
        for unfinished in ["> ", "quote> ", "cmdand dquote> ", "for then> ", "    -> ", "'> ", "/*> ", "db(# ", "db-# ", "db-*# ", "db'> ", "   ...> "] {
            assert!(!like_a_prompt(unfinished, ""), "{unfinished:?}");
        }
        for prompt in ["db=# ", "db=*# ", "db=> ", "mysql> ", "sqlite> ", "[root@host a-b]# "] {
            assert!(like_a_prompt(prompt, ""), "{prompt:?}");
        }
        for (before, after) in [("user@host:~$ rm -rf", ""), ("user@host:~$ echo a >", ""), ("$ ", "ls"), ("Password:", ""), ("Continue? [y/n]", ""), ("> ", ""), ("innovus 3> puts >", ""), ("", "")] {
            assert!(!like_a_prompt(before, after), "{before:?}");
        }
        assert_eq!(general("innovus 12> "), general("innovus 7>"));
    }

    #[test]
    fn raw_output_becomes_lines() {
        let raw = "\x1b[?2004l\r\x1b[31mred\x1b[0m one\r\n 10%\r 100%\r\n\x1b]0;title\x07last\x1b(B";
        assert_eq!(plain(raw), ["red one", " 100%", "last"]);
    }
}
