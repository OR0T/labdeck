//! The connection of a page to a workspace's display, as it goes through the relay.

use std::pin::Pin;
use std::sync::Arc;
use std::task::{ready, Context, Poll};

use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

use super::control::Control;
use super::service::Service;

/// A page that shows the display of a workspace, until this is dropped.
pub struct Page {
    control: Arc<Control>,
    service: Arc<Service>,
}

impl Page {
    pub(super) fn new(control: Arc<Control>, service: Arc<Service>) -> Page {
        control.page_came();
        Page { control, service }
    }
}

impl Drop for Page {
    fn drop(&mut self) {
        // One page takes the display from another: that one comes before this one goes.
        if self.control.page_went() {
            self.service.page_left();
        }
    }
}

/// What the page sends, on its way to xpra. Keys, clicks and the wheel are the owner's hands on the
/// tool, and so is a text the page puts on the clipboard (Hangul goes to a program so, with Ctrl+V a
/// moment later). They are noted before xpra has them: an agent does nothing that it decided on
/// before them, and one that pastes takes the clipboard only when none came lately.
pub struct Heard<S> {
    stream: S,
    frames: Frames,
    control: Option<Arc<Control>>,
}

impl<S> Heard<S> {
    pub fn new(stream: S, page: Option<&Page>) -> Heard<S> {
        Heard { stream, frames: Frames::default(), control: page.map(|page| page.control.clone()) }
    }
}

impl<S: AsyncRead + Unpin> AsyncRead for Heard<S> {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<std::io::Result<()>> {
        let before = buf.filled().len();
        ready!(Pin::new(&mut self.stream).poll_read(cx, buf))?;
        if self.frames.used(&buf.filled()[before..]) {
            if let Some(control) = &self.control {
                control.used();
            }
        }
        Poll::Ready(Ok(()))
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for Heard<S> {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &[u8]) -> Poll<std::io::Result<usize>> {
        Pin::new(&mut self.stream).poll_write(cx, buf)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.stream).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(cx)
    }
}

/// xpra's packets for the owner's hands. The page sends every packet as a WebSocket message of its
/// own: 8 bytes, the mark of a list, and the name of the packet.
const HANDS: [&[u8]; 8] = [
    b"key-action", b"button-action", b"wheel-motion", b"clipboard-token",
    b"keyboard-event", b"pointer-button", b"pointer-wheel", b"clipboard-data",
];
/// As much of a message as is looked at.
const START: usize = 32;

/// Goes through the frames a browser sends on a WebSocket (RFC 6455).
#[derive(Default)]
struct Frames {
    head: Vec<u8>,
    /// The mask starts over in each frame, even in the middle of one packet.
    mask: [u8; 4],
    left: u64,
    offset: usize,
    control: bool,
    start: Vec<u8>,
}

impl Frames {
    /// Whether the bytes complete the start of such a packet.
    fn used(&mut self, mut bytes: &[u8]) -> bool {
        let mut used = false;
        while !bytes.is_empty() {
            if self.left == 0 {
                self.head.push(bytes[0]);
                bytes = &bytes[1..];
                let Some(&second) = self.head.get(1) else { continue };
                let wide = match second & 0x7f {
                    126 => 2,
                    127 => 8,
                    _ => 0,
                };
                let masked = if second & 0x80 != 0 { 4 } else { 0 };
                if self.head.len() == 2 + wide + masked {
                    let length = &self.head[2..2 + wide];
                    self.left = if wide == 0 { u64::from(second & 0x7f) } else { length.iter().fold(0, |sum, byte| sum << 8 | u64::from(*byte)) };
                    self.mask = [0; 4];
                    self.mask[..masked].copy_from_slice(&self.head[2 + wide..]);
                    let opcode = self.head[0] & 0x0f;
                    self.control = opcode >= 8;
                    if !self.control && opcode != 0 {
                        self.start.clear();
                    }
                    self.offset = self.start.len();
                    self.head.clear();
                }
                continue;
            }
            let here = bytes.len().min(usize::try_from(self.left).unwrap_or(usize::MAX));
            let wanted = START - self.start.len();
            if !self.control && wanted > 0 {
                let from = self.start.len() - self.offset;
                self.start.extend(bytes[..here].iter().take(wanted).enumerate().map(|(i, byte)| byte ^ self.mask[(from + i) % 4]));
                let name = || HANDS.iter().any(|name| memchr::memmem::find(&self.start, name).is_some());
                if (self.start.len() == START || here as u64 == self.left) && name() {
                    used = true;
                    self.start.resize(START, 0); // already counted, including any continuations
                }
            }
            self.left -= here as u64;
            bytes = &bytes[here..];
        }
        used
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(payload: &[u8]) -> Vec<u8> {
        let mask = [7, 201, 3, 90];
        let mut frame = vec![0x82];
        match payload.len() {
            n @ ..126 => frame.push(0x80 | n as u8),
            n @ 126..0x10000 => {
                frame.push(0x80 | 126);
                frame.extend((n as u16).to_be_bytes());
            }
            n => {
                frame.push(0x80 | 127);
                frame.extend((n as u64).to_be_bytes());
            }
        }
        frame.extend(mask);
        frame.extend(payload.iter().enumerate().map(|(i, byte)| byte ^ mask[i % 4]));
        frame
    }

    fn packet(name: &str, size: usize) -> Vec<u8> {
        let mut packet = b"P\x10\0\0\0\0\0\0\xcb".to_vec();
        packet.push(0x80 + name.len() as u8);
        packet.extend(name.as_bytes());
        packet.resize(packet.len() + size, b'x');
        packet
    }

    #[test]
    fn a_ping_between_fragments_does_not_hide_or_repeat_the_owners_key() {
        let key = packet("keyboard-event", 60);
        for split in 1..key.len() {
            let mut first = frame(&key[..split]);
            first[0] = 0x02;
            let mut ping = frame(b"key-action");
            ping[0] = 0x89;
            let mut last = frame(&key[split..]);
            last[0] = 0x80;
            let mut frames = Frames::default();
            let bytes = [first, ping, last].concat();
            assert_eq!(bytes.chunks(1).filter(|part| frames.used(part)).count(), 1, "split {split}");
        }
    }

    #[test]
    fn the_owners_hands_are_heard_however_the_bytes_come() {
        let others: Vec<u8> = [frame(b""), frame(&packet("pointer-position", 0)), frame(&packet("clipboard-contents", 70_000)), frame(&packet("ping", 200))].concat();
        // A program's name for it inside another packet is not one.
        let quoted = frame(&[packet("pointer-position", 40), b"key-action".to_vec()].concat());
        for size in [0, 5, 300, 70_000] {
            for step in [1, 7, 100_000] {
                let mut frames = Frames::default();
                let mut hear = |bytes: &[u8]| bytes.chunks(step).filter(|part| frames.used(part)).count();
                assert_eq!(hear(&others), 0);
                assert_eq!(hear(&quoted), 0);
                // Told no later than with the packet's last byte, and once.
                for name in [
                    "key-action", "button-action", "wheel-motion", "clipboard-token",
                    "keyboard-event", "pointer-button", "pointer-wheel", "clipboard-data",
                ] {
                    assert_eq!(hear(&frame(&packet(name, size))), 1, "{name} {size} {step}");
                }
                assert_eq!(hear(&others), 0);
            }
        }
    }
}
