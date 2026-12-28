//! tmux's prefix keys, pressed in labdeck: what a key is bound to in the user's own table,
//! and running it as if a terminal attached to the session had typed it.

use super::ids::{PaneId, SessionId};
use super::{Result, Tmux, TmuxError};

/// One line of `list-keys -T prefix`.
#[derive(Debug, PartialEq)]
pub struct Binding {
    /// Bound with `-r`: may be pressed again without the prefix.
    pub repeat: bool,
    pub command: String,
}

/// What labdeck does with a binding.
#[derive(Debug, PartialEq)]
pub enum Kind {
    /// tmux runs it.
    Run,
    /// Numbers on the panes.
    Panes,
    /// Back to the list of sessions and windows.
    Leave,
    /// Asks first; holds the command that follows a yes.
    Confirm(String),
    /// Needs a screen that only an attached terminal has.
    Unsupported,
}

/// The prefix keys, as tmux names them.
pub async fn keys(tmux: &Tmux) -> Result<Vec<String>> {
    let mut keys = Vec::new();
    for option in ["prefix", "prefix2"] {
        let key = tmux.run(&["show-options", "-gv", option]).await?.trim().to_string();
        if !key.is_empty() && key != "None" {
            keys.push(key);
        }
    }
    Ok(keys)
}

/// The key as the table prints it: `\"` for `"`, `\;` for `;`.
fn printed(key: &str) -> &str {
    key.strip_prefix('\\').filter(|rest| rest.chars().count() == 1).unwrap_or(key)
}

/// Finds `key` in the output of `list-keys -T prefix`.
pub fn find(table: &str, key: &str) -> Option<Binding> {
    table.lines().find_map(|line| {
        let mut rest = line.strip_prefix("bind-key")?.trim_start();
        let repeat = rest.starts_with("-r ");
        if repeat {
            rest = rest[2..].trim_start();
        }
        let rest = rest.strip_prefix("-T")?.trim_start().strip_prefix("prefix")?.trim_start();
        let (bound, command) = rest.split_once(char::is_whitespace)?;
        (printed(bound) == key).then(|| Binding { repeat, command: command.trim().to_string() })
    })
}

/// The commands of a binding, as tmux prints several: `one \; two`.
fn commands(command: &str) -> impl Iterator<Item = &str> {
    command.split(" \\; ").map(str::trim)
}

const LEAVE: [&str; 4] = ["detach-client", "choose-tree", "choose-window", "choose-session"];
const SCREEN: [&str; 14] = [
    "command-prompt", "copy-mode", "display-menu", "display-popup", "clock-mode", "choose-buffer", "choose-client", "customize-mode", "list-keys",
    "show-messages", "suspend-client", "lock-server", "lock-session", "lock-client",
];

/// The words of a command line, with quotes and backslashes taken off.
fn words(line: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word: Option<String> = None;
    let mut quote = None;
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (None, '"' | '\'') => {
                quote = Some(c);
                word.get_or_insert_default();
            }
            (q, '\\') if q != Some('\'') => word.get_or_insert_default().extend(chars.next()),
            (None, c) if c.is_whitespace() => words.extend(word.take()),
            (_, c) => word.get_or_insert_default().push(c),
        }
    }
    words.extend(word);
    words
}

/// The command a `confirm-before` runs after a yes.
fn confirmed(command: &str) -> Option<String> {
    // Bound in braces, it is printed as tmux reads it, quotes and all.
    if let Some((_, block)) = command.strip_suffix('}').and_then(|command| command.split_once(" { ")) {
        return Some(block.trim().to_string());
    }
    let mut words = words(command).into_iter().skip(1).peekable();
    while let Some(flag) = words.next_if(|word| word.starts_with('-')) {
        if matches!(flag.as_str(), "-p" | "-c" | "-t") {
            words.next();
        }
    }
    let rest: Vec<String> = words.collect();
    (!rest.is_empty()).then(|| rest.join(" "))
}

pub fn kind(command: &str) -> Kind {
    let firsts: Vec<&str> = commands(command).map(|one| one.split_whitespace().next().unwrap_or_default()).collect();
    if firsts.contains(&"display-panes") {
        Kind::Panes
    } else if firsts.iter().any(|first| LEAVE.contains(first)) {
        Kind::Leave
    } else if firsts.iter().any(|first| SCREEN.contains(first)) {
        Kind::Unsupported
    } else if firsts == ["confirm-before"] {
        confirmed(command).map_or(Kind::Unsupported, Kind::Confirm)
    } else if firsts.contains(&"confirm-before") {
        Kind::Unsupported
    } else {
        Kind::Run
    }
}

/// Makes the pane the current one of its session and returns the session.
pub async fn select(tmux: &Tmux, pane: &PaneId) -> Result<SessionId> {
    let session = tmux.run(&["display-message", "-p", "-t", pane.as_str(), "#{session_id}"]).await?;
    tmux.run(&["select-window", "-t", pane.as_str()]).await?;
    tmux.run(&["select-pane", "-t", pane.as_str()]).await?;
    session.trim().parse().map_err(TmuxError::Failed)
}

/// Runs a bound command on the pane. It is given to a control client attached to the pane's
/// session for this moment, so it has the client and the current pane a typed key would have.
pub async fn run(tmux: &Tmux, pane: &PaneId, command: &str) -> Result<()> {
    let session = select(tmux, pane).await?;
    let lines: String = commands(command).map(|one| format!("{one}\n")).collect();
    let out = tmux.run_with_stdin(&["-C", "attach-session", "-f", "ignore-size,no-output", "-t", session.as_str()], Some(lines.as_bytes())).await?;
    match out.lines().any(|line| line.starts_with("%error ")) {
        true => Err(TmuxError::Failed("a bound command failed".into())),
        false => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TABLE: &str = "bind-key    -T prefix       \\\"                     split-window\nbind-key -r -T prefix       Up                     select-pane -U\nbind-key    -T prefix       x                      confirm-before -p \"kill-pane #P? (y/n)\" kill-pane\nbind-key    -T prefix       \\;                     last-pane\n";

    #[test]
    fn a_key_is_found_as_the_table_prints_it() {
        assert_eq!(find(TABLE, "\""), Some(Binding { repeat: false, command: "split-window".into() }));
        assert_eq!(find(TABLE, "Up"), Some(Binding { repeat: true, command: "select-pane -U".into() }));
        assert_eq!(find(TABLE, ";").unwrap().command, "last-pane");
        assert_eq!(find(TABLE, "U"), None);
    }

    #[test]
    fn a_binding_is_sorted_by_what_it_needs() {
        assert_eq!(kind("split-window -h"), Kind::Run);
        assert_eq!(kind("display-panes"), Kind::Panes);
        assert_eq!(kind("choose-tree -Zw"), Kind::Leave);
        assert_eq!(kind("confirm-before -p \"kill-window #W? (y/n)\" kill-window"), Kind::Confirm("kill-window".into()));
        assert_eq!(kind("confirm-before -y -p 'really?' \"kill-session -t x\""), Kind::Confirm("kill-session -t x".into()));
        assert_eq!(kind("command-prompt -I \"#W\" { rename-window \"%%\" }"), Kind::Unsupported);
        assert_eq!(kind("select-pane -m \\; copy-mode"), Kind::Unsupported);
        assert_eq!(kind("confirm-before"), Kind::Unsupported);
    }
}
