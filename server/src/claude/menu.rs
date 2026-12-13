//! The numbered menu Claude Code shows when it asks a question or for permission, read off
//! the screen so the app can show its choices as buttons.

use serde::Serialize;

/// One numbered line of a menu.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Choice {
    pub number: u32,
    pub label: String,
    /// The line under it, when it has one (a question's option description).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub hint: String,
    /// A check box: whether it is ticked. None for a plain choice.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub checked: Option<bool>,
    /// "Type something else": what follows is typed, so it is answered in the terminal.
    pub typed: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Menu {
    /// The line right above the choices: the question, or "Do you want to proceed?".
    pub title: String,
    /// What the menu is about, between the rule above it and the title: the tool and its
    /// command for a permission prompt, the questions' tabs for a question.
    pub context: Vec<String>,
    pub choices: Vec<Choice>,
    /// A check-box question has a "Next" under its choices, reached with →.
    pub next: bool,
}

fn numbered(line: &str) -> Option<(bool, u32, &str)> {
    let trimmed = line.trim_start();
    let pointed = trimmed.starts_with('❯');
    let text = trimmed.trim_start_matches('❯').trim_start();
    let digits = text.chars().take_while(|c| c.is_ascii_digit()).count();
    if digits == 0 || digits > 2 || !text[digits..].starts_with(". ") {
        return None;
    }
    Some((pointed, text[..digits].parse().ok()?, text[digits + 2..].trim()))
}

fn rule(line: &str) -> bool {
    let t = line.trim();
    !t.is_empty() && t.chars().all(|c| matches!(c, '─' | '╌' | '━' | '-'))
}

/// The menu at the bottom of the screen, or None when the screen shows none that the app can
/// answer: Claude Code puts "esc to cancel" under every menu it waits on, and the pointer on
/// one of the numbered choices, which run 1, 2, 3… with no gap.
pub fn parse(screen: &str) -> Option<Menu> {
    let lines: Vec<&str> = screen.lines().map(|l| l.trim_end()).filter(|l| !l.trim().is_empty()).collect();
    let footer = lines.iter().rposition(|l| l.contains("esc to cancel"))?;
    if lines.len() - footer > 3 {
        return None;
    }
    let first = (0..footer).rev().take(40).find(|&i| matches!(numbered(lines[i]), Some((_, 1, _))))?;
    let mut choices: Vec<Choice> = Vec::new();
    let mut pointed = false;
    let mut next = false;
    let mut i = first;
    while i < footer {
        let line = lines[i];
        if let Some((pointer, number, text)) = numbered(line) {
            if number as usize != choices.len() + 1 {
                return None;
            }
            pointed |= pointer;
            let (checked, label) = match text.strip_prefix("[ ] ") {
                Some(rest) => (Some(false), rest),
                None => match text.strip_prefix("[✔] ").or_else(|| text.strip_prefix("[✓] ")) {
                    Some(rest) => (Some(true), rest),
                    None => (None, text),
                },
            };
            let label = label.trim().to_string();
            let typed = label.starts_with("Type something");
            choices.push(Choice { number, label, hint: String::new(), checked, typed });
        } else if line.trim() == "Next" {
            next = true;
        } else if let Some(last) = choices.last_mut() {
            // An option's description sits under it, further in than its number.
            if last.hint.is_empty() {
                last.hint = line.trim().to_string();
            } else {
                last.hint = format!("{} {}", last.hint, line.trim());
            }
        }
        i += 1;
    }
    if choices.len() < 2 || !pointed {
        return None;
    }
    let title_at = first.checked_sub(1)?;
    let title = lines[title_at].trim().to_string();
    let top = (0..title_at).rev().find(|&i| lines[i].trim().chars().all(|c| c == '─')).map_or(title_at.saturating_sub(6), |i| i + 1);
    let context = lines[top.max(title_at.saturating_sub(8))..title_at]
        .iter()
        .filter(|l| !rule(l))
        .map(|l| l.trim().to_string())
        .collect();
    Some(Menu { title, context, choices, next })
}

#[cfg(test)]
mod tests {
    use super::*;

    // Screens of Claude Code 2.1.346, as `capture-pane -p` gives them.
    const ONE_QUESTION: &str = "\
❯ Use the AskUserQuestion tool right now to ask me which fruit I like.
──────────────────────────────────────────────────────────────────────
  Ask · Fruit
  Which fruit do you like?
  ❯ 1. Apple
       Apple
    2. Banana
       A yellow fruit
    3. Cherry
       Cherry
    4. Type something else
  ↑/↓ to navigate · enter to select · esc to cancel
";

    const TWO_QUESTIONS: &str = "\
──────────────────────────────────────────────────────────────────────
  Ask  Color   Toppings   Submit
  Color?
  ❯ 1. Red
       Red
    2. Blue
       Blue
    3. Type something else
  ↑/↓ to navigate · ←/→ to switch · enter to select · esc to cancel
";

    const CHECK_BOXES: &str = "\
──────────────────────────────────────────────────────────────────────
  Ask  Color ✔   Toppings ✔   Submit
  Toppings?
  ❯ 1. [✔] Ham
           Ham
    2. [ ] Egg
           Egg
    3. [✔] Corn
           Corn
    4. [ ] Type something else
       Next
  ↑/↓ to navigate · ←/→ to switch · space to toggle · esc to cancel
";

    const SUBMIT: &str = "\
──────────────────────────────────────────────────────────────────────
  Ask  Color ✔   Toppings ✔   Submit
  Color:     Blue
  Toppings:  Ham, Corn
  ❯ 1. Submit answers
    2. Cancel
  ↑/↓ to navigate · ←/→ to switch · enter to select · esc to cancel
";

    const PERMISSION: &str = "\
❯ Run this exact bash command with the Bash tool: curl -sI https://example.com -o /dev/null
  ⎿  $ curl -sI https://example.com -o /dev/null
──────────────────────────────────────────────────────────────────────
 Bash command
 Send HEAD request to example.com silently
╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌
 curl -sI https://example.com -o /dev/null
╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌
 Do you want to proceed?
 ❯ 1. Yes
   2. Yes, and don’t ask again for: curl *
   3. Yes, and switch to auto mode · auto mode handles these prompts for you
   4. No
 tab to amend · esc to cancel
";

    const TRUST: &str = "\
 Accessing workspace:
 /scratch/menu-try
 Quick safety check: Is this a project you created or one you trust?
 ❯ No, exit
   Yes, I trust this folder
 enter to confirm · esc to cancel
";

    const ANSWER_LIST: &str = "\
● Steps:
  1. first step
  2. second step
✻ Brewed for 2s
──────────────────────────────────────────────────────────────────────
❯
──────────────────────────────────────────────────────────────────────
  ⏵⏵ auto mode on · 2 monitors · ↓ to manage
";

    fn labels(menu: &Menu) -> Vec<&str> {
        menu.choices.iter().map(|c| c.label.as_str()).collect()
    }

    #[test]
    fn a_question_has_its_options_and_their_descriptions() {
        let menu = parse(ONE_QUESTION).unwrap();
        assert_eq!(menu.title, "Which fruit do you like?");
        assert_eq!(menu.context, vec!["Ask · Fruit"]);
        assert_eq!(labels(&menu), vec!["Apple", "Banana", "Cherry", "Type something else"]);
        assert_eq!(menu.choices[1].hint, "A yellow fruit");
        assert_eq!(menu.choices[1].number, 2);
        assert_eq!(menu.choices[1].checked, None);
        assert!(menu.choices[3].typed && !menu.choices[0].typed);
        assert!(!menu.next);
    }

    #[test]
    fn the_first_of_two_questions_names_the_tabs() {
        let menu = parse(TWO_QUESTIONS).unwrap();
        assert_eq!(menu.title, "Color?");
        assert_eq!(menu.context, vec!["Ask  Color   Toppings   Submit"]);
        assert_eq!(labels(&menu), vec!["Red", "Blue", "Type something else"]);
    }

    #[test]
    fn check_boxes_say_whether_they_are_ticked_and_have_a_next() {
        let menu = parse(CHECK_BOXES).unwrap();
        assert_eq!(menu.title, "Toppings?");
        assert_eq!(labels(&menu), vec!["Ham", "Egg", "Corn", "Type something else"]);
        assert_eq!(menu.choices.iter().map(|c| c.checked).collect::<Vec<_>>(), vec![Some(true), Some(false), Some(true), Some(false)]);
        assert!(menu.next);
        assert_eq!(menu.choices[3].hint, "", "Next is not a description");
    }

    #[test]
    fn the_submit_step_is_a_menu_of_its_own() {
        let menu = parse(SUBMIT).unwrap();
        assert_eq!(menu.title, "Toppings:  Ham, Corn");
        assert_eq!(labels(&menu), vec!["Submit answers", "Cancel"]);
        assert_eq!(menu.context, vec!["Ask  Color ✔   Toppings ✔   Submit", "Color:     Blue"]);
    }

    #[test]
    fn a_permission_prompt_says_what_it_would_run() {
        let menu = parse(PERMISSION).unwrap();
        assert_eq!(menu.title, "Do you want to proceed?");
        assert_eq!(menu.context, vec!["Bash command", "Send HEAD request to example.com silently", "curl -sI https://example.com -o /dev/null"]);
        assert_eq!(labels(&menu)[0], "Yes");
        assert_eq!(labels(&menu)[3], "No");
        assert_eq!(menu.choices[1].label, "Yes, and don’t ask again for: curl *");
    }

    #[test]
    fn screens_without_a_numbered_menu_to_answer_have_none() {
        assert_eq!(parse(TRUST), None, "the folder-trust prompt has no numbers");
        assert_eq!(parse(ANSWER_LIST), None, "a numbered list in an answer is not a menu");
        assert_eq!(parse(""), None);
        let gap = PERMISSION.replace("3. Yes, and switch", "5. Yes, and switch");
        assert_eq!(parse(&gap), None, "numbers that skip are not one menu");
        let no_pointer = ONE_QUESTION.replace("❯ 1. Apple", "  1. Apple");
        assert_eq!(parse(&no_pointer), None);
    }
}
