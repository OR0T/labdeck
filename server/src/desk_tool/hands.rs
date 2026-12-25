//! What the tool part of a workspace is told of the owner, and what it tells of itself.

/// The owner's hands on one workspace.
pub trait Hands: Send + Sync {
    /// Whether the owner has stopped the agent: nothing may be done until they let it go on.
    fn paused(&self) -> bool;
    /// How long ago the owner last used the tool's window, or sent it something they had copied;
    /// None: never.
    fn last_used(&self) -> Option<std::time::Duration>;
    /// Whether a page shows the display. Without one nobody's hand holds a button or a key there.
    fn watched(&self) -> bool;
    /// How long ago the owner last typed into the workspace's terminal.
    fn last_typed(&self) -> Option<std::time::Duration>;
    /// The process group that was in front there when the owner typed something which they have not
    /// ended with Enter; None: they have begun nothing.
    fn begun(&self) -> Option<u32>;
    /// Held from the last look at `paused` until something is sent. A pause waits for it, so
    /// that nothing is sent after it.
    fn sending(&self) -> std::sync::MutexGuard<'_, ()>;
    /// An agent asks for something, if only to look.
    fn asked(&self);
    /// What the agent does now, for the line over the tool's screen; None: nothing.
    fn tell(&self, state: Doing, what: Option<String>);
}

/// What the agent is at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Doing {
    Idle,
    /// It uses the tool's window or the terminal.
    Acting,
    /// It waits for the owner's hands to leave them.
    Waiting,
}
