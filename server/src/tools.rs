//! What labdeck knows about the programs it lists and opens: one description per tool.
//!
//! The tools are developed elsewhere and change, so their process names, the addresses that
//! tell about them and the fields of their answers are data. Three descriptions are built in;
//! a file in the user's tools folder replaces the built-in one of the same name or adds a tool.

use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::Value;

const BUILT_IN: [&str; 3] =
    [include_str!("../tools/html-mcp.toml"), include_str!("../tools/sunlight.toml"), include_str!("../tools/tex-mcp.toml")];

#[derive(Debug, Clone, Deserialize)]
pub struct Tool {
    pub name: String,
    /// Shown when the tool tells nothing about itself; the name unless given.
    #[serde(default)]
    pub title: String,
    pub kind: String,
    /// The process names (`comm`) the tool runs under.
    pub commands: Vec<String>,
    /// The address to open, with `{id}` for the item.
    #[serde(default = "root")]
    pub open: String,
    pub list: Option<List>,
    pub count: Option<Count>,
    pub send: Option<Send>,
    pub start: Option<Start>,
    pub ink: Option<Ink>,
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

/// How labdeck starts the tool when it is wanted and not running.
#[derive(Debug, Clone, Deserialize)]
pub struct Start {
    /// The program; a leading `~/` is the home folder. It runs in its own folder.
    pub command: String,
    #[serde(default)]
    pub env: std::collections::BTreeMap<String, String>,
}

/// Where handwriting goes on the tool's own page. Read by the script the relay adds to it.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Ink {
    /// Selects one positioned element per page, as large as the page.
    pub pages: String,
    /// The data attribute holding the page's index.
    pub number: String,
    /// The index of page one.
    #[serde(default)]
    pub first: i64,
    /// The data attribute telling variants of a page apart (a translation beside the original).
    pub kind: Option<String>,
    /// The variant that is the PDF itself.
    pub plain: Option<String>,
    /// Over `location.hash`: its first group is the id of the item shown.
    pub paper: String,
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
