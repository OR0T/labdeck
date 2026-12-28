//! Windows exits when the updater starts the installer. Background checks may
//! download a signed package, but only the menu's install action can run it.

use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::Duration;
use tauri::menu::MenuItem;
use tauri::{AppHandle, Manager};
use tauri_plugin_updater::{Update, UpdaterExt};

const FIRST: Duration = Duration::from_secs(60);
const EVERY: Duration = Duration::from_secs(6 * 3600);

pub enum Phase<P> {
    Idle,
    Checking,
    UpToDate,
    Failed,
    Downloading(String),
    Ready(String, P),
    Installing,
}

impl<P> Phase<P> {
    pub fn label(&self) -> String {
        match self {
            Self::Idle => "업데이트 확인…".into(),
            Self::Checking => "업데이트 확인 중…".into(),
            Self::UpToDate => "최신 버전입니다 — 다시 확인".into(),
            Self::Failed => "업데이트 실패 — 다시 시도".into(),
            Self::Downloading(v) => format!("labdeck {v} 받는 중…"),
            Self::Ready(v, _) => format!("앱을 종료하고 labdeck {v} 설치"),
            Self::Installing => "설치 준비 중…".into(),
        }
    }

    fn can_check(&self) -> bool {
        matches!(self, Self::Idle | Self::UpToDate | Self::Failed)
    }

    fn begin_check(&mut self) -> bool {
        if !self.can_check() {
            return false;
        }
        *self = Self::Checking;
        true
    }

    // A check click can arrive while the download finishes. Don't turn it
    // into an install before the menu actually advertises that action.
    fn take_install(&mut self, displayed: &str) -> Option<P> {
        if !matches!(self, Self::Ready(..)) || self.label() != displayed {
            return None;
        }
        match std::mem::replace(self, Self::Installing) {
            Self::Ready(_, package) => Some(package),
            _ => unreachable!(),
        }
    }
}

// Keep the verified installer and the exact Update that verified it together.
type Package = Box<(Update, Vec<u8>)>;

pub struct Updates {
    phase: Mutex<Phase<Package>>,
    item: OnceLock<MenuItem<tauri::Wry>>,
}

impl Updates {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            phase: Mutex::new(Phase::Idle),
            item: OnceLock::new(),
        })
    }

    pub fn phase(&self) -> MutexGuard<'_, Phase<Package>> {
        self.phase.lock().unwrap()
    }

    pub fn attach(&self, item: MenuItem<tauri::Wry>) {
        let _ = self.item.set(item);
        self.show();
    }

    fn set(&self, phase: Phase<Package>) {
        *self.phase() = phase;
        self.show();
    }

    fn show(&self) {
        if let Some(item) = self.item.get() {
            // Menu calls can wait for the UI thread, which needs the same lock.
            let (label, enabled) = {
                let phase = self.phase();
                (
                    phase.label(),
                    phase.can_check() || matches!(*phase, Phase::Ready(..)),
                )
            };
            let _ = item.set_text(label);
            let _ = item.set_enabled(enabled);
        }
    }

    pub fn watch(self: &Arc<Self>, app: &AppHandle) {
        let (me, app) = (Arc::clone(self), app.clone());
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(FIRST).await;
            loop {
                me.check(&app);
                tokio::time::sleep(EVERY).await;
            }
        });
    }

    // The shared menu restarts the app on true. On Windows the installer
    // takes care of that itself.
    pub fn clicked(self: &Arc<Self>, app: &AppHandle) -> bool {
        let label = self.item.get().and_then(|item| item.text().ok());
        let pending = label.and_then(|text| self.phase().take_install(&text));
        if let Some(package) = pending {
            self.show();
            let me = Arc::clone(self);
            tauri::async_runtime::spawn_blocking(move || {
                let (update, bytes) = *package;
                // 2.14.1 re-verifies the signature before launching NSIS.
                if let Err(err) = update.install(bytes) {
                    eprintln!("update install: {err}");
                    me.set(Phase::Failed);
                }
            });
        } else {
            self.check(app);
        }
        false
    }

    fn check(self: &Arc<Self>, app: &AppHandle) {
        if !self.phase().begin_check() {
            return;
        }
        self.show();
        let (me, app) = (Arc::clone(self), app.clone());
        tauri::async_runtime::spawn(async move {
            match me.download(&app).await {
                Ok(phase) => me.set(phase),
                Err(err) => {
                    eprintln!("update download: {err}");
                    me.set(Phase::Failed);
                }
            }
        });
    }

    async fn download(&self, app: &AppHandle) -> tauri_plugin_updater::Result<Phase<Package>> {
        let handle = app.clone();
        let updater = app
            .updater_builder()
            .timeout(Duration::from_secs(180))
            .on_before_exit(move || {
                if let Some(state) = handle.try_state::<Arc<crate::AppState>>() {
                    state.tunnel.shutdown();
                }
                // Setting this hook replaces the plugin's default cleanup.
                handle.cleanup_before_exit();
            })
            .build()?;
        let Some(update) = updater.check().await? else {
            return Ok(Phase::UpToDate);
        };
        let version = update.version.clone();
        self.set(Phase::Downloading(version.clone()));
        // download() verifies the bytes before returning them.
        let bytes = update.download(|_, _| {}, || {}).await?;
        Ok(Phase::Ready(version, Box::new((update, bytes))))
    }
}

#[cfg(test)]
mod tests {
    use super::Phase;

    #[test]
    fn a_background_check_cannot_install_or_replace_a_package() {
        let mut phase = Phase::Ready("2.0".into(), 42);
        let install = phase.label();
        assert!(install.contains("종료") && install.contains("2.0") && install.contains("설치"));
        assert!(!phase.begin_check());
        assert_eq!(phase.take_install("업데이트 확인…"), None);
        assert_eq!(phase.take_install(&install), Some(42));
        assert_eq!(phase.take_install(&install), None);
        assert!(!phase.begin_check());
    }

    #[test]
    fn clicks_during_a_check_or_download_do_nothing() {
        let mut phase = Phase::<()>::Idle;
        assert!(phase.begin_check());
        assert!(!phase.begin_check());
        assert_eq!(phase.take_install(&phase.label()), None);
        phase = Phase::Downloading("2.0".into());
        assert!(!phase.begin_check());
        assert_eq!(phase.take_install(&phase.label()), None);
        assert!(Phase::<()>::Failed.begin_check());
        assert!(Phase::<()>::UpToDate.begin_check());
    }
}
