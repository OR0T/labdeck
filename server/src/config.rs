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
    /// Where the lab's monitor leaves what it scanned of the cloud pods (`pod*.json`).
    pub pods_dir: PathBuf,
    /// Where the file browser starts.
    pub home: PathBuf,
    /// The largest file that may be uploaded into a folder, in bytes.
    pub upload_limit: u64,
    /// The `nvidia-smi` to ask about GPUs, if the machine has one.
    pub nvidia_smi: Option<PathBuf>,
    /// Antigravity's `agy`, asked how much of its quota is used, if it is installed.
    pub agy: Option<PathBuf>,
    /// How long `nvidia-smi` may take before the answer goes out without GPUs.
    pub gpu_wait: std::time::Duration,
    /// Folders whose file systems are reported.
    pub disks: Vec<PathBuf>,
    /// The pause between two readings when there is no earlier one to compare with.
    pub sample_gap: std::time::Duration,
    /// The user's tool descriptions, over the built-in ones.
    pub tools_dir: PathBuf,
    /// The folder of the paper library.
    pub papers_dir: PathBuf,
    /// The name the server is reached under from outside, through a tunnel that ends on this
    /// machine (`labdeck.example.com`). None: only this machine's own names are answered.
    pub public_host: Option<String>,
    /// `cloudflared`, started for an address outside when the owner asks for one.
    pub cloudflared: Option<PathBuf>,
    /// How often an open WebSocket is pinged.
    pub ping: std::time::Duration,
}

pub const UPLOAD_LIMIT: u64 = 2 * 1024 * 1024 * 1024;
pub const PING: std::time::Duration = std::time::Duration::from_secs(15);

pub const GPU_WAIT: std::time::Duration = std::time::Duration::from_secs(5);
pub const SAMPLE_GAP: std::time::Duration = std::time::Duration::from_millis(500);

/// `LABDECK_NVIDIA_SMI` if set (empty means none), else the first `nvidia-smi` on `PATH`.
pub fn find_nvidia_smi() -> Option<PathBuf> {
    if let Some(given) = std::env::var_os("LABDECK_NVIDIA_SMI") {
        return (!given.is_empty()).then(|| PathBuf::from(given));
    }
    std::env::split_paths(&std::env::var_os("PATH")?).map(|dir| dir.join("nvidia-smi")).find(|path| path.is_file())
}

/// `LABDECK_AGY` if set (empty means none), else the first `agy` on `PATH`, else `~/.local/bin/agy`.
pub fn find_agy() -> Option<PathBuf> {
    if let Some(given) = std::env::var_os("LABDECK_AGY") {
        return (!given.is_empty()).then(|| PathBuf::from(given));
    }
    let dirs = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&dirs).chain([home().join(".local/bin")]).map(|dir| dir.join("agy")).find(|path| path.is_file())
}

/// `LABDECK_CLOUDFLARED` if set (empty means none), else the first `cloudflared` on `PATH`,
/// else `~/.local/bin/cloudflared`.
pub fn find_cloudflared() -> Option<PathBuf> {
    if let Some(given) = std::env::var_os("LABDECK_CLOUDFLARED") {
        return (!given.is_empty()).then(|| PathBuf::from(given));
    }
    let dirs = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&dirs).chain([home().join(".local/bin")]).map(|dir| dir.join("cloudflared")).find(|path| path.is_file())
}

/// The system disk, where everyone's home lives, and the user's own work folder (often a disk
/// of its own). One on the same file system as an earlier one is not shown twice.
pub fn default_disks() -> Vec<PathBuf> {
    vec![PathBuf::from("/"), PathBuf::from("/home"), home().join("workspace")]
}

pub fn home() -> PathBuf {
    PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
}

pub fn default_state_dir() -> PathBuf {
    home().join(".local/share/labdeck")
}

/// `~/.config/labdeck/tools`
pub fn default_tools_dir() -> PathBuf {
    home().join(".config/labdeck/tools")
}

/// `LABDECK_PAPERS` if set, else `~/papers`.
pub fn default_papers_dir() -> PathBuf {
    std::env::var_os("LABDECK_PAPERS").filter(|given| !given.is_empty()).map_or_else(|| home().join("papers"), PathBuf::from)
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
