//! Whether a Claude Code session is working or waiting for the user.

use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// Asked the user a question with choices.
    Question,
    /// Waiting for the user to allow a tool.
    Permission,
    /// Finished its turn.
    Done,
    Working,
}

impl State {
    pub fn as_str(self) -> &'static str {
        match self {
            State::Question => "question",
            State::Permission => "permission",
            State::Done => "done",
            State::Working => "working",
        }
    }

    /// In these states the terminal shows a menu, so pasted text would land in the menu.
    pub fn needs_terminal(self) -> bool {
        matches!(self, State::Question | State::Permission)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LastKind {
    Nothing,
    User,
    Assistant,
    Thinking,
    ToolPending,
    ToolDone,
    QuestionOpen,
    QuestionAnswered,
}

/// The last visible item of a conversation, reduced to what the state depends on.
#[derive(Debug, Clone, PartialEq)]
pub struct Last {
    pub kind: LastKind,
    /// One line for lists: the question, the tool, or the start of the answer.
    pub summary: String,
}

fn one_line(text: &str) -> String {
    let joined = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match joined.char_indices().nth(200) {
        Some((index, _)) => format!("{}…", &joined[..index]),
        None => joined,
    }
}

pub fn last_of(items: &[Value]) -> Last {
    let Some(item) = items.last() else { return Last { kind: LastKind::Nothing, summary: String::new() } };
    let text = |key: &str| item[key].as_str().unwrap_or("");
    let (kind, summary) = match text("kind") {
        "user" | "image" => (LastKind::User, String::new()),
        "assistant" => (LastKind::Assistant, one_line(text("text"))),
        "thinking" => (LastKind::Thinking, String::new()),
        "tool" if item["result"].is_null() => (LastKind::ToolPending, one_line(text("summary"))),
        "tool" => (LastKind::ToolDone, String::new()),
        "question" if item["answered"] == false => {
            (LastKind::QuestionOpen, one_line(item["prompts"][0]["question"].as_str().unwrap_or("")))
        }
        "question" => (LastKind::QuestionAnswered, String::new()),
        _ => (LastKind::Nothing, String::new()),
    };
    Last { kind, summary }
}

/// True when the bottom of the screen shows a numbered choice list, as Claude Code's
/// permission prompt does ("❯ 1. Yes", "  2. No, …").
pub fn has_menu(screen: &str) -> bool {
    let lines: Vec<&str> = screen.lines().filter(|l| !l.trim().is_empty()).collect();
    let tail = &lines[lines.len().saturating_sub(15)..];
    let numbered = |line: &str| {
        let text = line.trim_start().trim_start_matches('❯').trim_start();
        let digits = text.chars().take_while(|c| c.is_ascii_digit()).count();
        digits > 0 && digits <= 2 && text[digits..].starts_with(". ")
    };
    // The pointer has to sit on one of the choices: Claude Code's own input prompt is the
    // same glyph, and it is on screen under every numbered list in an answer.
    tail.iter().filter(|line| numbered(line)).count() >= 2
        && tail.iter().any(|l| l.trim_start().starts_with('❯') && numbered(l))
}

/// The mode Claude Code says it is in, read from the line under its input box.
pub fn mode(screen: &str) -> &'static str {
    let lines: Vec<&str> = screen.lines().filter(|l| !l.trim().is_empty()).collect();
    let tail = lines[lines.len().saturating_sub(6)..].join("\n").to_lowercase();
    [("plan mode on", "plan"), ("accept edits on", "accept"), ("auto mode on", "auto"), ("bypass permissions on", "bypass")]
        .into_iter()
        .find(|(says, _)| tail.contains(says))
        .map_or("default", |(_, mode)| mode)
}

/// What the session's own file says it waits for: "permission prompt", or "input needed" for a
/// question. The transcript has neither until it is answered (seen with Claude Code 2.1.357).
pub fn waiting(session_status: Option<&str>, waiting_for: Option<&str>) -> Option<State> {
    if session_status != Some("waiting") {
        return None;
    }
    match waiting_for {
        Some("permission prompt") => Some(State::Permission),
        Some("input needed") => Some(State::Question),
        _ => None,
    }
}

/// `quiet` is how many seconds ago the transcript was last written to.
pub fn decide(last: LastKind, quiet: i64, session_status: Option<&str>, screen_has_menu: bool) -> State {
    const SETTLED: i64 = 5;
    // A session that ended with its question open leaves it so in the transcript for ever.
    let left_open = session_status == Some("idle") && quiet > SETTLED && !screen_has_menu;
    if last == LastKind::QuestionOpen && !left_open {
        return State::Question;
    }
    if quiet <= SETTLED {
        return State::Working;
    }
    if last == LastKind::ToolPending {
        return if screen_has_menu { State::Permission } else { State::Working };
    }
    match session_status {
        Some("busy") | Some("shell") => State::Working,
        // The session says it is idle: whatever came last, its turn is over.
        Some(_) if last != LastKind::User || quiet > 30 => State::Done,
        Some(_) => State::Working,
        // No session file to ask, so only a finished answer counts.
        None if last == LastKind::Assistant => State::Done,
        None => State::Working,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_needs_two_numbered_lines_and_a_pointer() {
        assert!(has_menu("Do you want to proceed?\n❯ 1. Yes\n  2. No, and tell Claude what to do differently\n"));
        assert!(has_menu("  1. Yes\n❯ 2. Yes, and don't ask again\n  3. No\n\n"));
        assert!(!has_menu("1. first step\n2. second step\n"), "a numbered list in an answer is not a menu");
        assert!(!has_menu("❯ 1. Yes\n"));
        assert!(!has_menu("❯ ls\n1.5 MB\n2.5 MB\n"));
        assert!(!has_menu(""));
        assert!(!has_menu("1. first step\n2. second step\n\n❯ \n"), "a list above the input prompt is not a menu");
    }

    #[test]
    fn an_old_menu_scrolled_far_up_does_not_count() {
        let mut screen = String::from("❯ 1. Yes\n  2. No\n");
        for n in 0..20 {
            screen.push_str(&format!("output line {n}\n"));
        }
        assert!(!has_menu(&screen));
    }

    #[test]
    fn the_session_file_says_what_it_waits_for() {
        assert_eq!(waiting(Some("waiting"), Some("permission prompt")), Some(State::Permission));
        assert_eq!(waiting(Some("waiting"), Some("input needed")), Some(State::Question));
        assert_eq!(waiting(Some("waiting"), Some("something new")), None);
        assert_eq!(waiting(Some("waiting"), None), None);
        assert_eq!(waiting(Some("busy"), Some("input needed")), None, "what it waited for before");
    }

    #[test]
    fn decisions() {
        use LastKind::*;
        assert_eq!(decide(QuestionOpen, 0, Some("busy"), false), State::Question);
        assert_eq!(decide(QuestionOpen, 60, Some("idle"), true), State::Question);
        assert_eq!(decide(QuestionOpen, 60, Some("idle"), false), State::Done, "left by a session that ended");
        assert_eq!(decide(ToolPending, 10, Some("busy"), true), State::Permission);
        assert_eq!(decide(ToolPending, 10, Some("busy"), false), State::Working);
        assert_eq!(decide(ToolPending, 2, Some("busy"), true), State::Working);
        assert_eq!(decide(Assistant, 10, Some("idle"), false), State::Done);
        assert_eq!(decide(Assistant, 10, Some("busy"), false), State::Working);
        assert_eq!(decide(Assistant, 2, Some("idle"), false), State::Working);
        assert_eq!(decide(Assistant, 10, None, false), State::Done);
        assert_eq!(decide(ToolDone, 10, None, false), State::Working);
        assert_eq!(decide(User, 10, Some("idle"), false), State::Working);
        assert_eq!(decide(User, 60, Some("idle"), false), State::Done, "interrupted and left alone");
        assert_eq!(decide(Nothing, 60, Some("idle"), false), State::Done, "a fresh session waiting for its first prompt");
    }

    #[test]
    fn the_mode_is_what_the_line_under_the_input_says() {
        let screen = |footer: &str| format!("some answer\n\n────────\n❯ \n────────\n  {footer}\n");
        assert_eq!(mode(&screen("⏸ plan mode on (shift+tab to cycle)")), "plan");
        assert_eq!(mode(&screen("⏵⏵ accept edits on (shift+tab to cycle)")), "accept");
        assert_eq!(mode(&screen("⏵⏵ auto mode on (shift+tab to cycle) · 2 shells")), "auto");
        assert_eq!(mode(&screen("⏵⏵ bypass permissions on (shift+tab to cycle)")), "bypass");
        // A narrow pane leaves the hint out.
        assert_eq!(mode(&screen("⏸ plan mode on")), "plan");
        assert_eq!(mode(&screen("? for shortcuts")), "default");
        assert_eq!(mode(""), "default");
        // Only the bottom of the screen counts: an answer may talk about modes.
        let talk = format!("turn plan mode on (shift+tab to cycle) to try it\n{}", "more of the answer\n".repeat(12));
        assert_eq!(mode(&format!("{talk}❯ \n  ? for shortcuts\n")), "default");
    }
}
