//! The tools the user has running: review servers (tex-mcp-web, html-mcp-web), readers.
//!
//! Each is a program of the user's listening on its own loopback port. They are found
//! through `/proc` and asked for a short summary the way their description says; labdeck
//! does not start, stop or relay them.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use serde::Serialize;
use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::config::Config;
use crate::machine::processes;
use crate::tools::{at, fill, List, Tool};

const ASK_WAIT: Duration = Duration::from_secs(2);
const ANSWER_LIMIT: u64 = 4 * 1024 * 1024;
/// 127.0.0.1 as `/proc/net/tcp` writes it.
const LOOPBACK: &str = "0100007F";
const LISTENING: &str = "0A";

/// One item as the tool's list named it.
#[derive(Clone)]
struct Entry {
    id: Option<String>,
    name: String,
    layout: Option<String>,
    open: u64,
    busy: bool,
}

struct Kept {
    at: i64,
    tool: String,
    folder: Option<String>,
    entries: Vec<Entry>,
}

/// The items of the tools whose description says to remember them, by port. Listing can
/// make a tool work (html-mcp-web checks layouts), so it is not asked on every request.
#[derive(Default)]
pub struct Projects(tokio::sync::Mutex<HashMap<u16, Kept>>);

#[derive(Debug, Clone, Serialize)]
pub struct Review {
    pub tool: String,
    pub title: String,
    pub kind: String,
    pub port: u16,
    pub folder: Option<String>,
    pub items: Vec<Item>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Item {
    pub name: String,
    /// What the tool calls this item; a tool with one item has none.
    pub id: Option<String>,
    pub layout: Option<String>,
    /// Comment threads still open.
    pub open: u64,
    pub busy: bool,
    /// The address of this item on the tool's own port.
    pub path: String,
}

/// The user's listening loopback sockets: inode to port.
fn listening(proc_dir: &Path, me: u32) -> HashMap<u64, u16> {
    let text = std::fs::read_to_string(proc_dir.join("net/tcp")).unwrap_or_default();
    text.lines()
        .filter_map(|line| {
            let f: Vec<&str> = line.split_whitespace().collect();
            let (address, port) = f.get(1)?.split_once(':')?;
            if address != LOOPBACK || *f.get(3)? != LISTENING || f.get(7)?.parse::<u32>().ok()? != me {
                return None;
            }
            Some((f.get(9)?.parse().ok()?, u16::from_str_radix(port, 16).ok()?))
        })
        .collect()
}

/// The inodes of the sockets a process holds.
fn sockets_of(proc_dir: &Path, pid: u32) -> Vec<u64> {
    let Ok(entries) = std::fs::read_dir(proc_dir.join(pid.to_string()).join("fd")) else { return Vec::new() };
    entries
        .flatten()
        .filter_map(|entry| {
            let target = std::fs::read_link(entry.path()).ok()?;
            target.to_str()?.strip_prefix("socket:[")?.strip_suffix(']')?.parse().ok()
        })
        .collect()
}

/// Which of the user's tools listen where, in port order: the tool's index and the port.
pub fn find(config: &Config, tools: &[Tool]) -> Vec<(usize, u16)> {
    // SAFETY: getuid has no preconditions.
    let me = unsafe { libc::getuid() };
    let ports = listening(&config.proc_dir, me);
    let mut found = Vec::new();
    for process in processes::read(&config.proc_dir) {
        if process.uid != me {
            continue;
        }
        let Some(tool) = tools.iter().position(|tool| tool.commands.contains(&process.comm)) else { continue };
        for inode in sockets_of(&config.proc_dir, process.pid) {
            if let Some(port) = ports.get(&inode) {
                found.push((tool, *port));
            }
        }
    }
    found.sort_by_key(|(_, port)| *port);
    found.dedup();
    found
}

/// Sends one request and returns the status and the JSON answered, if any came in time.
/// The body is `before`, then the file if one is given, then `after`.
async fn exchange(port: u16, head: String, before: &[u8], file: Option<&Path>, after: &[u8], wait: Duration) -> Option<(u16, Value)> {
    let exchange = async {
        let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.ok()?;
        stream.write_all(head.as_bytes()).await.ok()?;
        stream.write_all(before).await.ok()?;
        if let Some(file) = file {
            // Copied through, so a large file is never held in memory.
            tokio::io::copy(&mut tokio::fs::File::open(file).await.ok()?, &mut stream).await.ok()?;
        }
        stream.write_all(after).await.ok()?;
        let mut answer = Vec::new();
        stream.take(ANSWER_LIMIT).read_to_end(&mut answer).await.ok()?;
        Some(answer)
    };
    let answer = tokio::time::timeout(wait, exchange).await.ok()??;
    let split = answer.windows(4).position(|window| window == b"\r\n\r\n")?;
    let status = std::str::from_utf8(&answer[..split]).ok()?.split_whitespace().nth(1)?.parse().ok()?;
    Some((status, serde_json::from_slice(&answer[split + 4..]).unwrap_or(Value::Null)))
}

/// The JSON a tool answers on `path`, or nothing if it does not answer in time.
async fn ask(port: u16, path: &str, secret: &str) -> Option<Value> {
    let head = format!("GET {path} HTTP/1.1\r\nHost: localhost:{port}\r\nAccept: application/json\r\n{secret}Connection: close\r\n\r\n");
    exchange(port, head, &[], None, &[], ASK_WAIT).await.filter(|(status, answer)| *status == 200 && !answer.is_null()).map(|(_, answer)| answer)
}

/// Whether the tool answers `path` with a 2xx status.
pub async fn answers(port: u16, path: &str, secret: &str) -> bool {
    let head = format!("GET {path} HTTP/1.1\r\nHost: localhost:{port}\r\nAccept: application/json\r\n{secret}Connection: close\r\n\r\n");
    exchange(port, head, &[], None, &[], ASK_WAIT).await.is_some_and(|(status, _)| (200..300).contains(&status))
}

/// Posts a file of `size` bytes, wrapped in `before` and `after`, to a tool and returns
/// what it answered with a 2xx status.
#[allow(clippy::too_many_arguments)]
pub async fn post_file(port: u16, path: &str, secret: &str, content_type: &str, before: &str, file: &Path, size: u64, after: &str, wait: Duration) -> Option<Value> {
    let head = format!(
        "POST {path} HTTP/1.1\r\nHost: localhost:{port}\r\nAccept: application/json\r\n{secret}Content-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        before.len() as u64 + size + after.len() as u64
    );
    exchange(port, head, before.as_bytes(), Some(file), after.as_bytes(), wait).await.filter(|(status, _)| (200..300).contains(status)).map(|(_, answer)| answer)
}

/// Posts an empty JSON object and returns what the tool answered with a 2xx status.
pub async fn post_empty(port: u16, path: &str, secret: &str) -> Option<Value> {
    let head = format!("POST {path} HTTP/1.1\r\nHost: localhost:{port}\r\nAccept: application/json\r\n{secret}Content-Type: application/json\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    exchange(port, head, &[], None, &[], ASK_WAIT).await.filter(|(status, _)| (200..300).contains(status)).map(|(_, answer)| answer)
}

/// The pages that may hold the tool's page `/` in a frame, from the `frame-ancestors` of its
/// Content-Security-Policy, asked under the host name it serves its pages at. None when it does
/// not answer; empty when it names no page.
pub async fn frame_ancestors(port: u16, site: &str, secret: &str) -> Option<Vec<String>> {
    let head = format!("GET / HTTP/1.1\r\nHost: {site}\r\n{secret}Connection: close\r\n\r\n");
    let asked = async {
        let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.ok()?;
        stream.write_all(head.as_bytes()).await.ok()?;
        let mut answer = Vec::new();
        stream.take(ANSWER_LIMIT).read_to_end(&mut answer).await.ok()?;
        Some(answer)
    };
    let answer = tokio::time::timeout(ASK_WAIT, asked).await.ok()??;
    let end = answer.windows(4).position(|window| window == b"\r\n\r\n")?;
    Some(ancestors(std::str::from_utf8(&answer[..end]).ok()?))
}

/// The origins the `frame-ancestors` directives of a response's head name.
fn ancestors(head: &str) -> Vec<String> {
    head.lines()
        .filter_map(|line| line.split_once(':'))
        .filter(|(name, _)| name.trim().eq_ignore_ascii_case("content-security-policy"))
        .flat_map(|(_, policy)| policy.split(';'))
        .filter_map(|directive| directive.trim().strip_prefix("frame-ancestors "))
        .flat_map(|sources| sources.split_whitespace())
        .filter(|source| source.starts_with("http://") || source.starts_with("https://"))
        .map(str::to_string)
        .collect()
}

/// A string, or a number written out; anything else is absent.
fn text(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        _ => None,
    }
}

fn field(item: &Value, path: &Option<String>) -> Value {
    path.as_ref().map_or(Value::Null, |path| at(item, path).clone())
}

fn entry(list: &List, id: Option<String>, item: &Value) -> Option<Entry> {
    Some(Entry {
        name: text(&field(item, &list.name)).or_else(|| id.clone())?,
        id,
        layout: text(&field(item, &list.layout)),
        open: field(item, &list.open_count).as_u64().unwrap_or(0),
        busy: field(item, &list.busy).as_bool().unwrap_or(false),
    })
}

/// The folder and the items the tool's list tells.
async fn entries(list: &List, port: u16, secret: &str) -> Option<(Option<String>, Vec<Entry>, bool)> {
    let answer = ask(port, &list.path, secret).await?;
    let left_over = text(&field(&answer, &list.config)).is_some_and(|config| !std::path::Path::new(&config).exists());
    let folder = text(&field(&answer, &list.folder));
    let entries = match &list.each {
        None => entry(list, None, &answer).into_iter().collect(),
        Some(each) => match at(&answer, each) {
            Value::Object(items) => {
                let mut entries: Vec<Entry> = items.iter().filter_map(|(id, item)| entry(list, Some(id.clone()), item)).collect();
                entries.sort_by(|a, b| a.name.cmp(&b.name));
                entries
            }
            Value::Array(items) => items.iter().filter_map(|item| entry(list, Some(text(&field(item, &list.id))?), item)).collect(),
            _ => return None,
        },
    };
    Some((folder, entries, left_over))
}

async fn describe(tool: Tool, secret: String, port: u16, projects: Arc<Projects>, now: i64) -> Option<Review> {
    let mut review = Review { tool: tool.name.clone(), title: tool.title.clone(), kind: tool.kind.clone(), port, folder: None, items: Vec::new() };
    let Some(list) = &tool.list else { return Some(review) };
    let kept = {
        let kept = projects.0.lock().await;
        kept.get(&port)
            .filter(|kept| kept.tool == tool.name && now - kept.at < list.keep)
            .map(|kept| (kept.folder.clone(), kept.entries.clone()))
    };
    let (folder, entries) = match kept {
        Some(kept) => kept,
        None => {
            let Some((folder, entries, left_over)) = entries(list, port, &secret).await else { return Some(review) };
            if left_over {
                return None;
            }
            if list.keep > 0 {
                projects.0.lock().await.insert(port, Kept { at: now, tool: tool.name.clone(), folder: folder.clone(), entries: entries.clone() });
            }
            (folder, entries)
        }
    };
    review.folder = folder;
    for entry in entries {
        let id = entry.id.as_deref().unwrap_or("");
        let mut open = entry.open;
        if let (Some(count), Some(_)) = (&tool.count, &entry.id) {
            let counted = ask(port, &fill(&count.path, id), &secret).await;
            open = counted.and_then(|counted| at(&counted, &count.array).as_array().map(Vec::len)).unwrap_or(0) as u64;
        }
        review.items.push(Item { path: fill(&tool.open, id), name: entry.name, id: entry.id, layout: entry.layout, open, busy: entry.busy });
    }
    if list.whole && !review.items.is_empty() {
        let name = review.folder.as_deref().and_then(|folder| Path::new(folder).file_name()).map_or_else(|| tool.title.clone(), |name| name.to_string_lossy().into_owned());
        let (open, busy) = review.items.iter().fold((0, false), |(open, busy), item| (open + item.open, busy || item.busy));
        review.items = vec![Item { name, id: None, layout: None, open, busy, path: "/".to_string() }];
    }
    Some(review)
}

/// The ports of the running tools that take a PDF, with their descriptions.
pub async fn readers(config: Arc<Config>, tools: Arc<Vec<Tool>>) -> Vec<(Tool, u16)> {
    let listed = tools.clone();
    let found = tokio::task::spawn_blocking(move || find(&config, &listed)).await.unwrap_or_default();
    found.into_iter().filter(|(tool, _)| tools[*tool].send.is_some()).map(|(tool, port)| (tools[tool].clone(), port)).collect()
}

pub async fn list(config: Arc<Config>, tools: Arc<Vec<Tool>>, projects: Arc<Projects>, now: i64) -> Vec<Review> {
    let listed = tools.clone();
    let home = config.account.clone();
    let found = tokio::task::spawn_blocking(move || find(&config, &listed)).await.unwrap_or_default();
    projects.0.lock().await.retain(|port, _| found.iter().any(|(_, found)| found == port));
    let asked: Vec<_> = found.into_iter().map(|(tool, port)| tokio::spawn(describe(tools[tool].clone(), tools[tool].secret(&home), port, projects.clone(), now))).collect();
    let mut reviews = Vec::new();
    for task in asked {
        if let Ok(Some(review)) = task.await {
            reviews.push(review);
        }
    }
    reviews
}
