//! Taking new releases of the app by itself, as the server does (server/src/update.rs).
//!
//! A minute after the app starts, and every 6 hours after that, it asks this repository's
//! latest release for `latest.json`. When that names a newer version, it downloads the signed
//! app, checks the signature against the key in tauri.conf.json and puts it in place of this
//! one. The new version runs from the next start; the menu item "labdeck … 설치됨 — 다시 시작"
//! starts it now. The same item checks at once when nothing is waiting.

use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::menu::MenuItem;
use tauri::AppHandle;
use tauri_plugin_updater::UpdaterExt;

const FIRST: Duration = Duration::from_secs(60);
const EVERY: Duration = Duration::from_secs(6 * 3600);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Phase {
    Idle,
    Checking,
    UpToDate,
    Failed,
    Downloading(String),
    /// Installed on disk; runs from the next start.
    Ready(String),
}

impl Phase {
    pub fn label(&self) -> String {
        match self {
            Phase::Idle => "업데이트 확인…".into(),
            Phase::Checking => "업데이트 확인 중…".into(),
            Phase::UpToDate => "최신 버전입니다 — 다시 확인".into(),
            Phase::Failed => "업데이트 확인 실패 — 다시 시도".into(),
            Phase::Downloading(v) => format!("labdeck {v} 받는 중…"),
            Phase::Ready(v) => format!("labdeck {v} 설치됨 — 다시 시작"),
        }
    }

    pub fn clickable(&self) -> bool {
        !matches!(self, Phase::Checking | Phase::Downloading(_))
    }
}

pub struct Updates {
    phase: Mutex<Phase>,
    item: Mutex<Option<MenuItem<tauri::Wry>>>,
}

impl Updates {
    pub fn new() -> Arc<Self> {
        Arc::new(Self { phase: Mutex::new(Phase::Idle), item: Mutex::new(None) })
    }

    pub fn phase(&self) -> Phase {
        self.phase.lock().unwrap().clone()
    }

    pub fn attach(&self, item: MenuItem<tauri::Wry>) {
        *self.item.lock().unwrap() = Some(item);
        self.show();
    }

    fn set(&self, phase: Phase) {
        *self.phase.lock().unwrap() = phase;
        self.show();
    }

    fn show(&self) {
        let phase = self.phase();
        if let Some(item) = self.item.lock().unwrap().as_ref() {
            let _ = item.set_text(phase.label());
            let _ = item.set_enabled(phase.clickable());
        }
    }

    /// Starts the checks every few hours.
    pub fn watch(self: &Arc<Self>, app: &AppHandle) {
        let (me, app) = (Arc::clone(self), app.clone());
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(FIRST).await;
            loop {
                if matches!(me.phase(), Phase::Ready(_)) {
                    return;
                }
                me.look(&app).await;
                tokio::time::sleep(EVERY).await;
            }
        });
    }

    /// The menu item: checks now, or restarts into a version already installed.
    pub fn clicked(self: &Arc<Self>, app: &AppHandle) -> bool {
        match self.phase() {
            Phase::Ready(_) => true,
            phase if phase.clickable() => {
                let (me, app) = (Arc::clone(self), app.clone());
                tauri::async_runtime::spawn(async move { me.look(&app).await });
                false
            }
            _ => false,
        }
    }

    async fn look(&self, app: &AppHandle) {
        {
            let mut phase = self.phase.lock().unwrap();
            if !phase.clickable() || matches!(*phase, Phase::Ready(_)) {
                return;
            }
            *phase = Phase::Checking;
        }
        self.show();
        match self.take(app).await {
            Ok(Some(version)) => self.set(Phase::Ready(version)),
            Ok(None) => self.set(Phase::UpToDate),
            Err(why) => {
                eprintln!("update: {why}");
                self.set(Phase::Failed);
            }
        }
    }

    async fn take(&self, app: &AppHandle) -> Result<Option<String>, String> {
        let updater = app.updater().map_err(|e| e.to_string())?;
        let Some(update) = updater.check().await.map_err(|e| e.to_string())? else {
            return Ok(None);
        };
        let version = update.version.clone();
        self.set(Phase::Downloading(version.clone()));
        update.download_and_install(|_, _| {}, || {}).await.map_err(|e| e.to_string())?;
        Ok(Some(version))
    }
}

#[cfg(test)]
mod tests {
    use super::Phase;

    #[test]
    fn only_a_check_or_download_in_progress_cannot_be_clicked() {
        assert!(Phase::Idle.clickable());
        assert!(Phase::UpToDate.clickable());
        assert!(Phase::Failed.clickable());
        assert!(Phase::Ready("1.4.0".into()).clickable());
        assert!(!Phase::Checking.clickable());
        assert!(!Phase::Downloading("1.4.0".into()).clickable());
    }

    #[test]
    fn a_ready_update_names_its_version() {
        assert_eq!(Phase::Ready("1.4.0".into()).label(), "labdeck 1.4.0 설치됨 — 다시 시작");
    }
}
