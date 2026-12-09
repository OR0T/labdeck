use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

pub const DEFAULT_REMOTE_PORT: u16 = 8770;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AppConfig {
    /// SSH host alias from ~/.ssh/config (or user@host). Never stores passwords or keys.
    pub host: Option<String>,
    #[serde(default = "default_remote_port")]
    pub remote_port: u16,
}

fn default_remote_port() -> u16 {
    DEFAULT_REMOTE_PORT
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            host: None,
            remote_port: DEFAULT_REMOTE_PORT,
        }
    }
}

pub fn config_path(config_dir: &Path) -> PathBuf {
    config_dir.join("config.json")
}

pub fn load_config(config_dir: &Path) -> AppConfig {
    let path = config_path(config_dir);
    let Ok(raw) = fs::read_to_string(&path) else {
        return AppConfig::default();
    };
    serde_json::from_str(&raw).unwrap_or_default()
}

pub fn save_config(config_dir: &Path, cfg: &AppConfig) -> Result<(), String> {
    fs::create_dir_all(config_dir).map_err(|e| format!("failed to create config dir: {e}"))?;
    let path = config_path(config_dir);
    let raw = serde_json::to_string_pretty(cfg)
        .map_err(|e| format!("failed to serialize config: {e}"))?;
    fs::write(&path, raw).map_err(|e| format!("failed to write config: {e}"))
}
