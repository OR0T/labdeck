//! The tools the user has running: review servers (tex-mcp-web, html-mcp-web), readers.
//!
//! Each is a program of the user's listening on its own loopback port. They are found
//! through `/proc` and asked for a short summary the way their description says; labdeck
//! does not start, stop or relay them.
//!
//! Where the settings say so (`shared_pages`), a review page of another account's is listed too
//! when it is shared with the user: its
//! server then answers the user's connections and refuses others with 403. Another
//! account's `/proc/<pid>/fd` cannot be read, so its pages are found by the uid of the
//! listening sockets of an account that runs a review tool, and each such port is asked as
//! that tool; one that does not answer as the tool is left out.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use serde::Serialize;
use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::config::Config;
use crate::machine::processes::{self, Process};
use crate::tools::{at, fill, List, Tool};

const ASK_WAIT: Duration = Duration::from_secs(2);
/// How long the list waits for a tool that has answered before; after that it goes by the last
/// answer, and the next list has the new one.
const LIST_WAIT: Duration = Duration::from_millis(400);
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
pub struct Projects(tokio::sync::Mutex<HashMap<u16, Kept>>, std::sync::Mutex<HashMap<u16, (usize, u32, i64)>>, std::sync::Mutex<HashMap<u16, Last>>);

/// What a port was last found to be: the tool, whose it is when another account's, and its row.
struct Last {
    tool: usize,
    uid: Option<u32>,
    review: Option<Review>,
}

/// How long a page of another account's, once listed, may be relayed without listing again.
const SHARED_KEPT: i64 = 600;

impl Projects {
    /// The tool and the account (uid) of the page of another account's that was last listed on
    /// `port`, if lately.
    pub fn shared_at(&self, port: u16, now: i64) -> Option<(usize, u32)> {
        self.1.lock().unwrap().get(&port).filter(|(_, _, at)| now - at < SHARED_KEPT).map(|(tool, owner, _)| (*tool, *owner))
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Review {
    pub tool: String,
    pub title: String,
    pub kind: String,
    pub port: u16,
    pub folder: Option<String>,
    pub items: Vec<Item>,
    /// The account whose page it is, when it is another's that is shared with the user.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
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

/// Every listening loopback socket: its inode, port and the uid that holds it.
fn listening_all(proc_dir: &Path) -> Vec<(u64, u16, u32)> {
    let text = std::fs::read_to_string(proc_dir.join("net/tcp")).unwrap_or_default();
    text.lines()
        .filter_map(|line| {
            let f: Vec<&str> = line.split_whitespace().collect();
            let (address, port) = f.get(1)?.split_once(':')?;
            if address != LOOPBACK || *f.get(3)? != LISTENING {
                return None;
            }
            Some((f.get(9)?.parse().ok()?, u16::from_str_radix(port, 16).ok()?, f.get(7)?.parse().ok()?))
        })
        .collect()
}

/// Every process that runs under a tool's name, whoever's it is, and every one of the user's
/// that runs a tool's module in Python, given the tool's name.
fn running(config: &Config, tools: &[Tool]) -> Vec<Process> {
    // SAFETY: getuid has no preconditions.
    let me = unsafe { libc::getuid() };
    let named = |comm: &str| tools.iter().any(|tool| tool.commands.iter().any(|name| name == comm));
    let mut running = processes::named(&config.proc_dir, |comm| named(comm) || comm.starts_with("python"));
    running.retain_mut(|process| {
        if named(&process.comm) {
            return true;
        }
        let module = if process.uid == me { module_of(&config.proc_dir, process.pid) } else { None };
        let name = module.and_then(|module| tools.iter().find(|tool| tool.modules.iter().any(|own| *own == module))?.commands.first().cloned());
        name.map(|name| process.comm = name).is_some()
    });
    running
}

/// The outermost package of the module a process runs, where Python was started with `-m` first.
fn module_of(proc_dir: &Path, pid: u32) -> Option<String> {
    let line = std::fs::read(proc_dir.join(pid.to_string()).join("cmdline")).ok()?;
    let mut parts = line.split(|byte| *byte == 0).skip(1);
    if parts.next()? != b"-m" {
        return None;
    }
    Some(std::str::from_utf8(parts.next()?).ok()?.split('.').next()?.to_string())
}

/// The ports where a review page of another account's may be: for each account but the
/// user's that runs a tool with a list, each of its listening loopback ports, with the tool
/// and the account. Whether a page is there, and shared, is learned only by asking.
fn others(tools: &[Tool], running: &[Process], sockets: &[(u64, u16, u32)]) -> Vec<(usize, u16, u32)> {
    // SAFETY: getuid has no preconditions.
    let me = unsafe { libc::getuid() };
    let mut running: Vec<(u32, usize)> = running
        .iter()
        .filter(|process| process.uid != me)
        .filter_map(|process| Some((process.uid, tools.iter().position(|tool| tool.list.is_some() && tool.commands.contains(&process.comm))?)))
        .collect();
    running.sort_unstable();
    running.dedup();
    let mut found: Vec<(usize, u16, u32)> = sockets
        .iter()
        .flat_map(|&(_, port, uid)| running.iter().filter(move |(runs, _)| *runs == uid).map(move |(_, tool)| (*tool, port, uid)))
        .collect();
    found.sort_by_key(|(tool, port, _)| (*port, *tool));
    found.dedup();
    found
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
    mine(config, tools, &running(config, tools), &listening_all(&config.proc_dir))
}

fn mine(config: &Config, tools: &[Tool], running: &[Process], sockets: &[(u64, u16, u32)]) -> Vec<(usize, u16)> {
    // SAFETY: getuid has no preconditions.
    let me = unsafe { libc::getuid() };
    let ports: HashMap<u64, u16> = sockets.iter().filter(|(_, _, uid)| *uid == me).map(|(inode, port, _)| (*inode, *port)).collect();
    let mut found = Vec::new();
    for process in running {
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

/// Whether a request that carries `secret` may go to `port` now. The port was found by a scan
/// made earlier, and the tool may have ended and another account's program taken the port
/// since: as the relay does, the kernel is asked right before the connection whether every
/// listener there is the user's. A request without a secret goes as it is.
async fn may_carry(proc_dir: &Path, port: u16, secret: &str) -> bool {
    if secret.is_empty() {
        return true;
    }
    let proc_dir = proc_dir.to_path_buf();
    // SAFETY: getuid has no preconditions.
    let me = unsafe { libc::getuid() };
    tokio::task::spawn_blocking(move || crate::sockets::mine(&proc_dir, port, me)).await.unwrap_or(false)
}

/// The JSON a tool answers on `path`, or nothing if it does not answer in time.
async fn ask(proc_dir: &Path, port: u16, path: &str, secret: &str) -> Option<Value> {
    if !may_carry(proc_dir, port, secret).await {
        return None;
    }
    let head = format!("GET {path} HTTP/1.1\r\nHost: localhost:{port}\r\nAccept: application/json\r\n{secret}Connection: close\r\n\r\n");
    exchange(port, head, &[], None, &[], ASK_WAIT).await.filter(|(status, answer)| *status == 200 && !answer.is_null()).map(|(_, answer)| answer)
}

/// Whether the tool answers `path` with a 2xx status.
pub async fn answers(proc_dir: &Path, port: u16, path: &str, secret: &str) -> bool {
    if !may_carry(proc_dir, port, secret).await {
        return false;
    }
    let head = format!("GET {path} HTTP/1.1\r\nHost: localhost:{port}\r\nAccept: application/json\r\n{secret}Connection: close\r\n\r\n");
    exchange(port, head, &[], None, &[], ASK_WAIT).await.is_some_and(|(status, _)| (200..300).contains(&status))
}

/// Posts a file of `size` bytes, wrapped in `before` and `after`, to a tool and returns
/// what it answered with a 2xx status.
#[allow(clippy::too_many_arguments)]
pub async fn post_file(proc_dir: &Path, port: u16, path: &str, secret: &str, content_type: &str, before: &str, file: &Path, size: u64, after: &str, wait: Duration) -> Option<Value> {
    if !may_carry(proc_dir, port, secret).await {
        return None;
    }
    let head = format!(
        "POST {path} HTTP/1.1\r\nHost: localhost:{port}\r\nAccept: application/json\r\n{secret}Content-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        before.len() as u64 + size + after.len() as u64
    );
    exchange(port, head, before.as_bytes(), Some(file), after.as_bytes(), wait).await.filter(|(status, _)| (200..300).contains(status)).map(|(_, answer)| answer)
}

/// Posts an empty JSON object and returns what the tool answered with a 2xx status.
pub async fn post_empty(proc_dir: &Path, port: u16, path: &str, secret: &str) -> Option<Value> {
    if !may_carry(proc_dir, port, secret).await {
        return None;
    }
    let head = format!("POST {path} HTTP/1.1\r\nHost: localhost:{port}\r\nAccept: application/json\r\n{secret}Content-Type: application/json\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    exchange(port, head, &[], None, &[], ASK_WAIT).await.filter(|(status, _)| (200..300).contains(status)).map(|(_, answer)| answer)
}

/// The pages that may hold the tool's page `/` in a frame, from the `frame-ancestors` of its
/// Content-Security-Policy, asked under the host name it serves its pages at. None when it does
/// not answer; empty when it names no page.
pub async fn frame_ancestors(proc_dir: &Path, port: u16, site: &str, secret: &str) -> Option<Vec<String>> {
    if !may_carry(proc_dir, port, secret).await {
        return None;
    }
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
async fn entries(proc_dir: &Path, list: &List, port: u16, secret: &str) -> Option<(Option<String>, Vec<Entry>, bool)> {
    let answer = ask(proc_dir, port, &list.path, secret).await?;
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

/// The review on `port`. For a page of another account's (`owner`), one that does not answer
/// its list as the tool does, or refuses the user, is none. One of the user's own that does not
/// answer is an error: the row it has when nothing is known of it.
async fn describe(proc_dir: PathBuf, tool: Tool, secret: String, port: u16, projects: Arc<Projects>, now: i64, owner: Option<String>) -> Result<Option<Review>, Review> {
    let mut review = Review { tool: tool.name.clone(), title: tool.title.clone(), kind: tool.kind.clone(), port, folder: None, items: Vec::new(), owner };
    let Some(list) = &tool.list else { return Ok(Some(review)) };
    let kept = {
        let kept = projects.0.lock().await;
        kept.get(&port)
            .filter(|kept| kept.tool == tool.name && now - kept.at < list.keep)
            .map(|kept| (kept.folder.clone(), kept.entries.clone()))
    };
    let (folder, entries) = match kept {
        Some(kept) => kept,
        None => {
            let Some((folder, entries, left_over)) = entries(&proc_dir, list, port, &secret).await else {
                return if review.owner.is_none() { Err(review) } else { Ok(None) };
            };
            if left_over {
                return Ok(None);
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
            let counted = ask(&proc_dir, port, &fill(&count.path, id), &secret).await;
            open = counted.and_then(|counted| at(&counted, &count.array).as_array().map(Vec::len)).unwrap_or(0) as u64;
        }
        review.items.push(Item { path: fill(&tool.open, id), name: entry.name, id: entry.id, layout: entry.layout, open, busy: entry.busy });
    }
    if list.whole && !review.items.is_empty() {
        let name = review.folder.as_deref().and_then(|folder| Path::new(folder).file_name()).map_or_else(|| tool.title.clone(), |name| name.to_string_lossy().into_owned());
        let (open, busy) = review.items.iter().fold((0, false), |(open, busy), item| (open + item.open, busy || item.busy));
        review.items = vec![Item { name, id: None, layout: None, open, busy, path: "/".to_string() }];
    }
    Ok(Some(review))
}

/// The ports of the running tools that take a PDF, with their descriptions.
pub async fn readers(config: Arc<Config>, tools: Arc<Vec<Tool>>) -> Vec<(Tool, u16)> {
    let listed = tools.clone();
    let found = tokio::task::spawn_blocking(move || find(&config, &listed)).await.unwrap_or_default();
    found.into_iter().filter(|(tool, _)| tools[*tool].send.is_some()).map(|(tool, port)| (tools[tool].clone(), port)).collect()
}

/// Makes a port's row and keeps it as the last one. A tool of the user's that did not answer
/// this time, but did before, keeps the row it had.
async fn row(tool: usize, uid: Option<u32>, port: u16, projects: Arc<Projects>, asked: impl std::future::Future<Output = Result<Option<Review>, Review>>) -> Option<Review> {
    let asked = asked.await;
    let mut last = projects.2.lock().unwrap();
    let review = asked.unwrap_or_else(|bare| last.get(&port).filter(|last| (last.tool, last.uid) == (tool, uid)).map_or(Some(bare), |last| last.review.clone()));
    last.insert(port, Last { tool, uid, review: review.clone() });
    review
}

pub async fn list(config: Arc<Config>, tools: Arc<Vec<Tool>>, projects: Arc<Projects>, now: i64) -> Vec<Review> {
    let listed = tools.clone();
    let home = config.account.clone();
    let proc_dir = config.proc_dir.clone();
    let looked = tokio::task::spawn_blocking(move || {
        let (running, sockets) = (running(&config, &listed), listening_all(&config.proc_dir));
        let shared = if config.shared_pages { others(&listed, &running, &sockets) } else { Vec::new() };
        (mine(&config, &listed, &running, &sockets), shared)
    });
    let (found, shared) = looked.await.unwrap_or_default();
    let there = |port: &u16| found.iter().any(|(_, found)| found == port) || shared.iter().any(|(_, found, _)| found == port);
    projects.0.lock().await.retain(|port, _| there(port));
    projects.2.lock().unwrap().retain(|port, _| there(port));
    let mut asked: Vec<_> = found
        .iter()
        .map(|&(tool, port)| (tool, port, None, tokio::spawn(row(tool, None, port, projects.clone(), describe(proc_dir.clone(), tools[tool].clone(), tools[tool].secret(&home), port, projects.clone(), now, None)))))
        .collect();
    // Another account's page gets none of the user's secrets.
    asked.extend(shared.iter().filter(|(_, port, _)| !found.iter().any(|(_, mine)| mine == port)).map(|&(tool, port, uid)| {
        let asked = describe(proc_dir.clone(), tools[tool].clone(), String::new(), port, projects.clone(), now, Some(processes::user_name(uid)));
        (tool, port, Some(uid), tokio::spawn(row(tool, Some(uid), port, projects.clone(), asked)))
    }));
    let mut reviews: Vec<Review> = Vec::new();
    let mut relayed = HashMap::new();
    let until = tokio::time::Instant::now() + LIST_WAIT;
    for (tool, port, uid, mut task) in asked {
        // One that is late goes on being asked, and what it answers is kept for the next list.
        let review = match tokio::time::timeout_at(until, &mut task).await {
            Ok(answered) => answered.ok().flatten(),
            Err(_) => {
                let last = projects.2.lock().unwrap().get(&port).filter(|last| (last.tool, last.uid) == (tool, uid)).map(|last| last.review.clone());
                match last {
                    Some(review) => review,
                    // The user's own is waited for the first time; another account's is not.
                    None if uid.is_none() => task.await.ok().flatten(),
                    None => None,
                }
            }
        };
        if let Some(review) = review {
            if reviews.iter().any(|listed| listed.port == review.port) {
                continue;
            }
            if let Some(uid) = uid {
                relayed.insert(review.port, (tool, uid, now));
            }
            reviews.push(review);
        }
    }
    *projects.1.lock().unwrap() = relayed;
    reviews.sort_by_key(|review| review.port);
    reviews
}
