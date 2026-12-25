//! Where the tool part (`desk_tool`) is joined to the workspaces.

use std::sync::{Arc, Mutex, MutexGuard};

use crate::desk_tool::hands::Hands;
use crate::desk_tool::{serve, Running, Workspace};

/// The tool part of one workspace, while it is served.
#[derive(Default)]
pub struct Service {
    /// Held while it is started or ended.
    turn: tokio::sync::Mutex<()>,
    running: Mutex<Option<Running>>,
}

impl Service {
    fn running(&self) -> MutexGuard<'_, Option<Running>> {
        self.running.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Serves the workspace in place of what is served. When this returns, no button and no key is
    /// held that a labdeck of before, which was killed, had pressed. `now` tells what the workspace
    /// is once it is this one's turn; None: it is served as it should be.
    pub async fn start(self: &Arc<Self>, hands: Arc<dyn Hands>, now: impl AsyncFnOnce(Option<Workspace>) -> Option<Workspace>) {
        let _one = self.turn.lock().await;
        let served = self.running().as_ref().map(|running| running.workspace().clone());
        let Some(workspace) = now(served).await else { return };
        let service = self.clone();
        // An action at work is ended first, which can take a moment.
        let started = tokio::task::spawn_blocking(move || {
            let last = service.running().take();
            drop(last);
            let running = serve(workspace, hands)?;
            *service.running() = Some(running);
            std::io::Result::Ok(())
        });
        if let Ok(Err(error)) = started.await {
            tracing::warn!(%error, "an agent cannot use the tools of a workspace");
        }
    }

    /// Ends it: what an agent does just now stops, and its button is let go.
    pub async fn stop(self: &Arc<Self>) {
        let _one = self.turn.lock().await;
        let service = self.clone();
        let _ = tokio::task::spawn_blocking(move || {
            let last = service.running().take();
            drop(last);
        })
        .await;
    }

    /// The last page that showed the display has gone.
    pub fn page_left(&self) {
        if let Some(running) = &*self.running() {
            running.page_left();
        }
    }
}
