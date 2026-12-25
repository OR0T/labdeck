use std::time::{Duration, Instant};

use base64::Engine;
use labdeck::tmux::graphics::{Found, Graphics, MAX_IMAGE_BYTES, MAX_PANE_BYTES, MAX_PANE_PIXELS, STALE};

/// A 2×2 PNG, as base64.
const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAIAAAD91JpzAAAAEklEQVR4nGP4z8DAAMIg4j8DAB7wA/1vQZA5AAAAAElFTkSuQmCC";

/// A kitty graphics command as Claude Code sends it from inside tmux: wrapped for passthrough,
/// every ESC of the command doubled.
fn wrapped(command: &str) -> Vec<u8> {
    format!("\x1bPtmux;\x1b\x1b_G{command}\x1b\x1b\\\x1b\\").into_bytes()
}

fn bare(command: &str) -> Vec<u8> {
    format!("\x1b_G{command}\x1b\\").into_bytes()
}

fn feed_all(graphics: &mut Graphics, parts: &[&[u8]]) -> (Vec<u8>, Vec<Found>) {
    let mut out = Vec::new();
    let mut found = Vec::new();
    for part in parts {
        let (o, f) = graphics.feed(part);
        out.extend(o);
        found.extend(f);
    }
    (out, found)
}

fn images(found: &[Found]) -> Vec<(u32, u32, u32, String)> {
    found
        .iter()
        .filter_map(|f| match f {
            Found::Image(image) => Some((image.id, image.cols, image.rows, image.png.to_string())),
            Found::Place { .. } | Found::Gone(_) => None,
        })
        .collect()
}

/// The start of a PNG of `width` × `height` pixels, as base64: what the size is read from.
fn png_of(width: u32, height: u32) -> String {
    png_with(b"IHDR", width, height)
}

/// The same with another first chunk in place of the header.
fn png_with(chunk: &[u8; 4], width: u32, height: u32) -> String {
    let mut bytes = b"\x89PNG\r\n\x1a\n\0\0\0\r".to_vec();
    bytes.extend(chunk);
    bytes.extend(width.to_be_bytes());
    bytes.extend(height.to_be_bytes());
    bytes.extend([8, 2, 0, 0, 0, 0, 0, 0, 0]);
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

#[test]
fn a_picture_is_taken_out_of_the_output() {
    let mut graphics = Graphics::default();
    let mut input = b"before ".to_vec();
    input.extend(wrapped(&format!("a=T,U=1,q=2,f=100,i=179,c=8,r=4,p=1;{PNG}")));
    input.extend(b"\x1b[38;5;179m\xf4\x8e\xbb\xae\xcc\x85\xcc\x85 after");
    let (out, found) = graphics.feed(&input);
    assert_eq!(out, b"before \x1b[38;5;179m\xf4\x8e\xbb\xae\xcc\x85\xcc\x85 after");
    assert_eq!(images(&found), vec![(179, 8, 4, PNG.to_string())]);
    assert_eq!(graphics.images().len(), 1);
}

#[test]
fn a_picture_split_anywhere_is_found_whole() {
    let mut whole = b"x\x1b[1m".to_vec();
    whole.extend(wrapped(&format!("a=T,U=1,q=2,f=100,i=7,c=3,r=2;{PNG}")));
    whole.extend(b"y");
    for cut in 0..whole.len() {
        let mut graphics = Graphics::default();
        let (out, found) = feed_all(&mut graphics, &[&whole[..cut], &whole[cut..]]);
        assert_eq!(out, b"x\x1b[1my", "cut at {cut}");
        assert_eq!(images(&found), vec![(7, 3, 2, PNG.to_string())], "cut at {cut}");
    }
    // And one byte at a time.
    let mut graphics = Graphics::default();
    let parts: Vec<&[u8]> = whole.chunks(1).collect();
    let (out, found) = feed_all(&mut graphics, &parts);
    assert_eq!(out, b"x\x1b[1my");
    assert_eq!(images(&found).len(), 1);
}

#[test]
fn a_picture_sent_outside_tmux_passthrough_is_found_too() {
    let mut graphics = Graphics::default();
    let (out, found) = graphics.feed(&bare(&format!("a=T,U=1,f=100,i=3,c=2,r=1;{PNG}")));
    assert!(out.is_empty());
    assert_eq!(images(&found), vec![(3, 2, 1, PNG.to_string())]);
}

#[test]
fn a_picture_sent_in_chunks_is_put_together() {
    let (first, rest) = PNG.split_at(40);
    let (second, third) = rest.split_at(20);
    let mut graphics = Graphics::default();
    let mut input = wrapped(&format!("a=T,U=1,q=2,f=100,i=106,c=27,r=8,p=1,m=1;{first}"));
    input.extend(wrapped(&format!("m=1,q=2;{second}")));
    input.extend(b"between");
    input.extend(wrapped(&format!("m=0,q=2;{third}")));
    let (out, found) = graphics.feed(&input);
    assert_eq!(out, b"between");
    assert_eq!(images(&found), vec![(106, 27, 8, PNG.to_string())]);
}

/// Several kitty graphics commands inside one tmux passthrough wrapper, as real Claude Code
/// 2.1.354 sends every chunked picture and its trailing placement.
fn wrapped_many(commands: &[String]) -> Vec<u8> {
    let mut out = b"\x1bPtmux;".to_vec();
    for command in commands {
        out.extend_from_slice(b"\x1b\x1b_G");
        out.extend_from_slice(command.as_bytes());
        out.extend_from_slice(b"\x1b\x1b\\");
    }
    out.extend_from_slice(b"\x1b\\");
    out
}

#[test]
fn a_chunked_picture_and_placement_inside_one_tmux_passthrough_are_found() {
    let (first, rest) = PNG.split_at(40);
    let (second, third) = rest.split_at(20);
    let mut whole = b"before".to_vec();
    whole.extend(wrapped_many(&[
        format!("a=T,U=1,q=2,f=100,i=241,c=25,r=8,p=1,m=1;{first}"),
        format!("m=1,q=2;{second}"),
        format!("m=0,q=2;{third}"),
        "a=p,U=1,q=2,i=241,c=25,r=8,p=1".to_string(),
    ]));
    whole.extend(b"after");

    let mut graphics = Graphics::default();
    let (out, found) = graphics.feed(&whole);
    assert_eq!(out, b"beforeafter", "no bytes of the passthrough leak as text");
    assert_eq!(images(&found), vec![(241, 25, 8, PNG.to_string())]);
    assert!(found.iter().any(|f| matches!(f, Found::Place { id: 241, cols: 25, rows: 8 })));

    // Split at every byte boundary and one byte at a time.
    for cut in 0..whole.len() {
        let mut graphics = Graphics::default();
        let (out, found) = feed_all(&mut graphics, &[&whole[..cut], &whole[cut..]]);
        assert_eq!(out, b"beforeafter", "cut at {cut}");
        assert_eq!(images(&found), vec![(241, 25, 8, PNG.to_string())], "cut at {cut}");
    }
    let mut graphics = Graphics::default();
    let parts: Vec<&[u8]> = whole.chunks(1).collect();
    let (out, found) = feed_all(&mut graphics, &parts);
    assert_eq!(out, b"beforeafter");
    assert_eq!(images(&found), vec![(241, 25, 8, PNG.to_string())]);
}

#[test]
fn an_oversized_chunked_picture_in_one_passthrough_is_refused_without_leaking() {
    let mut graphics = Graphics::default();
    let piece = "A".repeat(MAX_IMAGE_BYTES / 2 + 4);
    let mut input = wrapped_many(&[
        format!("a=T,U=1,q=2,f=100,i=8,c=1,r=1,m=1;{piece}"),
        format!("m=1,q=2;{piece}"),
        format!("m=0,q=2;{PNG}"),
    ]);
    input.extend(b"ok");
    input.extend(wrapped(&format!("a=T,U=1,q=2,f=100,i=9,c=2,r=1;{PNG}")));
    let (out, found) = graphics.feed(&input);
    assert_eq!(out, b"ok");
    assert_eq!(images(&found), vec![(9, 2, 1, PNG.to_string())]);
}

#[test]
fn three_side_by_side_chunked_pictures_and_placeholders_are_all_found() {
    let (a, b) = PNG.split_at(50);
    let mut graphics = Graphics::default();
    let mut input = Vec::new();
    for (id, cols) in [(100u32, 9u32), (176, 21), (153, 21)] {
        input.extend(wrapped_many(&[
            format!("a=T,U=1,q=2,f=100,i={id},c={cols},r=8,p=1,m=1;{a}"),
            format!("m=0,q=2;{b}"),
            format!("a=p,U=1,q=2,i={id},c={cols},r=8,p=1"),
        ]));
    }
    let (out, found) = graphics.feed(&input);
    assert!(out.is_empty());
    let ids: Vec<u32> = images(&found).into_iter().map(|(id, _, _, _)| id).collect();
    assert_eq!(ids, vec![100, 176, 153]);
    let capture = "  │\x1b[38;5;100m\u{10EEEE}\u{0305}\u{0305}\x1b[38;5;240m││\x1b[38;5;176m\u{10EEEE}\u{0305}\u{0305}\x1b[38;5;240m│\n  │\x1b[38;5;153m\u{10EEEE}\u{0305}\u{0305}\x1b[38;5;240m│\n";
    let seen: Vec<u32> = labdeck::tmux::graphics::placeholder_ids(capture.as_bytes(), 24).into_iter().collect();
    assert_eq!(seen, vec![100, 153, 176]);
}

#[test]
fn a_placement_sends_only_the_size_and_a_delete_forgets_the_picture() {
    let mut graphics = Graphics::default();
    let (_, found) = graphics.feed(&wrapped(&format!("a=t,f=100,i=5,q=2;{PNG}")));
    let Some(Found::Image(first)) = found.first() else { panic!("no picture") };
    let serial = first.serial;
    let (_, found) = graphics.feed(&wrapped("a=p,U=1,q=2,i=5,c=6,r=3"));
    assert!(matches!(found.as_slice(), [Found::Place { id: 5, cols: 6, rows: 3 }]), "{} found", found.len());
    // The picture kept has the new size and is still the same picture.
    let kept = graphics.images();
    assert_eq!((kept[0].cols, kept[0].rows, kept[0].serial), (6, 3, serial));
    let (out, found) = graphics.feed(&wrapped("a=d,d=I,i=5,q=2"));
    assert!(out.is_empty());
    assert!(matches!(found.as_slice(), [Found::Gone(5)]), "{} found", found.len());
    assert!(graphics.images().is_empty());
}

#[test]
fn a_file_or_shared_memory_is_never_read() {
    let mut graphics = Graphics::default();
    // A real PNG as the payload, so only the medium is wrong.
    for medium in ["t=f", "t=s", "t=t"] {
        let (out, found) = graphics.feed(&wrapped(&format!("a=T,U=1,{medium},f=100,i=9,c=2,r=2;{PNG}")));
        assert!(out.is_empty(), "{medium}");
        assert!(found.is_empty(), "{medium}");
    }
    assert!(graphics.images().is_empty());
}

#[test]
fn only_png_is_kept() {
    let mut graphics = Graphics::default();
    // Raw pixels (f=32, the default) and bytes that only claim to be PNG.
    let (_, found) = graphics.feed(&wrapped(&format!("a=T,U=1,i=4,c=1,r=1,s=1,v=1;{PNG}")));
    assert!(found.is_empty());
    let (_, found) = graphics.feed(&wrapped(&format!("a=T,U=1,f=32,i=4,c=1,r=1,s=1,v=1;{PNG}")));
    assert!(found.is_empty());
    let (_, found) = graphics.feed(&wrapped("a=T,U=1,f=100,i=4,c=1,r=1;R0lGODlhAQABAAAAACw="));
    assert!(found.is_empty());
    let (_, found) = graphics.feed(&wrapped("a=T,U=1,f=100,i=4,c=1,r=1;not*base64"));
    assert!(found.is_empty());
}

#[test]
fn a_command_right_after_another_escape_is_still_found() {
    let mut graphics = Graphics::default();
    let mut input = b"\x1b".to_vec();
    input.extend(bare(&format!("a=T,U=1,f=100,i=3,c=2,r=1;{PNG}")));
    input.extend(b"\x1b[31m\x1b");
    input.extend(wrapped(&format!("a=T,U=1,f=100,i=4,c=2,r=1;{PNG}")));
    let (out, found) = graphics.feed(&input);
    assert_eq!(out, b"\x1b\x1b[31m\x1b");
    assert_eq!(images(&found).len(), 2);
}

#[test]
fn other_sequences_pass_through_untouched() {
    let mut graphics = Graphics::default();
    let input: &[u8] = b"\x1b[31mred\x1b[0m \x1bPtmux;\x1b\x1b]52;c;aGk=\x07\x1b\\ \x1b_Xother\x1b\\ \x1b]0;title\x07 \x1bP1$r0m\x1b\\";
    let (out, found) = feed_all(&mut graphics, &[&input[..9], &input[9..20], &input[20..]]);
    assert_eq!(out, input);
    assert!(found.is_empty());
}

#[test]
fn a_command_too_long_is_dropped_and_the_rest_of_it_is_shown_as_text() {
    let mut graphics = Graphics::default();
    let huge = "A".repeat(MAX_IMAGE_BYTES + 1000);
    let mut input = wrapped(&format!("a=T,U=1,f=100,i=8,c=1,r=1;{huge}"));
    input.extend(b"next");
    input.extend(wrapped(&format!("a=T,U=1,f=100,i=9,c=1,r=1;{PNG}")));
    let (out, found) = graphics.feed(&input);
    // What was past the bound is not held back: the terminal shows it, as tmux would.
    assert!(out.ends_with(b"next"), "{:?}", String::from_utf8_lossy(&out[out.len().saturating_sub(40)..]));
    assert!(out.len() < 2000, "{} bytes shown", out.len());
    assert_eq!(images(&found), vec![(9, 1, 1, PNG.to_string())]);
}

#[test]
fn chunks_that_add_up_to_too_much_are_dropped() {
    let mut graphics = Graphics::default();
    let piece = "A".repeat(MAX_IMAGE_BYTES / 2 + 4);
    let mut input = wrapped(&format!("a=T,U=1,f=100,i=8,c=1,r=1,m=1;{piece}"));
    input.extend(wrapped(&format!("m=1;{piece}")));
    input.extend(wrapped(&format!("m=0;{PNG}")));
    let (out, found) = graphics.feed(&input);
    assert!(out.is_empty());
    assert!(found.is_empty());
    assert!(graphics.images().is_empty());
}

#[test]
fn a_pane_keeps_a_bounded_number_of_bytes_newest_first() {
    let mut graphics = Graphics::default();
    // A valid PNG start, padded to a large size.
    let padded = format!("{PNG}{}", "A".repeat(MAX_IMAGE_BYTES / 2 - PNG.len() - 4));
    let count = MAX_PANE_BYTES / padded.len() + 3;
    for id in 1..=count as u32 {
        graphics.feed(&wrapped(&format!("a=T,U=1,f=100,i={id},c=1,r=1;{padded}")));
    }
    let kept = graphics.images();
    let total: usize = kept.iter().map(|image| image.png.len()).sum();
    assert!(total <= MAX_PANE_BYTES, "{total} bytes kept");
    assert!(kept.iter().any(|image| image.id == count as u32), "the newest is kept");
    assert!(kept.iter().all(|image| image.id != 1), "the oldest went");
}

#[test]
fn a_picture_sent_again_under_its_id_replaces_the_old_one() {
    let mut graphics = Graphics::default();
    graphics.feed(&wrapped(&format!("a=T,U=1,f=100,i=2,c=1,r=1;{PNG}")));
    graphics.feed(&wrapped(&format!("a=T,U=1,f=100,i=2,c=4,r=2;{PNG}")));
    let kept = graphics.images();
    assert_eq!(kept.len(), 1);
    assert_eq!((kept[0].cols, kept[0].rows), (4, 2));
}

#[test]
fn an_unfinished_command_holds_back_no_more_than_a_picture() {
    let mut graphics = Graphics::default();
    let (out, _) = graphics.feed(b"\x1bPtmux;\x1b\x1b_Ga=T,f=100,i=1;");
    assert!(out.is_empty());
    let chunk = vec![b'A'; 1024 * 1024];
    let mut shown = 0;
    for _ in 0..(MAX_IMAGE_BYTES / chunk.len() + 4) {
        let (out, found) = graphics.feed(&chunk);
        assert!(found.is_empty());
        shown += out.len();
        assert!(graphics.held() <= MAX_IMAGE_BYTES + 256, "{} bytes held", graphics.held());
    }
    assert!(shown >= 3 * chunk.len(), "output past the bound is shown: {shown}");
    let (out, _) = graphics.feed(b"after");
    assert_eq!(out, b"after");
}

#[test]
fn a_bare_command_ends_at_an_escape_that_does_not_end_it_or_at_can_or_sub() {
    let mut graphics = Graphics::default();
    // `printf '\e_G'`, then a coloured prompt: the colour's ESC ends the command.
    let (out, found) = graphics.feed(b"\x1b_G");
    assert!(out.is_empty() && found.is_empty());
    let (out, _) = graphics.feed(b"\x1b[32muser$\x1b[0m ");
    assert_eq!(out, b"\x1b[32muser$\x1b[0m ");
    for cancel in [0x18u8, 0x1a] {
        let mut input = b"\x1b_Ga=T,f=100,i=1;iVBOR".to_vec();
        input.push(cancel);
        input.extend(b"after");
        let (out, found) = graphics.feed(&input);
        assert_eq!(out, b"after", "{cancel:#x}");
        assert!(found.is_empty());
    }
    // Wrapped, a single ESC that is not doubled ends it too.
    let (out, _) = graphics.feed(b"\x1bPtmux;\x1b\x1b_Ga=T;iVBOR\x1b[1mbold");
    assert_eq!(out, b"\x1b[1mbold");
}

#[test]
fn a_command_still_open_after_a_while_is_dropped_and_output_shows_again() {
    let start = Instant::now();
    for opening in [&b"\x1b_G"[..], b"\x1bPtmux;\x1b\x1b_Ga=T,f=100,i=1;iVBOR"] {
        let mut graphics = Graphics::default();
        let (out, _) = graphics.feed_at(opening, start);
        assert!(out.is_empty());
        // Within the bound, what follows is still taken as part of it, as tmux takes it.
        let (out, _) = graphics.feed_at(b"NOW", start + STALE / 2);
        assert!(out.is_empty(), "{:?}", String::from_utf8_lossy(&out));
        let (out, _) = graphics.feed_at(b"LATER", start + STALE + Duration::from_millis(10));
        assert_eq!(out, b"LATER", "after {opening:?}");
    }
    // The start of one that stopped there is dropped the same way.
    let mut graphics = Graphics::default();
    graphics.feed_at(b"\x1bPtmux;\x1b", start);
    let (out, _) = graphics.feed_at(b"LATER", start + STALE + Duration::from_millis(10));
    assert_eq!(out, b"\x1bPtmux;\x1bLATER", "what was held is given back, as it came");
    // An escape sequence split across a pause keeps its ESC.
    let mut graphics = Graphics::default();
    graphics.feed_at(b"\x1b", start);
    let (out, _) = graphics.feed_at(b"[31mred", start + STALE + Duration::from_millis(10));
    assert_eq!(out, b"\x1b[31mred");
}

#[test]
fn only_a_png_header_inline_and_well_formed_base64_is_taken() {
    let mut graphics = Graphics::default();
    // A PNG signature followed by another chunk than the header.
    let (_, found) = graphics.feed(&wrapped(&format!("a=T,U=1,f=100,i=1,c=1,r=1;{}", png_with(b"IDAT", 10, 10))));
    assert!(found.is_empty());
    // Compressed (o=z): the bytes are not the PNG.
    let (_, found) = graphics.feed(&wrapped(&format!("a=T,U=1,f=100,o=z,i=1,c=1,r=1;{PNG}")));
    assert!(found.is_empty());
    // Base64 whose length leaves one character over cannot be decoded.
    let (_, found) = graphics.feed(&wrapped(&format!("a=T,U=1,f=100,i=1,c=1,r=1;{PNG}A")));
    assert!(found.is_empty());
    let (_, found) = graphics.feed(&wrapped(&format!("a=T,U=1,f=100,i=1,c=1,r=1;{PNG}")));
    assert_eq!(found.len(), 1);
}

#[test]
fn a_pane_keeps_a_bounded_number_of_pixels_newest_first() {
    // A few bytes that claim 8192 × 3906 pixels: within one picture's limit, and a browser
    // decodes each to 128 MB.
    let mut graphics = Graphics::default();
    for id in 1..=20 {
        graphics.feed(&wrapped(&format!("a=T,U=1,f=100,i={id},c=1,r=1;{}", png_of(8192, 3906))));
    }
    let kept = graphics.images();
    let pixels: u64 = kept.iter().map(|image| image.width as u64 * image.height as u64).sum();
    assert!(pixels <= MAX_PANE_PIXELS, "{pixels} pixels kept");
    assert!(!kept.is_empty() && kept.iter().any(|image| image.id == 20), "the newest is kept");
    assert!(kept.iter().all(|image| image.id != 1));
}

#[test]
fn a_picture_too_large_in_pixels_is_refused() {
    let mut graphics = Graphics::default();
    for (width, height, kept) in [(8192, 3000, true), (8193, 10, false), (10, 8193, false), (8192, 4096, false), (0, 10, false)] {
        let (_, found) = graphics.feed(&wrapped(&format!("a=T,U=1,f=100,i=1,c=1,r=1;{}", png_of(width, height))));
        assert_eq!(found.len(), kept as usize, "{width}×{height}");
    }
}

mod kept {
    use super::{wrapped, PNG};
    use labdeck::tmux::graphics::{Kept, MAX_IMAGE_BYTES, MAX_KEPT_BYTES, MAX_KEPT_PIXELS, STALE};
    use labdeck::tmux::ids::PaneId;

    fn pane(n: u32) -> PaneId {
        format!("%{n}").parse().unwrap()
    }

    #[test]
    fn pictures_are_kept_per_pane_until_the_pane_is_gone() {
        let kept = Kept::default();
        let (out, found) = kept.feed(&pane(1), 1, wrapped(&format!("a=T,U=1,f=100,i=3,c=1,r=1;{PNG}")));
        assert!(out.is_empty());
        assert_eq!(found.len(), 1);
        let (out, _) = kept.feed(&pane(2), 1, b"plain".to_vec());
        assert_eq!(out, b"plain");
        assert_eq!(kept.images(&pane(1)).len(), 1);
        assert!(kept.images(&pane(2)).is_empty());
        kept.retain(|p| *p != pane(1));
        assert!(kept.images(&pane(1)).is_empty());
    }

    #[test]
    fn all_panes_together_keep_a_bounded_number_of_bytes() {
        let kept = Kept::default();
        let padded = format!("{PNG}{}", "A".repeat(MAX_IMAGE_BYTES - PNG.len() - 8));
        let panes = MAX_KEPT_BYTES / padded.len() + 4;
        for n in 0..panes as u32 {
            kept.feed(&pane(n), 1, wrapped(&format!("a=T,U=1,f=100,i=1,c=1,r=1;{padded}")));
        }
        let total: usize = (0..panes as u32).flat_map(|n| kept.images(&pane(n))).map(|i| i.png.len()).sum();
        assert!(total <= MAX_KEPT_BYTES, "{total} bytes kept");
        assert_eq!(kept.images(&pane(panes as u32 - 1)).len(), 1, "the pane that drew last keeps its picture");
        assert!(kept.images(&pane(0)).is_empty(), "the pane that drew first lost its picture");
    }

    #[test]
    fn all_panes_together_keep_a_bounded_number_of_pixels() {
        let kept = Kept::default();
        for n in 0..20 {
            for id in 1..=2 {
                kept.feed(&pane(n), 1, wrapped(&format!("a=T,U=1,f=100,i={id},c=1,r=1;{}", super::png_of(8192, 3906))));
            }
        }
        let pixels: u64 = (0..20).flat_map(|n| kept.images(&pane(n))).map(|image| image.width as u64 * image.height as u64).sum();
        assert!(pixels <= MAX_KEPT_PIXELS, "{pixels} pixels kept");
        assert_eq!(kept.images(&pane(19)).len(), 2, "the pane that drew last keeps its pictures");
    }

    #[test]
    fn a_pane_that_loses_its_pictures_to_the_others_keeps_reading_the_command_it_is_in() {
        let padded = format!("{PNG}{}", "A".repeat(MAX_IMAGE_BYTES - PNG.len() - 8));
        // On a busy machine the others may take longer than a command is waited for: tried again.
        for _ in 0..20 {
            let kept = Kept::default();
            kept.feed(&pane(0), 1, wrapped(&format!("a=T,U=1,f=100,i=1,c=1,r=1;{padded}")));
            let began = std::time::Instant::now();
            let (out, _) = kept.feed(&pane(0), 1, b"\x1bPtmux;\x1b\x1b_Ga=T,U=1,f=100,i=2,c=1,r=1;".to_vec());
            assert!(out.is_empty());
            for n in 1..=(MAX_KEPT_BYTES / padded.len() + 2) as u32 {
                kept.feed(&pane(n), 1, wrapped(&format!("a=T,U=1,f=100,i=1,c=1,r=1;{padded}")));
            }
            assert!(kept.images(&pane(0)).is_empty(), "pane 0 lost its picture");
            let (out, found) = kept.feed(&pane(0), 1, format!("{PNG}\x1b\x1b\\\x1b\\").into_bytes());
            if began.elapsed() >= STALE {
                continue;
            }
            assert!(out.is_empty(), "the rest of the command is not shown: {:?}", String::from_utf8_lossy(&out));
            assert_eq!(found.len(), 1);
            return;
        }
        panic!("the machine is too slow for this test");
    }

    #[test]
    fn a_command_cut_off_with_its_client_does_not_swallow_the_next_client_s_output() {
        let kept = Kept::default();
        let (out, _) = kept.feed(&pane(1), 1, b"\x1bPtmux;\x1b\x1b_Ga=T,f=100,i=1;iVBOR".to_vec());
        assert!(out.is_empty());
        // That client stopped; the next one reads the pane from wherever it is now.
        let (out, _) = kept.feed(&pane(1), 2, b"prompt$ ".to_vec());
        assert_eq!(out, b"prompt$ ");
    }
}

mod placeholders {
    use labdeck::tmux::graphics::placeholder_ids;

    /// A placeholder cell with its row and column marks (0 → U+0305, 1 → U+030D).
    fn cell(row: usize, col: usize) -> String {
        let marks = ['\u{0305}', '\u{030D}', '\u{030E}', '\u{0310}'];
        format!("\u{10EEEE}{}{}", marks[row], marks[col])
    }

    #[test]
    fn the_ids_on_the_screen_are_read_from_the_colour_of_their_cells() {
        let capture = format!(
            "history \x1b[38;5;9m{}\x1b[0m\nplain\n\x1b[38;5;42m{}{}\x1b[39m text\n\x1b[38;2;255;7;68m{}\x1b[m\n",
            cell(0, 0),
            cell(0, 0),
            cell(0, 1),
            cell(0, 0)
        );
        // The first line is history: three lines are on the screen.
        let ids = placeholder_ids(capture.as_bytes(), 3);
        assert_eq!(ids.into_iter().collect::<Vec<_>>(), vec![42, 0xff0744]);
    }

    #[test]
    fn a_third_mark_gives_the_id_its_high_byte_and_cells_without_a_colour_have_none() {
        let third = '\u{030E}'; // 2
        let capture = format!("\x1b[38;5;7m\u{10EEEE}\u{0305}\u{0305}{third}\x1b[0m\u{10EEEE}\u{0305}\u{0305}\n");
        let ids = placeholder_ids(capture.as_bytes(), 24);
        assert_eq!(ids.into_iter().collect::<Vec<_>>(), vec![7 + 2 * 0x100_0000]);
    }

    #[test]
    fn a_colour_set_in_a_longer_sgr_or_with_colons_still_counts() {
        let capture = format!("\x1b[1;38;5;12;48;5;3m{}\x1b[22;39m\x1b[38:2::0:1:2m{}\x1b[0m\n", cell(0, 0), cell(0, 0));
        let ids = placeholder_ids(capture.as_bytes(), 24);
        assert_eq!(ids.into_iter().collect::<Vec<_>>(), vec![12, 0x000102]);
    }

    #[test]
    fn a_screen_without_placeholders_names_none() {
        assert!(placeholder_ids(b"\x1b[38;5;42mhello\x1b[0m\n$ ", 24).is_empty());
    }

    #[test]
    fn an_out_of_range_palette_colour_and_high_mark_never_overflow() {
        // Out-of-range 256-colour index with a third diacritic must not panic or corrupt ids.
        let capture = format!("\x1b[38;5;4294967295m\u{10EEEE}\u{0305}\u{0305}\u{030D}\x1b[38;5;7m{}\n", cell(0, 0));
        let ids = placeholder_ids(capture.as_bytes(), 24);
        assert_eq!(ids.into_iter().collect::<Vec<_>>(), vec![7, 1 << 24]);
    }
}

mod kept_more {
    use super::{wrapped, PNG};
    use labdeck::tmux::graphics::Kept;
    use labdeck::tmux::ids::PaneId;

    fn pane(n: u32) -> PaneId {
        format!("%{n}").parse().unwrap()
    }

    /// Another 1×1 PNG, as base64.
    const OTHER: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";

    #[test]
    fn one_id_in_two_panes_is_two_pictures() {
        let kept = Kept::default();
        kept.feed(&pane(1), 1, wrapped(&format!("a=T,U=1,f=100,i=5,c=1,r=1;{PNG}")));
        kept.feed(&pane(2), 1, wrapped(&format!("a=T,U=1,f=100,i=5,c=2,r=2;{OTHER}")));
        let one = kept.images(&pane(1));
        let two = kept.images(&pane(2));
        assert_eq!((one.len(), two.len()), (1, 1));
        assert_eq!(&*one[0].png, PNG);
        assert_eq!(&*two[0].png, OTHER);
        // Deleting it in one pane leaves the other's.
        kept.feed(&pane(1), 1, b"\x1b_Ga=d,d=i,i=5\x1b\\".to_vec());
        assert!(kept.images(&pane(1)).is_empty());
        assert_eq!(kept.images(&pane(2)).len(), 1);
    }

    #[test]
    fn a_picture_sent_again_under_its_id_replaces_the_bytes_kept() {
        let kept = Kept::default();
        kept.feed(&pane(1), 1, wrapped(&format!("a=T,U=1,f=100,i=9,c=1,r=1;{PNG}")));
        let first = kept.images(&pane(1))[0].serial;
        kept.feed(&pane(1), 1, wrapped(&format!("a=T,U=1,f=100,i=9,c=1,r=1;{OTHER}")));
        let images = kept.images(&pane(1));
        assert_eq!(images.len(), 1);
        assert_eq!(&*images[0].png, OTHER);
        assert_ne!(images[0].serial, first, "a new serial, so every page gets the new bytes");
    }

    #[test]
    fn a_picture_in_chunks_cut_off_by_a_new_reader_is_dropped_and_the_next_one_is_kept() {
        let kept = Kept::default();
        let (head, tail) = PNG.split_at(40);
        // The first reader sees the first chunk, as Claude Code sends a large picture.
        let (out, found) = kept.feed(&pane(1), 1, format!("\x1b_Ga=T,U=1,q=2,f=100,i=129,c=3,r=2,p=1,m=1;{head}\x1b\\").into_bytes());
        assert!(out.is_empty() && found.is_empty());
        // It stopped; a new reader reads the rest: the last chunk, then the placement.
        let rest = format!("\x1b_Gm=0,q=2;{tail}\x1b\\\x1b_Ga=p,U=1,q=2,i=129,c=3,r=2,p=1\x1b\\after");
        let (out, found) = kept.feed(&pane(1), 2, rest.into_bytes());
        assert_eq!(out, b"after", "no part of the picture is shown as text");
        assert!(found.is_empty(), "half a picture is not kept");
        assert!(kept.images(&pane(1)).is_empty());
        // The program sends it again whole (on a redraw): kept.
        let again = format!("\x1b_Ga=T,U=1,q=2,f=100,i=129,c=3,r=2,p=1,m=1;{head}\x1b\\\x1b_Gm=0,q=2;{tail}\x1b\\");
        let (_, found) = kept.feed(&pane(1), 2, again.into_bytes());
        assert_eq!(found.len(), 1);
        assert_eq!(&*kept.images(&pane(1))[0].png, PNG);
    }

    #[test]
    fn a_stale_client_draining_behind_a_newer_one_does_not_interrupt_its_picture() {
        let kept = Kept::default();
        let (head, tail) = PNG.split_at(40);
        // Client 2 starts reading a chunked picture.
        let (out, found) = kept.feed(&pane(1), 2, format!("\x1b_Ga=T,U=1,q=2,f=100,i=7,c=2,r=1,m=1;{head}\x1b\\").into_bytes());
        assert!(out.is_empty() && found.is_empty());
        // Client 1 (stopped, still draining its pipe) feeds stale output and a stale picture/delete.
        let stale = format!("stale\x1b_Ga=T,U=1,q=2,f=100,i=99,c=1,r=1;{OTHER}\x1b\\\x1b_Ga=d,d=a\x1b\\");
        let (out, found) = kept.feed(&pane(1), 1, stale.into_bytes());
        assert!(out.is_empty() && found.is_empty());
        // Client 2 finishes its chunked picture untouched.
        let (out, found) = kept.feed(&pane(1), 2, format!("\x1b_Gm=0,q=2;{tail}\x1b\\done").into_bytes());
        assert_eq!(out, b"done");
        assert_eq!(found.len(), 1);
        let images = kept.images(&pane(1));
        assert_eq!(images.len(), 1);
        assert_eq!((images[0].id, &*images[0].png), (7, PNG));
    }

    #[test]
    fn pruning_dead_panes_keeps_a_pane_that_started_drawing_after_the_snapshot() {
        let kept = Kept::default();
        kept.feed(&pane(1), 1, wrapped(&format!("a=T,U=1,f=100,i=1,c=1,r=1;{PNG}")));
        let candidates = kept.panes();
        // Pane 2 draws while `list-panes` is in flight; `alive` only knew about no live panes.
        kept.feed(&pane(2), 1, wrapped(&format!("a=T,U=1,f=100,i=2,c=1,r=1;{OTHER}")));
        let alive: std::collections::HashSet<&str> = std::collections::HashSet::new();
        kept.retain(|p| !candidates.contains(p) || alive.contains(p.as_str()));
        assert!(kept.images(&pane(1)).is_empty(), "the dead pane in the snapshot went");
        assert_eq!(kept.images(&pane(2)).len(), 1, "the new pane stayed");
    }
}
