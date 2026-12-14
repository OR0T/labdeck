//! What the close button does to the main window.
//!
//! Closing hides the window and the app keeps running. A full-screen window
//! has a Space of its own, and hiding it there leaves that Space black, so a
//! full-screen window first leaves full screen and is hidden once it has.

use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Debug, PartialEq, Eq)]
pub enum OnClose {
    Hide,
    LeaveFullScreen,
}

#[derive(Default)]
pub struct Closing {
    hide_when_out: AtomicBool,
}

impl Closing {
    pub fn close_requested(&self, full_screen: bool) -> OnClose {
        if full_screen {
            self.hide_when_out.store(true, Ordering::SeqCst);
            OnClose::LeaveFullScreen
        } else {
            OnClose::Hide
        }
    }

    /// Called on each resize; true when the window should be hidden now.
    /// The window reports a resize once it is out of full screen.
    pub fn resized(&self, full_screen: bool) -> bool {
        !full_screen && self.hide_when_out.swap(false, Ordering::SeqCst)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_that_is_not_full_screen_is_hidden_at_once() {
        let closing = Closing::default();
        assert_eq!(closing.close_requested(false), OnClose::Hide);
        assert!(!closing.resized(false));
    }

    #[test]
    fn a_full_screen_window_leaves_full_screen_and_is_hidden_once_out() {
        let closing = Closing::default();
        assert_eq!(closing.close_requested(true), OnClose::LeaveFullScreen);
        // Resizes during the animation come while it is still full screen.
        assert!(!closing.resized(true));
        assert!(closing.resized(false));
        // Later resizes, such as the user's own, hide nothing.
        assert!(!closing.resized(false));
    }

    #[test]
    fn leaving_full_screen_without_closing_hides_nothing() {
        let closing = Closing::default();
        assert!(!closing.resized(false));
    }
}
