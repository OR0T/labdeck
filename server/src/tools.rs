//! What labdeck knows about the programs it lists and opens: one description per tool.
//!
//! The tools are developed elsewhere and change, so their process names, the addresses that
//! tell about them and the fields of their answers are data. Four descriptions are built in;
//! a file in the user's tools folder replaces the built-in one of the same name or adds a tool.

use std::path::Path;

use serde::Deserialize;
use serde_json::Value;

const BUILT_IN: [&str; 4] = [
    include_str!("../tools/datadeck.toml"),
    include_str!("../tools/html-mcp.toml"),
    include_str!("../tools/sunlight.toml"),
    include_str!("../tools/tex-mcp.toml"),
];

#[derive(Debug, Clone, Deserialize)]
pub struct Tool {
    pub name: String,
    /// Shown when the tool tells nothing about itself; the name unless given.
    #[serde(default)]
    pub title: String,
    pub kind: String,
    /// The process names (`comm`) the tool runs under.
    pub commands: Vec<String>,
    /// Python modules that are the tool when run with `python -m`, where the process has the
    /// interpreter's name; a module inside one of them counts too.
    #[serde(default)]
    pub modules: Vec<String>,
    /// The address to open, with `{id}` for the item.
    #[serde(default = "root")]
    pub open: String,
    pub list: Option<List>,
    pub count: Option<Count>,
    pub send: Option<Send>,
    pub start: Option<Start>,
    pub session: Option<Session>,
    pub launch: Option<Launch>,
}

/// One GET that tells the tool's items. The field names are dotted paths.
#[derive(Debug, Clone, Deserialize)]
pub struct List {
    pub path: String,
    /// Where the items are: an object keyed by id, or an array. Absent: the answer is one item.
    pub each: Option<String>,
    /// In an array, the field holding an item's id.
    pub id: Option<String>,
    pub name: Option<String>,
    pub layout: Option<String>,
    pub open_count: Option<String>,
    pub busy: Option<String>,
    /// Read from the whole answer, not from an item.
    pub folder: Option<String>,
    /// In the whole answer, the path of the tool's own config file. When that file is gone the
    /// server is one left running by a project that has moved on, and it is not listed.
    pub config: Option<String>,
    /// Seconds the items are remembered; 0 asks every time.
    #[serde(default)]
    pub keep: i64,
    /// The server is listed as one item, its folder, opened at `/`, with the open comments of
    /// all its items together.
    #[serde(default)]
    pub whole: bool,
}

/// One GET per item whose array length is the number of open comments.
#[derive(Debug, Clone, Deserialize)]
pub struct Count {
    pub path: String,
    pub array: String,
}

/// Where the tool takes a PDF, as a multipart POST.
#[derive(Debug, Clone, Deserialize)]
pub struct Send {
    pub path: String,
    pub field: String,
    /// The new item's id in the answer.
    pub id: String,
    pub open: String,
    /// A GET that answers 2xx while the tool still has the item `{id}`.
    pub check: Option<String>,
}

/// How labdeck starts the tool: when labdeck starts, whenever the tool stops, and when it is
/// wanted and not running.
#[derive(Debug, Clone, Deserialize)]
pub struct Start {
    /// The program; a leading `~/` is the home folder. It runs in its own folder.
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: std::collections::BTreeMap<String, String>,
}

/// A tool that answers only requests carrying its secret, which it keeps in a file of the
/// user's. labdeck runs as the same user and reads it there.
#[derive(Debug, Clone, Deserialize)]
pub struct Session {
    /// The JSON file; a leading `~/` is the home folder.
    pub file: String,
    /// The field of the file that holds the secret.
    pub field: String,
    /// The request header it goes in.
    pub header: String,
}

/// A tool whose pages a browser opens only after signing in with an address made for once.
#[derive(Debug, Clone, Deserialize)]
pub struct Launch {
    /// A POST that answers with that address.
    pub path: String,
    /// The field of the answer holding the address.
    pub url: String,
    /// The field holding the tool's own address (its host name), when it has one.
    pub home: Option<String>,
    /// The query parameter that names where the address lands.
    pub next: Option<String>,
}

impl Tool {
    /// `header: secret` and a line end, or nothing when the tool has no secret or it cannot be read.
    pub fn secret(&self, home: &Path) -> String {
        let Some(session) = &self.session else { return String::new() };
        let file = match session.file.strip_prefix("~/") {
            Some(rest) => home.join(rest),
            None => Path::new(&session.file).to_path_buf(),
        };
        let value: Option<Value> = read_small(&file).and_then(|text| serde_json::from_slice(&text).ok());
        match value.as_ref().map(|value| at(value, &session.field)).and_then(Value::as_str) {
            Some(secret) if !secret.is_empty() && secret.chars().all(|c| c.is_ascii_graphic()) && session.header.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') => {
                format!("{}: {secret}\r\n", session.header)
            }
            _ => String::new(),
        }
    }
}

/// The most a secret's file may hold.
const SECRET_FILE_LIMIT: u64 = 64 * 1024;

/// The bytes of a regular file of at most `SECRET_FILE_LIMIT`, not reached through a link at its
/// last step. Opened without waiting, so a FIFO put there does not hold the request up. It runs
/// on the request's own task: the file is small and local, and reading it each time follows a
/// secret the tool has changed.
fn read_small(file: &Path) -> Option<Vec<u8>> {
    use std::io::Read;
    use std::os::unix::fs::OpenOptionsExt;
    let opened = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(file).ok()?;
    if !opened.metadata().ok()?.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    opened.take(SECRET_FILE_LIMIT + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 <= SECRET_FILE_LIMIT).then_some(bytes)
}

fn root() -> String {
    "/".to_string()
}

fn parse(text: &str) -> Option<Tool> {
    let mut tool: Tool = toml::from_str(text).ok()?;
    if tool.name.is_empty() || tool.commands.is_empty() || !tool.open.starts_with('/') {
        return None;
    }
    if tool.title.is_empty() {
        tool.title = tool.name.clone();
    }
    Some(tool)
}

/// The built-in tools, then the `.toml` files of `dir` over them, in name order.
pub fn load(dir: &Path) -> Vec<Tool> {
    let mut tools: Vec<Tool> = BUILT_IN.iter().map(|text| parse(text).expect("a built-in tool description")).collect();
    let mut files: Vec<_> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "toml"))
        .collect();
    files.sort();
    for file in files {
        let Some(tool) = std::fs::read_to_string(&file).ok().and_then(|text| parse(&text)) else {
            tracing::warn!(file = ?file.file_name().unwrap_or_default(), "a tool description could not be read");
            continue;
        };
        tools.retain(|known| known.name != tool.name);
        tools.push(tool);
    }
    tools.sort_by(|a, b| a.name.cmp(&b.name));
    tools
}

/// The value at a dotted path; `.` is the value itself. Null when the path leads nowhere.
pub fn at<'a>(value: &'a Value, path: &str) -> &'a Value {
    path.split('.').filter(|part| !part.is_empty()).fold(value, |value, part| &value[part])
}

/// The template with `{id}` replaced by the id, escaped for use inside an address.
pub fn fill(template: &str, id: &str) -> String {
    let escaped: String = id
        .bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' => (byte as char).to_string(),
            _ => format!("%{byte:02X}"),
        })
        .collect();
    template.replace("{id}", &escaped)
}
