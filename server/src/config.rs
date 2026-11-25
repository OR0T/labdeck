use std::path::PathBuf;

#[derive(Debug, Clone)]
pub struct Config {
    pub port: u16,
    pub tmux: PathBuf,
    pub tmux_socket: Option<String>,
    pub state_dir: PathBuf,
    pub claude_dir: PathBuf,
    /// Where process information is read from; `/proc` except in tests.
    pub proc_dir: PathBuf,
    /// Where the file browser starts.
    pub home: PathBuf,
    /// The largest file that may be uploaded into a folder, in bytes.
    pub upload_limit: u64,
    /// How often an open WebSocket is pinged.
    pub ping: std::time::Duration,
}

pub const UPLOAD_LIMIT: u64 = 2 * 1024 * 1024 * 1024;
pub const PING: std::time::Duration = std::time::Duration::from_secs(15);

pub fn home() -> PathBuf {
    PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
}

pub fn default_state_dir() -> PathBuf {
    home().join(".local/share/labdeck")
}

pub fn default_claude_dir() -> PathBuf {
    home().join(".claude")
}

/// Creates the state directory (owner-only) and returns this installation's id.
pub fn prepare_state_dir(dir: &std::path::Path) -> std::io::Result<String> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    let file = dir.join("instance-id");
    if let Ok(id) = std::fs::read_to_string(&file) {
        let id = id.trim().to_string();
        if id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Ok(id);
        }
    }
    let id = hex::encode(rand::random::<[u8; 16]>());
    std::fs::write(&file, &id)?;
    Ok(id)
}

/// `~/.local/state/labdeck/labdeck.log`
pub fn default_log_file() -> PathBuf {
    let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
    home.join(".local/state/labdeck/labdeck.log")
}
