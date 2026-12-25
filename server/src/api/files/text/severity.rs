//! Is a line of an EDA tool's log an error or a warning? Only a mark where a message begins
//! counts, so that "0 errors", "Error: 0" and a solver's "error" column do not.

use memchr::memmem;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Severity {
    Error,
    Warning,
}

/// Every error or warning line has one of these, lower-cased.
pub const HINTS: &[&[u8]] =
    &[b"rror", b"arn", b"atal", b"*e,", b"*w,", b"xception", b"egmentation fault", b"ritical"];

/// The line without its ANSI escapes.
pub fn strip_ansi(line: &[u8]) -> std::borrow::Cow<'_, [u8]> {
    if memchr::memchr(0x1b, line).is_none() {
        return line.into();
    }
    let mut out = Vec::with_capacity(line.len());
    let mut i = 0;
    while i < line.len() {
        if line[i] != 0x1b {
            out.push(line[i]);
            i += 1;
            continue;
        }
        i += 1;
        match line.get(i) {
            Some(b'[') => {
                i += 1;
                while i < line.len() && !(0x40..=0x7e).contains(&line[i]) {
                    i += 1;
                }
                i += 1;
            }
            Some(b']') => {
                while i < line.len() && line[i] != 0x07 && line[i] != 0x1b {
                    i += 1;
                }
                if line.get(i) == Some(&0x07) {
                    i += 1;
                }
            }
            _ => i += 1,
        }
    }
    out.into()
}

fn is_word(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// Nothing but a zero follows: a count of none, not a message.
fn only_zero(rest: &[u8]) -> bool {
    let rest = rest.trim_ascii_start();
    let rest = rest.strip_prefix(b":").or_else(|| rest.strip_prefix(b"=")).unwrap_or(rest).trim_ascii_start();
    let Some(after) = rest.strip_prefix(b"0") else { return false };
    let after = after.trim_ascii_start();
    after.is_empty() || matches!(after[0], b',' | b';' | b'.' | b')') && !after.get(1).is_some_and(u8::is_ascii_digit)
}

/// Where a message may begin: the line's start, past leading marks, times and `tool:` names.
fn starts(line: &[u8]) -> Vec<usize> {
    let skip_space = |mut i: usize| {
        while i < line.len() && (line[i] == b' ' || line[i] == b'\t') {
            i += 1;
        }
        i
    };
    let mut at = skip_space(0);
    let mut out = vec![at];
    // "[12:00:01]", "2026-01-02 12:00:01,123" and the like.
    for _ in 0..3 {
        let rest = &line[at..];
        let len = if rest.first() == Some(&b'[') && rest.get(1).is_some_and(u8::is_ascii_digit) {
            memchr::memchr(b']', rest).map(|i| i + 1)
        } else if rest.first().is_some_and(u8::is_ascii_digit) {
            let n = rest.iter().take_while(|b| b.is_ascii_digit() || matches!(b, b'-' | b':' | b'/' | b'.' | b',' | b'T' | b'Z' | b'+')).count();
            (n >= 8 && rest.get(n) == Some(&b' ')).then_some(n)
        } else {
            None
        };
        let Some(len) = len else { break };
        at = skip_space(at + len);
        if line.get(at) == Some(&b'-') {
            at = skip_space(at + 1);
        }
        out.push(at);
    }
    // "file.v:12: error:", "xmvlog: *E,", "make: *** …"
    let head = &line[..line.len().min(400)];
    for found in memmem::find_iter(head, b": ").take(4) {
        out.push(skip_space(found + 2));
    }
    out
}

/// The mark at `at`, if a message begins there.
fn mark(line: &[u8], at: usize) -> Option<Severity> {
    let rest = &line[at..];
    let first = *rest.first()?;
    if first == b'*' {
        if rest.starts_with(b"*E,") {
            return Some(Severity::Error);
        }
        if rest.starts_with(b"*W,") {
            return Some(Severity::Warning);
        }
        // "**ERROR: (IMP…)", "**WARN:", HSPICE's "**error**"
        let inner = rest.strip_prefix(b"**")?;
        return word(inner, true);
    }
    if first == b'[' {
        let inner = &rest[1..];
        let close = memchr::memchr(b']', &inner[..inner.len().min(20)])?;
        return match inner[..close].to_ascii_lowercase().as_slice() {
            b"error" | b"err" | b"fatal" | b"critical" => Some(Severity::Error),
            b"warning" | b"warn" => Some(Severity::Warning),
            _ => None,
        };
    }
    word(rest, false)
}

fn word(rest: &[u8], starred: bool) -> Option<Severity> {
    // "numpy.linalg.LinAlgError" is one name.
    let mut len = 0;
    while len < rest.len() && (is_word(rest[len]) || rest[len] == b'.' && len > 0 && rest.get(len + 1).copied().is_some_and(is_word)) {
        len += 1;
    }
    let name = &rest[..len];
    let after = &rest[len..];
    let lower = name.to_ascii_lowercase();
    let upper = !name.is_empty() && name.iter().all(|b| !b.is_ascii_lowercase());
    let severity = match lower.as_slice() {
        b"error" | b"fatal" => Severity::Error,
        b"warning" | b"warn" => Severity::Warning,
        b"critical" if after.starts_with(b" WARNING") => return Some(Severity::Warning),
        b"critical" if upper => Severity::Error,
        // Python's "ValueError: …", "DeprecationWarning: …".
        _ => {
            let last = name.rsplit(|&b| b == b'.').next().unwrap_or(name);
            let messaged = after.starts_with(b":") && last.first().is_some_and(u8::is_ascii_uppercase);
            return if messaged && (name.ends_with(b"Error") || name.ends_with(b"Exception")) {
                Some(Severity::Error)
            } else if messaged && name.ends_with(b"Warning") {
                Some(Severity::Warning)
            } else {
                None
            };
        }
    };
    let spaced = after.trim_ascii_start();
    let marked = starred
        || match spaced.first() {
            Some(b':') | Some(b'!') => !spaced.starts_with(b"::") && !spaced.starts_with(b"!="),
            // "ERROR (SPECTRE-16384)", "Error-[SE]", "Warning-[TFIPC]"
            Some(b'(') => upper || after.starts_with(b" ("),
            Some(b'-') => after.starts_with(b"-["),
            _ => false,
        }
        // "fatal error:", Sentaurus's and HSPICE's "Error "  before a quoted or named thing
        || (lower == b"fatal" && spaced.starts_with(b"error"))
        // Loggers: "ERROR  could not …" — but not a table of counts by code.
        || (upper && after.first() == Some(&b' ') && is_log_level_text(spaced));
    if !marked {
        return None;
    }
    let value = spaced.strip_prefix(b":").unwrap_or(spaced);
    if only_zero(value) {
        return None;
    }
    Some(severity)
}

/// After an upper-case level a logger writes words; a summary table writes a code and a count.
fn is_log_level_text(rest: &[u8]) -> bool {
    let mut words = rest.split(|b| *b == b' ').filter(|w| !w.is_empty());
    let (Some(first), Some(second)) = (words.next(), words.next()) else { return false };
    let code = first.contains(&b'-') && first.iter().all(|&b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'-');
    !code && !second.iter().all(u8::is_ascii_digit) && first.first().is_some_and(|b| b.is_ascii_alphabetic())
}

pub fn classify(line: &[u8]) -> Option<Severity> {
    let line = strip_ansi(&line[..line.len().min(4096)]);
    let line = line.trim_ascii_end();
    for at in starts(line) {
        if let Some(found) = mark(line, at) {
            return Some(found);
        }
    }
    let trimmed = line.trim_ascii_start();
    // "make: *** [Makefile:12: all] Error 2", "make[2]: *** [x] Error 1"
    if trimmed.starts_with(b"make") && memmem::find(trimmed, b"*** ").is_some() {
        return Some(Severity::Error);
    }
    if trimmed.starts_with(b"Segmentation fault") || memmem::find(trimmed, b"Segmentation fault (core dumped)").is_some() {
        return Some(Severity::Error);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use Severity::{Error, Warning};

    fn all(lines: &[&str], want: Option<Severity>) {
        for line in lines {
            assert_eq!(classify(line.as_bytes()), want, "{line:?}");
        }
    }

    #[test]
    fn errors_of_the_tools() {
        all(
            &[
                "**ERROR: (IMPSP-365):\tDesign has inst(s) with SITE 'core' but the floorplan has no rows",
                "**ERROR: (IMPOPT-310):   Design density (101.2%) exceeds/equals limit (95.0%).",
                "Error   : A required object parameter could not be found. [TUI-61] [elaborate]",
                "ERROR: Problem with layer map file",
                "ERROR (SPECTRE-16384): Signal inf or nan.",
                "ERROR (VACOMP-2259): Cannot find the file.",
                "Error-[SE] Syntax error",
                "Error: Cannot resolve reference 'FILL1' (LINK-5)",
                "  **error** .lib file not found",
                "Error:    Different numbers of nets (see below).",
                "xmvlog: *E,EXPSMC (top.v,12|8): expecting a semicolon.",
                "top.c:3:5: error: expected ';' before '}' token",
                "main.c:1:10: fatal error: missing.h: No such file or directory",
                "make: *** [Makefile:12: all] Error 2",
                "make[1]: *** No rule to make target 'x'.  Stop.",
                "ValueError: could not convert string to float: 'x'",
                "numpy.linalg.LinAlgError: Singular matrix",
                "2026-12-23 10:11:12,345 ERROR could not open the database",
                "[12:00:01] [ERROR] license checkout failed",
                "ERROR:root:flow stopped",
                "FATAL: out of memory",
                "Segmentation fault (core dumped)",
                "\x1b[31mError:\x1b[0m bad corner",
                "ERROR: [Synth 8-439] module 'x' not found",
                "Error! Contact electrode not found",
            ],
            Some(Error),
        );
    }

    #[test]
    fn warnings_of_the_tools() {
        all(
            &[
                "**WARN: (IMPEXT-3530):\tThe process node is not set.",
                "Warning : Unresolved module instance. [CDFG-428]",
                "WARNING (SPECTRE-16707): Only tran and ac are supported.",
                "Warning-[TFIPC] Too few instance port connections",
                "Warning: Design has 3 multiply driven nets (LINT-1)",
                "WARNING: Unresolved layer",
                "xmelab: *W,CUVWSP (./tb.v,3|4): 1 output port was not connected",
                "a.c:9:3: warning: unused variable 'x' [-Wunused-variable]",
                "/x/y.py:10: DeprecationWarning: old call",
                "CRITICAL WARNING: [Timing 38-282] The design failed to meet timing",
                "  [WARN] retrying",
            ],
            Some(Warning),
        );
    }

    #[test]
    fn counts_of_none_and_look_alikes_are_neither() {
        all(
            &[
                "0 errors",
                "0 error(s), 0 warning(s)",
                "*** Message Summary: 12 warning(s), 0 error(s)",
                "spectre completes with 0 errors, 1 warning, and 2 notices.",
                "Error: 0",
                "Errors: 0, Warnings: 0",
                "ERROR : 0",
                "Warning: 0",
                "Total errors = 0",
                "No errors found.",
                "  Iteration |Rhs|      factor   |step|     error   #inner",
                "    3     2.5e-03    1.00e+00   1.2e-05   error",
                "max relative error = 1.0e-6",
                "error_limit = 100",
                "set_message -severity error -id X",
                "Reading error.log",
                "ERROR     IMPSYT-6692          1  Invalid return code while executing",
                "WARNING   IMPEXT-2773         12  The via resistance between layers",
                "Severity  ID               Count  Summary",
                "  RULECHECK M1.S.1 .............. TOTAL Result Count = 0",
                "def check_error(value):",
                // The message itself, with its code, follows on its own line.
                "    Warning from spectre during transient analysis `tran'.",
                "std::error::Error is implemented",
                "",
            ],
            None,
        );
    }
}
