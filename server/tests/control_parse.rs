use labdeck::tmux::control::decode_output;

#[test]
fn decodes_octal_escapes() {
    let (pane, bytes) = decode_output(b"%output %3 a\\015\\012\\033[Kb").unwrap();
    assert_eq!(pane.as_str(), "%3");
    assert_eq!(bytes, b"a\r\n\x1b[Kb");
}

#[test]
fn keeps_raw_utf8() {
    let (pane, bytes) = decode_output("%output %0 한글\\134n".as_bytes()).unwrap();
    assert_eq!(pane.as_str(), "%0");
    assert_eq!(bytes, "한글\\n".as_bytes());
}

#[test]
fn keeps_a_backslash_that_is_not_an_escape() {
    let (_, bytes) = decode_output(b"%output %0 a\\9b\\12").unwrap();
    assert_eq!(bytes, b"a\\9b\\12");
}

#[test]
fn ignores_other_notifications() {
    for line in ["%begin 1 2 1", "%end 1 2 1", "%layout-change @0 abc", "%session-changed $0 s", "%output", "%output x y"] {
        assert!(decode_output(line.as_bytes()).is_none(), "{line}");
    }
}

#[test]
fn handles_extended_output() {
    let (pane, bytes) = decode_output(b"%extended-output %1 123 : abc\\015").unwrap();
    assert_eq!(pane.as_str(), "%1");
    assert_eq!(bytes, b"abc\r");
}

#[test]
fn empty_output_is_empty_bytes() {
    let (_, bytes) = decode_output(b"%output %7 ").unwrap();
    assert!(bytes.is_empty());
}

#[test]
fn a_listing_whose_separators_tmux_escaped_is_read_like_any_other() {
    let row = ["$0", "base", "5", "@0", "0", "main", "1", "5", "%0", "0", "sh", "/tmp", "42", "80", "24", "1", "0", "0", "0", "80", "24", "0", "", "", ""];
    let plain = labdeck::tmux::list::parse(&format!("{}\n", row.join("\x1f")));
    // tmux 3.4 prints the separator as its octal escape.
    let escaped = labdeck::tmux::list::parse(&format!("{}\n", row.join("\\037")));
    assert_eq!(plain.sessions.len(), 1);
    assert_eq!(plain.sessions[0].windows[0].panes[0].pid, 42);
    assert_eq!(escaped, plain);
}
