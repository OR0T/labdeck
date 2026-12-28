use std::collections::BTreeMap;
use std::path::PathBuf;

/// A day of the calendar: year, month, day.
pub type Day = (i32, u32, u32);

#[derive(Debug, Clone)]
pub struct Config {
    pub port: u16,
    pub tmux: PathBuf,
    pub tmux_socket: Option<String>,
    pub state_dir: PathBuf,
    pub claude_dir: PathBuf,
    /// Where process information is read from; `/proc` except in tests.
    pub proc_dir: PathBuf,
    /// Where a monitor leaves what it scanned of shared cloud pods (`pod*.json`), if there is one.
    pub pods_dir: Option<PathBuf>,
    /// What the pods are called on the server screen.
    pub pods_name: String,
    /// The last day, in this machine's time zone, a pod is shown, by its name; from the next day
    /// on it is not. An error is the line as written, which hides nothing and is logged when the
    /// server starts.
    pub pods_hide_after: BTreeMap<String, Result<Day, String>>,
    /// Where the file browser starts.
    pub home: PathBuf,
    /// The account's own home, where the AI tools keep what they record.
    pub account: PathBuf,
    /// The largest file that may be uploaded into a folder, in bytes.
    pub upload_limit: u64,
    /// The `nvidia-smi` to ask about GPUs, if the machine has one.
    pub nvidia_smi: Option<PathBuf>,
    /// `getent`, asked for the accounts whose homes are added up; None leaves the homes out.
    pub getent: Option<PathBuf>,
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
    /// Ports of `public_host` that also come to this server, where tools are opened from outside
    /// instead of through a tunnel each. Empty: none.
    pub tool_ports: Vec<u16>,
    /// Whether the ports of other accounts are asked for review pages shared with the user.
    pub shared_pages: bool,
    /// `cloudflared`, started for an address outside when the owner asks for one.
    pub cloudflared: Option<PathBuf>,
    /// `xpra`, used to run X11 programs inside labdeck.
    pub xpra: Option<PathBuf>,
    /// Directory containing xpra's HTML5 client assets (`/usr/share/xpra/www`).
    pub xpra_html: Option<PathBuf>,
    /// The first of the X11 display numbers labdeck gives its workspaces. 250 stays away from SSH
    /// X11 (:10..:63) and manual user xpra sessions (:100..:199).
    pub xpra_displays: u32,
    /// Whether the supervisor takes new releases by itself.
    pub update: bool,
    /// Where Sunlight's Linux release is taken from when the papers screen finds none, and whether
    /// labdeck sets Sunlight up at all; None leaves it to the user.
    pub sunlight_site: Option<String>,
    /// `sunlight = false` in the settings file: labdeck never starts Sunlight by itself.
    pub leaves_sunlight: bool,
    /// How often an open WebSocket is pinged.
    pub ping: std::time::Duration,
    /// The longest a tool's tunnel is waited for until its name can be found.
    pub door_wait: std::time::Duration,
    /// The first wait before the door outside is tried again at the start; it doubles each time.
    pub reopen_wait: std::time::Duration,
}

pub const UPLOAD_LIMIT: u64 = 2 * 1024 * 1024 * 1024;
pub const PING: std::time::Duration = std::time::Duration::from_secs(15);

pub const GPU_WAIT: std::time::Duration = std::time::Duration::from_secs(5);
pub const SAMPLE_GAP: std::time::Duration = std::time::Duration::from_millis(500);

/// `LABDECK_NVIDIA_SMI` if set (empty means none), else the first `nvidia-smi` on `PATH`.
pub fn find_nvidia_smi(set: Option<&str>) -> Option<PathBuf> {
    if let Some(given) = std::env::var_os("LABDECK_NVIDIA_SMI").or_else(|| set.map(Into::into)) {
        return (!given.is_empty()).then(|| PathBuf::from(given));
    }
    std::env::split_paths(&std::env::var_os("PATH")?).map(|dir| dir.join("nvidia-smi")).find(|path| path.is_file())
}

/// `LABDECK_GETENT` if set (empty means none), else the first `getent` on `PATH`.
pub fn find_getent(set: Option<&str>) -> Option<PathBuf> {
    if let Some(given) = std::env::var_os("LABDECK_GETENT").or_else(|| set.map(Into::into)) {
        return (!given.is_empty()).then(|| PathBuf::from(given));
    }
    std::env::split_paths(&std::env::var_os("PATH")?).map(|dir| dir.join("getent")).find(|path| path.is_file())
}

/// `LABDECK_AGY` if set (empty means none), else the first `agy` on `PATH`, else `~/.local/bin/agy`.
pub fn find_agy(set: Option<&str>) -> Option<PathBuf> {
    if let Some(given) = std::env::var_os("LABDECK_AGY").or_else(|| set.map(Into::into)) {
        return (!given.is_empty()).then(|| PathBuf::from(given));
    }
    let dirs = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&dirs).chain([home().join(".local/bin")]).map(|dir| dir.join("agy")).find(|path| path.is_file())
}

/// `LABDECK_CLOUDFLARED` if set (empty means none), else the first `cloudflared` on `PATH`,
/// else `~/.local/bin/cloudflared`.
pub fn find_cloudflared(set: Option<&str>) -> Option<PathBuf> {
    if let Some(given) = std::env::var_os("LABDECK_CLOUDFLARED").or_else(|| set.map(Into::into)) {
        return (!given.is_empty()).then(|| PathBuf::from(given));
    }
    let dirs = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&dirs).chain([home().join(".local/bin")]).map(|dir| dir.join("cloudflared")).find(|path| path.is_file())
}

impl Config {
    /// The folders that are never moved or deleted: where the files screen starts, and the account's own.
    pub fn homes(&self) -> Vec<PathBuf> {
        vec![self.home.clone(), self.account.clone()]
    }
}

/// Candidate `xpra` executables in preference order.
/// When `LABDECK_XPRA` or `config.toml`'s `xpra` is explicitly set (even empty), only that
/// choice is used. Otherwise checks `XPRA_BIN`, common user-installed locations (micromamba
/// xpra env, `~/.local/bin`), then `PATH`.
pub fn xpra_candidates(set: Option<&str>, account: &std::path::Path) -> Vec<PathBuf> {
    if let Some(given) = std::env::var_os("LABDECK_XPRA").or_else(|| set.map(Into::into)) {
        if given.is_empty() {
            return Vec::new();
        }
        return vec![path(&given.to_string_lossy(), account)];
    }
    let mut found = Vec::new();
    let mut push_unique = |candidate: PathBuf| {
        if candidate.is_file() && !found.contains(&candidate) {
            found.push(candidate);
        }
    };
    if let Some(env_bin) = std::env::var_os("XPRA_BIN").filter(|v| !v.is_empty()) {
        push_unique(PathBuf::from(env_bin));
    }
    push_unique(account.join("workspace/tools/micromamba/envs/xpra/bin/xpra"));
    push_unique(account.join(".local/bin/xpra"));
    if let Some(dirs) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&dirs) {
            push_unique(dir.join("xpra"));
        }
    }
    push_unique(PathBuf::from("/usr/bin/xpra"));
    found
}

/// First candidate `xpra` executable, if any.
pub fn find_xpra(set: Option<&str>, account: &std::path::Path) -> Option<PathBuf> {
    xpra_candidates(set, account).into_iter().next()
}

/// Directory containing xpra's HTML5 client (`index.html`).
pub fn find_xpra_html(xpra: Option<&std::path::Path>) -> Option<PathBuf> {
    if let Some(given) = std::env::var_os("LABDECK_XPRA_HTML") {
        if given.is_empty() {
            return None;
        }
        let dir = PathBuf::from(given);
        return dir.join("index.html").is_file().then_some(dir);
    }
    let mut candidates = vec![PathBuf::from("/usr/share/xpra/www")];
    if let Some(prefix) = xpra.and_then(|p| p.parent()).and_then(|p| p.parent()) {
        candidates.push(prefix.join("share/xpra/www"));
    }
    candidates.into_iter().find(|dir| dir.join("index.html").is_file())
}


pub fn home() -> PathBuf {
    PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
}

pub fn default_state_dir() -> PathBuf {
    home().join(".local/share/labdeck")
}

/// `~/.config/labdeck/config.toml`, or the file `LABDECK_CONFIG` names.
pub fn settings_file() -> PathBuf {
    std::env::var_os("LABDECK_CONFIG").filter(|given| !given.is_empty()).map_or_else(|| home().join(".config/labdeck/config.toml"), PathBuf::from)
}

/// What one installation differs in, as its owner wrote it down. Every key may be left out.
#[derive(serde::Deserialize, Default, Debug)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    pub port: Option<u16>,
    pub tmux: Option<String>,
    /// Where the file browser starts.
    pub home: Option<String>,
    /// The folder of the paper library.
    pub papers: Option<String>,
    /// Folders whose file systems the server screen reports.
    pub disks: Option<Vec<String>>,
    pub public_host: Option<String>,
    /// Ports of `public_host` that tools are opened at.
    pub tool_ports: Option<Vec<u16>>,
    /// Whether review pages other accounts share with the user are listed; false unless set true.
    pub shared_pages: Option<bool>,
    /// Programs asked for numbers; an empty value means never.
    pub nvidia_smi: Option<String>,
    pub getent: Option<String>,
    pub agy: Option<String>,
    pub cloudflared: Option<String>,
    pub xpra: Option<String>,
    /// Whether new releases are taken by themselves; true unless set false.
    pub update: Option<bool>,
    /// Whether labdeck installs Sunlight and sets it up for its frames; true unless set false.
    pub sunlight: Option<bool>,
    pub pods: Option<PodSettings>,
}

#[derive(serde::Deserialize, Debug)]
#[serde(deny_unknown_fields)]
pub struct PodSettings {
    pub dir: String,
    pub name: Option<String>,
    /// `[pods.hide_after]`: a pod's name and the last day it is shown, such as 2026-12-31.
    pub hide_after: Option<BTreeMap<String, toml::Value>>,
}

impl Settings {
    pub fn parse(text: &str) -> Result<Settings, String> {
        toml::from_str(text).map_err(|error| error.to_string())
    }

    /// The file's settings; none where there is no file. A file that cannot be understood is
    /// an error rather than a server that quietly runs with other settings than were written.
    pub fn load(file: &std::path::Path) -> Result<Settings, String> {
        match std::fs::read_to_string(file) {
            Ok(text) => Settings::parse(&text).map_err(|error| format!("{}: {error}", file.display())),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Settings::default()),
            Err(error) => Err(format!("{}: {error}", file.display())),
        }
    }
}

/// What the command line gave, which comes before the file.
#[derive(Default, Clone)]
pub struct Given {
    pub port: Option<u16>,
    pub tmux: Option<PathBuf>,
    pub tmux_socket: Option<String>,
    pub state_dir: Option<PathBuf>,
    pub claude_dir: Option<PathBuf>,
    pub proc_dir: Option<PathBuf>,
    pub pods_dir: Option<PathBuf>,
    pub public_host: Option<String>,
    pub xpra: Option<PathBuf>,
}

pub const PORT: u16 = 8770;

pub const SUNLIGHT_SITE: &str = "https://suffier1.github.io/sunlight";

/// Sunlight's site, or `SUNLIGHT_SITE` when that is set. None when the file says `sunlight =
/// false`, and, unless `SUNLIGHT_SITE` names one, where releases are not taken: off x86-64 Linux
/// and in a build of a checkout, whose tests download nothing.
fn sunlight_site(set: Option<bool>) -> Option<String> {
    if set == Some(false) {
        return None;
    }
    if let Some(site) = std::env::var("SUNLIGHT_SITE").ok().filter(|site| !site.is_empty()) {
        return Some(site);
    }
    let program = std::env::current_exe().ok()?;
    crate::update::ruled_out(&program).is_none().then(|| SUNLIGHT_SITE.to_string())
}

/// A path as written in the file: `~` is the account's home.
fn path(written: &str, home: &std::path::Path) -> PathBuf {
    match written.strip_prefix('~') {
        Some("") => home.to_path_buf(),
        Some(rest) if rest.starts_with('/') => home.join(&rest[1..]),
        _ => PathBuf::from(written),
    }
}

/// `2026-12-31`, a day that exists.
fn parse_day(text: &str) -> Option<Day> {
    let mut parts = text.split('-');
    let (year, month, day) = (parts.next()?, parts.next()?, parts.next()?);
    let digits = |part: &str, length: usize| part.len() == length && part.bytes().all(|b| b.is_ascii_digit());
    if parts.next().is_some() || !digits(year, 4) || !digits(month, 2) || !digits(day, 2) {
        return None;
    }
    let (year, month, day): (i32, u32, u32) = (year.parse().ok()?, month.parse().ok()?, day.parse().ok()?);
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return None,
    };
    (1..=days).contains(&day).then_some((year, month, day))
}

/// The settings the server runs with: the command line first, then the environment, then the
/// file, then what suits an account that set nothing.
pub fn build(given: Given, set: &Settings, home: &std::path::Path) -> Config {
    let from_file = |written: &Option<String>| written.as_deref().map(|written| path(written, home));
    let papers = std::env::var_os("LABDECK_PAPERS").filter(|given| !given.is_empty()).map(PathBuf::from);
    let public_host = given.public_host.or_else(|| set.public_host.clone());
    let xpra = match given.xpra.clone() {
        Some(p) if p.as_os_str().is_empty() => None,
        Some(p) => Some(p),
        None => find_xpra(set.xpra.as_deref(), home),
    };
    let xpra_html = find_xpra_html(xpra.as_deref());
    Config {
        port: given.port.or(set.port).unwrap_or(PORT),
        tmux: given.tmux.or_else(|| from_file(&set.tmux)).unwrap_or_else(|| PathBuf::from("tmux")),
        tmux_socket: given.tmux_socket,
        state_dir: given.state_dir.unwrap_or_else(|| home.join(".local/share/labdeck")),
        claude_dir: given.claude_dir.unwrap_or_else(|| home.join(".claude")),
        proc_dir: given.proc_dir.unwrap_or_else(|| PathBuf::from("/proc")),
        pods_name: set.pods.as_ref().and_then(|pods| pods.name.clone()).unwrap_or_else(|| "pods".into()),
        pods_dir: given.pods_dir.or_else(|| set.pods.as_ref().map(|pods| path(&pods.dir, home))),
        pods_hide_after: set
            .pods
            .iter()
            .flat_map(|pods| pods.hide_after.iter().flatten())
            .map(|(pod, written)| {
                // Quoted or not: TOML reads 2026-12-31 written bare as a date.
                let text = match written {
                    toml::Value::String(text) => text.clone(),
                    toml::Value::Datetime(date) => date.to_string(),
                    other => other.to_string(),
                };
                let day = parse_day(&text)
                    .ok_or_else(|| format!("[pods.hide_after] {pod} = {text:?} is not a day such as 2026-12-31; the pod stays shown"));
                (pod.clone(), day)
            })
            .collect(),
        home: from_file(&set.home).unwrap_or_else(|| home.to_path_buf()),
        account: home.to_path_buf(),
        upload_limit: UPLOAD_LIMIT,
        nvidia_smi: find_nvidia_smi(set.nvidia_smi.as_deref()),
        getent: find_getent(set.getent.as_deref()),
        agy: find_agy(set.agy.as_deref()),
        cloudflared: find_cloudflared(set.cloudflared.as_deref()),
        xpra,
        xpra_html,
        xpra_displays: std::env::var("LABDECK_XPRA_DISPLAY_BASE").ok().and_then(|first| first.parse().ok()).unwrap_or(250),
        update: set.update.unwrap_or(true),
        sunlight_site: sunlight_site(set.sunlight),
        leaves_sunlight: set.sunlight == Some(false),
        tool_ports: set.tool_ports.clone().unwrap_or_default(),
        shared_pages: set.shared_pages.unwrap_or(false),
        public_host: public_host.as_deref().map(str::trim).filter(|name| !name.is_empty()).map(str::to_ascii_lowercase),
        gpu_wait: GPU_WAIT,
        // The system disk and the account's own; one on the file system of an earlier one is
        // not shown twice.
        disks: set.disks.as_ref().map_or_else(|| vec![PathBuf::from("/"), home.to_path_buf()], |disks| disks.iter().map(|disk| path(disk, home)).collect()),
        sample_gap: SAMPLE_GAP,
        tools_dir: home.join(".config/labdeck/tools"),
        papers_dir: papers.or_else(|| from_file(&set.papers)).unwrap_or_else(|| home.join("papers")),
        ping: PING,
        door_wait: std::time::Duration::from_secs(60),
        reopen_wait: std::time::Duration::from_secs(5),
    }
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
