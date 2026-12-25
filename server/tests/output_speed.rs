//! How fast a pane's output goes through the control client's reading: run by hand with
//! `cargo test --release -p labdeck --test output_speed -- --ignored --nocapture`.

use std::time::Instant;

use labdeck::tmux::control::decode_output;
use labdeck::tmux::graphics::Kept;
use labdeck::tmux::ids::PaneId;

/// Lines of `%output` as tmux writes them: control characters as octal escapes.
fn lines(colours: bool) -> Vec<Vec<u8>> {
    (0..20_000)
        .map(|i| {
            let mut raw = Vec::new();
            for j in 0..100 {
                if colours {
                    raw.extend(format!("\x1b[38;5;{}m", (i + j) % 256).bytes());
                }
                raw.push(33 + ((i + j) % 90) as u8);
            }
            raw.extend(b"\x1b[0m\r\n");
            let mut line = b"%output %3 ".to_vec();
            for b in raw {
                if b < b' ' || b == b'\\' {
                    line.extend(format!("\\{b:03o}").bytes());
                } else {
                    line.push(b);
                }
            }
            line
        })
        .collect()
}

#[test]
#[ignore]
fn output_through_the_control_client() {
    for colours in [false, true] {
        let input = lines(colours);
        let bytes: usize = input.iter().map(Vec::len).sum();
        let kept = Kept::default();
        let pane: PaneId = "%3".parse().unwrap();
        let start = Instant::now();
        let mut decoded = std::time::Duration::ZERO;
        let mut out = 0;
        for _ in 0..5 {
            for line in &input {
                let at = Instant::now();
                let (_, data) = decode_output(line).unwrap();
                decoded += at.elapsed();
                out += kept.feed(&pane, 1, data).0.len();
            }
        }
        let all = start.elapsed();
        let mb = (bytes * 5) as f64 / 1e6;
        println!(
            "colours={colours}: {mb:.0} MB in {:.0} ms ({:.0} MB/s), decoding {:.0} ms, pictures {:.0} ms, {out} bytes out",
            all.as_secs_f64() * 1e3,
            mb / all.as_secs_f64(),
            decoded.as_secs_f64() * 1e3,
            (all - decoded).as_secs_f64() * 1e3
        );
    }
}
