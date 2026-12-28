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
    /// "Type something else", or its like under a plan, with nothing typed yet: it is answered
    /// with a text.
    pub typed: bool,
    /// It is what a question was answered with before it was left.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub chosen: bool,
}

/// Which tab of a question is shown.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Ask {
    /// Counted from 1; one past `of` on the tab that hands the answers in.
    pub at: usize,
    pub of: usize,
    /// Its tab is marked.
    pub answered: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Menu {
    /// The line right above the choices: the question, or "Do you want to proceed?".
    pub title: String,
    /// What the menu is about, between the rule above it and the title: the tool and its
    /// command for a permission prompt, the questions' tabs for a question.
    pub context: Vec<String>,
    pub choices: Vec<Choice>,
    /// A check-box question has a "Next" or a "Submit" under its choices.
    pub next: bool,
    /// It is a "Submit": the question is the only one.
    pub last: bool,
    /// None for anything but a question; of several, known only once `place` has seen the colours.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ask: Option<Ask>,
    /// ←/→ go to another question from where the pointer is.
    #[serde(skip)]
    pub switch: bool,
    /// What the pointer is on.
    #[serde(skip)]
    pub at: At,
    /// The pointer is in the field of "Type something else": text goes there, digits as well.
    #[serde(skip)]
    pub field: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub enum At {
    Choice(u32),
    /// The "Next" or "Submit" under the choices.
    Under,
}

/// The furthest in that a choice's number stands. Text typed as an answer is further in, and
/// may have numbered lines of its own.
const NUMBER_COLUMN: usize = 4;

fn numbered(line: &str) -> Option<(bool, u32, &str)> {
    let trimmed = line.trim_start();
    let pointed = trimmed.starts_with('❯');
    let text = trimmed.trim_start_matches('❯').trim_start();
    let digits = text.chars().take_while(|c| c.is_ascii_digit()).count();
    let column = line.chars().count() - text.chars().count();
    if column > NUMBER_COLUMN || digits == 0 || digits > 2 || !text[digits..].starts_with(". ") {
        return None;
    }
    Some((pointed, text[..digits].parse().ok()?, text[digits + 2..].trim()))
}

fn rule(line: &str) -> bool {
    let t = line.trim();
    !t.is_empty() && t.chars().all(|c| matches!(c, '─' | '╌' | '━' | '-'))
}

/// Where the "esc to cancel" under a dialog ends, if one is at the bottom of the screen: an
/// answer that has these words has the input box under it.
fn dialog_end(lines: &[&str]) -> Option<usize> {
    // The keys under a menu take two lines or more in a narrow terminal.
    let end = (0..lines.len()).rev().find(|&i| {
        let before = if i > 0 { lines[i - 1].trim() } else { "" };
        lines[i].contains("esc to cancel") || (!before.contains("esc to cancel") && format!("{before} {}", lines[i].trim()).contains("esc to cancel"))
    })?;
    (lines.len() - end <= 3).then_some(end)
}

/// The part of the screen where a menu or a dialog that waits can be: the box Claude Code is typed
/// to in is gone while one does, so with the box on the screen only what is under it. What was
/// typed or sent, a numbered list say, may look like a menu itself.
pub fn under_box(screen: &str) -> String {
    let lines: Vec<&str> = screen.lines().filter(|l| !l.trim().is_empty()).collect();
    let mut rules = (0..lines.len()).rev().filter(|&i| lines[i].trim_start().starts_with("──"));
    let (Some(end), Some(top)) = (rules.next(), rules.next()) else { return screen.to_string() };
    if lines[top + 1].trim_start().starts_with('❯') { lines[end + 1..].join("\n") } else { screen.to_string() }
}

/// Whether Claude Code waits on a dialog of any kind, also one without numbers, such as the
/// question whether a folder is trusted. What is typed then is taken as an answer.
pub fn has_dialog(screen: &str) -> bool {
    let screen = screen.to_lowercase();
    dialog_end(&screen.lines().filter(|l| !l.trim().is_empty()).collect::<Vec<_>>()).is_some()
}

/// The menu at the bottom of the screen, or None when the screen shows none that the app can
/// answer: Claude Code puts "esc to cancel" under every menu it waits on, and the pointer on
/// one of the numbered choices, which run 1, 2, 3… with no gap.
pub fn parse(screen: &str) -> Option<Menu> {
    let lines: Vec<&str> = screen.lines().map(|l| l.trim_end()).filter(|l| !l.trim().is_empty()).collect();
    let end = dialog_end(&lines)?;
    let of_footer = |line: &str| line.len() - line.trim_start().len() <= 2 && !line.trim_start().starts_with('❯') && numbered(line).is_none();
    let footer = (0..=end).rev().take_while(|&i| of_footer(lines[i])).last()?;
    let keys = lines[footer..=end].iter().map(|l| l.trim()).collect::<Vec<_>>().join(" ");
    let first = (0..footer).rev().take(40).find(|&i| matches!(numbered(lines[i]), Some((_, 1, _))))?;
    let mut choices: Vec<Choice> = Vec::new();
    let mut at = None;
    let mut under = "";
    let mut i = first;
    while i < footer {
        let line = lines[i];
        if let Some((pointer, number, text)) = numbered(line) {
            if number as usize != choices.len() + 1 {
                return None;
            }
            if pointer {
                at = Some(At::Choice(number));
            }
            let (checked, label) = match text.strip_prefix("[ ] ") {
                Some(rest) => (Some(false), rest),
                None => match text.strip_prefix("[✔] ").or_else(|| text.strip_prefix("[✓] ")) {
                    Some(rest) => (Some(true), rest),
                    None => (None, text),
                },
            };
            let label = label.trim().to_string();
            let typed = label.starts_with("Type something") || label == "Tell Claude what to change";
            choices.push(Choice { number, label, hint: String::new(), checked, typed, chosen: false });
        } else if let (true, Some(word @ ("Next" | "Submit"))) = (i + 1 == footer, choices.last().and_then(|c| c.checked).map(|_| line.trim_start_matches([' ', '❯']))) {
            under = word;
            if line.trim_start().starts_with('❯') {
                at = Some(At::Under);
            }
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
    let at = at.filter(|_| choices.len() >= 2)?;
    // A long question takes several lines, each behind a bar.
    let barred = lines[..first].iter().rev().take_while(|l| l.trim_start().starts_with('│')).count();
    let title_at = first.checked_sub(barred.max(1))?;
    let title = lines[title_at..first].iter().map(|l| l.trim().trim_start_matches('│').trim()).collect::<Vec<_>>().join(" ");
    // The question under a plan has a rule of its own between itself and the plan.
    let above = (0..title_at).rev().find(|&i| !rule(lines[i])).map_or(0, |i| i + 1);
    let top = (0..above).rev().find(|&i| lines[i].trim().chars().all(|c| c == '─')).map(|i| i + 1);
    let mut context: Vec<String> = lines[top.unwrap_or(0)..title_at].iter().filter(|l| !rule(l)).map(|l| l.trim().to_string()).collect();
    if top.is_none() && title_at > 0 {
        // Taller than the terminal: its start is not on the screen.
        context.insert(0, "…".into());
    }
    let field = keys.contains("ctrl+g to edit");
    let head = context.first().map_or("", String::as_str);
    if asks(head) {
        for choice in choices.iter_mut().filter(|choice| choice.checked.is_none()) {
            if let Some(label) = choice.label.strip_suffix(" ✔") {
                choice.label = label.to_string();
                choice.chosen = true;
            }
        }
    }
    let ask = head.starts_with("Ask ·").then_some(Ask { at: 1, of: 1, answered: false });
    let switch = keys.contains("←/→ to switch");
    Some(Menu { title, context, choices, next: !under.is_empty(), last: under == "Submit", ask, switch, at, field })
}

/// Whether the line on top of a menu is a question's.
pub fn asks(head: &str) -> bool {
    head.starts_with("Ask ·") || head.starts_with("Ask  ")
}

/// The line as it reads, and for each of its characters whether it is drawn reversed or on a ground.
fn styled(line: &str) -> (String, Vec<bool>) {
    let (mut text, mut marks) = (String::new(), Vec::new());
    let (mut reversed, mut ground) = (false, false);
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        if c != '\x1b' {
            text.push(c);
            marks.push(reversed || ground);
            continue;
        }
        let sequence: String = chars.by_ref().skip_while(|&c| c == '[').take_while(|&c| c != 'm').collect();
        let mut codes = sequence.split(';').map(|code| code.parse::<u32>().unwrap_or(0));
        while let Some(code) = codes.next() {
            match code {
                0 => (reversed, ground) = (false, false),
                7 => reversed = true,
                27 => reversed = false,
                40..=47 | 100..=107 => ground = true,
                49 => ground = false,
                // A colour of its own takes the numbers after it.
                38 | 48 => {
                    ground |= code == 48;
                    let more = if codes.next() == Some(2) { 3 } else { 1 };
                    codes.by_ref().take(more).for_each(drop);
                }
                _ => {}
            }
        }
    }
    (text, marks)
}

/// Says which of several questions is shown, from the screen with its colours
/// (`capture-pane -e`): "Ask  Color ✔   Toppings   Submit", the current tab reversed.
pub fn place(menu: &mut Menu, screen: &str) {
    let Some(head) = menu.context.first().filter(|head| head.starts_with("Ask  ")) else { return };
    let found = screen.lines().rev().map(styled).find(|(text, _)| text.trim() == head);
    let Some((text, marks)) = found else { return };
    let marks: Vec<bool> = marks.into_iter().skip(text.chars().take_while(|c| c.is_whitespace()).count() + 3).collect();
    // The names stand two spaces or more apart.
    let tabs: Vec<&str> = head[3..].split("  ").map(str::trim).filter(|tab| !tab.is_empty()).collect();
    if tabs.len() < 2 || tabs.last() != Some(&"Submit") {
        return;
    }
    let Some(marked) = marks.iter().enumerate().position(|(i, &mark)| mark && head.chars().nth(3 + i).is_some_and(|c| c != ' ')) else { return };
    let mut from = 0;
    let rest: String = head.chars().skip(3).collect();
    for (index, tab) in tabs.iter().enumerate() {
        let Some(start) = rest[from..].find(tab).map(|i| i + from) else { return };
        from = start + tab.len();
        if marked < rest[..from].chars().count() {
            menu.ask = Some(Ask { at: index + 1, of: tabs.len() - 1, answered: index + 1 < tabs.len() && tab.ends_with('✔') });
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Screens of Claude Code 2.1.346 and, from FIELD on, of 2.1.357, as `capture-pane -p` gives them.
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

    // The question under a plan, of 2.1.357; the other lines above it are of the talk.
    const PLAN: &str = "\
● Updated plan
  ⎿  /plan to preview
──────────────────────────────────────────────────────────────────────
 Ready to code?
 Here is Claude's plan:
╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌
 Write hi to hello.txt, then read it back.
╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌
──────────────────────────────────────────────────────────────────────
 Would you like to proceed?
 ❯ 1. Yes, and use auto mode
   2. Yes, manually approve edits
   3. Tell Claude what to change
      shift+tab to approve with this feedback
 ctrl+g to edit in Vim · …nous-moon-of-5e5a3598.md · esc to cancel
";

    const TRUST: &str = "\
 Accessing workspace:
 /scratch/menu-try
 Quick safety check: Is this a project you created or one you trust?
 ❯ No, exit
   Yes, I trust this folder
 enter to confirm · esc to cancel
";

    const FIELD: &str = "\
──────────────────────────────────────────────────────────────────────
  Ask · Colour
  Which colour?
    1. Red
       Warm
    2. Blue
       Cool
  ❯ 3. Type something else
  ↑/↓ to navigate · enter to submit · ctrl+g to edit in Vim · esc to cancel
";

    const FIELD_FILLED: &str = "\
──────────────────────────────────────────────────────────────────────
  Ask · Colour
  Which colour?
    1. Red
       Warm
    2. Blue
       Cool
  ❯ 3. 초록색
       둘째 줄
  ↑/↓ to navigate · enter to submit · ctrl+g to edit in Vim · esc to cancel
";

    const ONLY_CHECK_BOXES: &str = "\
──────────────────────────────────────────────────────────────────────
  Ask · Fruits
  Which fruits?
  ❯ 1. [ ] Apple
           Red
    2. [ ] Pear
           Green
    3. [ ] Plum
           Purple
    4. [ ] Type something else
       Submit
  ↑/↓ to navigate · space to toggle · esc to cancel
";

    // The answer typed is a list of its own.
    const ON_SUBMIT: &str = "\
──────────────────────────────────────────────────────────────────────
  Ask · Fruits
  Which fruits?
    1. [ ] Apple
           red
    2. [ ] Pear
           green
    3. [✔] 첫 줄
           1. 둘째
           2. 셋째
  ❯    Submit
  ↑/↓ to navigate · enter to confirm · esc to cancel
";

    const ON_NEXT: &str = "\
──────────────────────────────────────────────────────────────────────
  Ask  Size ✔   Days ✔   Submit
  Which days?
    1. [ ] Mon
           Monday
    2. [ ] Tue
           Tuesday
    3. [✔] 수요일
  ❯    Next
  ↑/↓ to navigate · enter to confirm · esc to cancel
";

    // In a terminal of 45 columns, and the field of the same question open in one of 36.
    const NARROW: &str = "\
─────────────────────────────────────────────
  Ask  Fruits   Size   Submit
  │ Which fruits do you want to have on the
  │ table tomorrow morning?
  ❯ 1. [ ] Apple
           A red one, from the south
    2. [ ] Pear
           Green
    3. [ ] Type something else
       Next
  space to toggle · esc to cancel
";

    const NARROW_FIELD: &str = "\
─────────────────────────────────────────────
  Ask  Fruits   Size   Submit
  │ Which fruits do you want to have on the
  │ table tomorrow morning?
    1. [ ] Apple
           A red one, from the south
    2. [ ] Pear
           Green
  ❯ 3. [ ] Type something else
       Next
  enter to confirm · ctrl+g to edit in Vim
  · esc to cancel
";

    const NARROWER_FIELD: &str = "\
────────────────────────────────────
  Ask  Fruits   Size   Submit
  │ Which fruits do you want to
  │ have on the table tomorrow
  │ morning?
    1. [ ] Apple
           A red one, from the
           south
    2. [ ] Pear
           Green
  ❯ 3. [ ] Type something else
       Next
  enter to confirm · ctrl+g to
  edit in Vim · esc to cancel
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
    fn no_line_of_what_a_prompt_would_run_is_left_out_unsaid() {
        let lines: Vec<String> = (1..=20).map(|n| format!("echo step {n}")).collect();
        let long = PERMISSION.replace("curl -sI https://example.com -o /dev/null\n╌", &format!("{}\n╌", lines.join("\n ")));
        let menu = parse(&long).unwrap();
        assert_eq!(menu.context[..3], ["Bash command", "Send HEAD request to example.com silently", "echo step 1"]);
        assert_eq!(menu.context.len(), 22);
        // Taller than the terminal: what is above is not on the screen.
        let cut: String = long.lines().skip_while(|l| !l.contains("step 5")).map(|l| format!("{l}\n")).collect();
        let menu = parse(&cut).unwrap();
        assert_eq!(menu.context[..2], ["…", "echo step 5"]);
    }

    #[test]
    fn a_plan_is_shown_with_the_question_whether_to_go_on() {
        let menu = parse(PLAN).unwrap();
        assert_eq!(menu.title, "Would you like to proceed?");
        assert_eq!(menu.context, vec!["Ready to code?", "Here is Claude's plan:", "Write hi to hello.txt, then read it back."]);
        assert_eq!(menu.choices.iter().map(|c| c.typed).collect::<Vec<_>>(), vec![false, false, true], "the last is answered with a text");
    }

    #[test]
    fn screens_without_a_numbered_menu_to_answer_have_none() {
        assert_eq!(parse(TRUST), None, "the folder-trust prompt has no numbers");
        assert!(has_dialog(TRUST) && has_dialog(PERMISSION) && !has_dialog(ANSWER_LIST));
        let told = ANSWER_LIST.replace("second step", "press esc to cancel");
        assert!(!has_dialog(&told), "an answer may have the words");
        assert_eq!(parse(ANSWER_LIST), None, "a numbered list in an answer is not a menu");
        assert_eq!(parse(""), None);
        let gap = PERMISSION.replace("3. Yes, and switch", "5. Yes, and switch");
        assert_eq!(parse(&gap), None, "numbers that skip are not one menu");
        let no_pointer = ONE_QUESTION.replace("❯ 1. Apple", "  1. Apple");
        assert_eq!(parse(&no_pointer), None);
    }

    #[test]
    fn what_is_in_the_box_or_was_sent_from_it_is_not_what_waits() {
        let typed = ANSWER_LIST.replace("\n❯\n", "\n❯ 1. one\n  2. esc to cancel\n");
        let sent = ANSWER_LIST.replace("● Steps:\n", "❯ 1. one\n  2. two\n");
        for screen in [&typed, &sent] {
            assert_eq!(under_box(screen).trim(), "⏵⏵ auto mode on · 2 monitors · ↓ to manage");
        }
        // A dialog has no box, or is drawn under what is left of one.
        for dialog in [PERMISSION, PLAN, TRUST, ONE_QUESTION] {
            assert_eq!(under_box(dialog), dialog);
            assert!(has_dialog(&under_box(&format!("{typed}{dialog}"))));
        }
    }

    #[test]
    fn the_field_of_a_typed_answer_is_open_only_while_the_pointer_is_in_it() {
        let menu = parse(ONE_QUESTION).unwrap();
        assert_eq!((menu.at, menu.field), (At::Choice(1), false));
        let menu = parse(FIELD).unwrap();
        assert_eq!((menu.at, menu.field), (At::Choice(3), true));
        assert!(menu.choices[2].typed);
        let menu = parse(FIELD_FILLED).unwrap();
        assert_eq!((menu.at, menu.field), (At::Choice(3), true));
        assert_eq!(menu.choices[2].label, "초록색");
        assert!(!menu.choices[2].typed, "it has a text already");
    }

    #[test]
    fn a_check_box_question_alone_has_a_submit() {
        let menu = parse(ONLY_CHECK_BOXES).unwrap();
        assert!(menu.next && menu.last);
        assert_eq!(menu.at, At::Choice(1));
        assert_eq!(menu.choices[3].hint, "", "Submit is not a description");
        let menu = parse(CHECK_BOXES).unwrap();
        assert!(menu.next && !menu.last);
    }

    #[test]
    fn the_pointer_may_be_under_the_choices_and_a_typed_list_is_not_a_menu() {
        let menu = parse(ON_SUBMIT).unwrap();
        assert_eq!((menu.at, menu.field, menu.last), (At::Under, false, true));
        assert_eq!(labels(&menu), vec!["Apple", "Pear", "첫 줄"]);
        assert_eq!(menu.choices[2].checked, Some(true));
        assert_eq!(menu.choices[2].hint, "1. 둘째 2. 셋째");
        let menu = parse(ON_NEXT).unwrap();
        assert_eq!((menu.at, menu.last), (At::Under, false));
    }

    #[test]
    fn a_narrow_terminal_breaks_the_question_and_the_keys_over_lines() {
        let title = "Which fruits do you want to have on the table tomorrow morning?";
        for (screen, at, field) in [(NARROW, At::Choice(1), false), (NARROW_FIELD, At::Choice(3), true), (NARROWER_FIELD, At::Choice(3), true)] {
            let menu = parse(screen).unwrap();
            assert_eq!(menu.title, title);
            assert_eq!(menu.context, vec!["Ask  Fruits   Size   Submit"]);
            assert_eq!(labels(&menu), vec!["Apple", "Pear", "Type something else"]);
            assert_eq!((menu.at, menu.field, menu.next, menu.last), (at, field, true, false));
        }
        let split = NARROW.replace("· esc to cancel", "· esc to\n  cancel");
        assert_eq!(parse(&split).unwrap().title, title);
    }

    #[test]
    fn the_current_tab_of_several_is_the_one_drawn_reversed() {
        let ask = |plain: &str, styled: &str| {
            let mut menu = parse(plain).unwrap();
            assert_eq!(menu.ask, None, "plain text does not say");
            place(&mut menu, styled);
            menu.ask.map(|ask| (ask.at, ask.of, ask.answered))
        };
        // As 2.1.358 draws them, and on a ground of its own as another theme may.
        let styled = |head: &str| TWO_QUESTIONS.replace("  Ask  Color   Toppings   Submit", head);
        assert_eq!(ask(TWO_QUESTIONS, &styled("  \x1b[1mAsk \x1b[7m Color \x1b[0m  Toppings   Submit")), Some((1, 2, false)));
        assert_eq!(ask(TWO_QUESTIONS, &styled("  \x1b[1mAsk  \x1b[0mColor  \x1b[1;7m Toppings \x1b[0m  Submit")), Some((2, 2, false)));
        assert_eq!(ask(TWO_QUESTIONS, &styled("  \x1b[1mAsk  \x1b[0mColor   Toppings  \x1b[1;7m Submit \x1b[0m")), Some((3, 2, false)));
        assert_eq!(ask(TWO_QUESTIONS, &styled("  \x1b[1mAsk  \x1b[0mColor  \x1b[48;5;24m Toppings \x1b[49m  Submit")), Some((2, 2, false)));
        assert_eq!(ask(TWO_QUESTIONS, TWO_QUESTIONS), None, "no tab stands out");
        let marked = CHECK_BOXES.replace("Color ✔   Toppings ✔   Submit", "Color ✔  \x1b[1;7m Toppings ✔ \x1b[0m  Submit");
        assert_eq!(ask(CHECK_BOXES, &marked), Some((2, 2, true)));
        assert!(parse(TWO_QUESTIONS).unwrap().switch && !parse(ON_NEXT).unwrap().switch);
        assert_eq!(parse(ONE_QUESTION).unwrap().ask, Some(Ask { at: 1, of: 1, answered: false }));
        assert_eq!(parse(PERMISSION).unwrap().ask, None);
    }

    #[test]
    fn what_a_question_was_answered_with_is_said_apart_from_its_name() {
        let menu = parse(&ONE_QUESTION.replace("2. Banana", "2. Banana ✔")).unwrap();
        assert_eq!(labels(&menu)[1], "Banana");
        assert_eq!(menu.choices.iter().map(|c| c.chosen).collect::<Vec<_>>(), vec![false, true, false, false]);
        let allow = parse(&PERMISSION.replace("4. No", "4. No ✔")).unwrap();
        assert_eq!(labels(&allow)[3], "No ✔", "only a question is marked so");
    }
}
