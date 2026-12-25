use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};

static NEXT: AtomicU32 = AtomicU32::new(0);

/// A tmux server on its own socket, so tests never touch the user's sessions.
pub struct TestTmux {
    pub socket: String,
}

impl TestTmux {
    /// Picks a socket name without starting a server.
    pub fn unstarted() -> TestTmux {
        let n = NEXT.fetch_add(1, Ordering::SeqCst);
        TestTmux { socket: format!("labdeck-test-{}-{n}", std::process::id()) }
    }

    /// Starts a server with one session named `base` running /bin/sh. The window is named so
    /// that tmux does not rename it a moment later, which would count as a change.
    pub fn start() -> TestTmux {
        let tmux = TestTmux::unstarted();
        tmux.run(&["new-session", "-d", "-s", "base", "-n", "main", "-x", "80", "-y", "24", "/bin/sh"]);
        tmux.run(&["set-option", "-g", "default-shell", "/bin/sh"]);
        tmux
    }

    pub fn try_run(&self, args: &[&str]) -> Result<String, String> {
        let output = Command::new(super::tmux_bin())
            .env_remove("TMUX")
            // Run inside a session labdeck made, the tests would otherwise inherit it.
            .env_remove("CLAUDE_CODE_FORCE_TERMINAL_IMAGES")
            .args(["-L", &self.socket, "-f", "/dev/null"])
            .args(args)
            .output()
            .unwrap();
        if output.status.success() {
            Ok(String::from_utf8_lossy(&output.stdout).trim_end().to_string())
        } else {
            Err(String::from_utf8_lossy(&output.stderr).to_string())
        }
    }

    pub fn run(&self, args: &[&str]) -> String {
        self.try_run(args).unwrap_or_else(|e| panic!("tmux {args:?} failed: {e}"))
    }

    pub fn alive(&self) -> bool {
        self.try_run(&["list-sessions"]).is_ok()
    }

    /// The visible text of a pane.
    pub fn screen(&self, pane: &str) -> String {
        self.run(&["capture-pane", "-p", "-t", pane])
    }

    /// Waits until the pane shows `needle`, or panics with what it shows instead.
    pub fn wait_for(&self, pane: &str, needle: &str) {
        for _ in 0..50 {
            if self.screen(pane).contains(needle) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        panic!("pane {pane} never showed {needle:?}; it shows:\n{}", self.screen(pane));
    }
}

impl Drop for TestTmux {
    fn drop(&mut self) {
        let _ = self.try_run(&["kill-server"]);
    }
}
