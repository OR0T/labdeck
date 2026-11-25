//! The paper and page review servers (tex-mcp-web, html-mcp-web) the user has running.
//!
//! Each is a program of the user's listening on its own loopback port. They are found
//! through `/proc` and asked for a short summary; labdeck does not start, stop or relay them.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use serde::Serialize;
use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::config::Config;
use crate::machine::processes;

const ASK_WAIT: Duration = Duration::from_secs(2);
const ANSWER_LIMIT: u64 = 4 * 1024 * 1024;
/// 127.0.0.1 as `/proc/net/tcp` writes it.
const LOOPBACK: &str = "0100007F";
const LISTENING: &str = "0A";
/// How long the pages of an html-mcp-web project are remembered, in seconds.
const PAGES_KEPT: i64 = 300;

/// One page of an html-mcp-web project, as its `/state` named it.
#[derive(Clone)]
struct Page {
    alias: String,
    name: String,
    layout: Option<String>,
}

struct Project {
    at: i64,
    folder: Option<String>,
    pages: Vec<Page>,
}

/// The pages of each html-mcp-web project, by port. Reading `/state` makes that server
/// catch up and check layouts, so it is read once in a while and not on every listing.
#[derive(Default)]
pub struct Projects(tokio::sync::Mutex<HashMap<u16, Project>>);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// tex-mcp-web: one paper.
    Paper,
    /// html-mcp-web: slides and reports of one project.
    Pages,
}

#[derive(Debug, Clone, Serialize)]
pub struct Review {
    pub kind: Kind,
    pub port: u16,
    pub folder: Option<String>,
    pub items: Vec<Item>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Item {
    pub name: String,
    /// What html-mcp-web calls this page; a paper has none.
    pub artifact: Option<String>,
    pub layout: Option<String>,
    /// Comment threads still open.
    pub open: u64,
    pub busy: bool,
}

fn kind_of(comm: &str) -> Option<Kind> {
    match comm {
        "tex-mcp" | "tex-mcp-web" | "tex-web" => Some(Kind::Paper),
        "html-mcp" | "html-mcp-web" => Some(Kind::Pages),
        _ => None,
    }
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

/// Which of the user's review servers listen where, in port order.
pub fn find(config: &Config) -> Vec<(Kind, u16)> {
    // SAFETY: getuid has no preconditions.
    let me = unsafe { libc::getuid() };
    let ports = listening(&config.proc_dir, me);
    let mut found = Vec::new();
    for process in processes::read(&config.proc_dir) {
        let Some(kind) = kind_of(&process.comm).filter(|_| process.uid == me) else { continue };
        for inode in sockets_of(&config.proc_dir, process.pid) {
            if let Some(port) = ports.get(&inode) {
                found.push((kind, *port));
            }
        }
    }
    found.sort_by_key(|(_, port)| *port);
    found.dedup();
    found
}

/// The JSON a review server answers on `path`, or nothing if it does not answer in time.
async fn ask(port: u16, path: &str) -> Option<Value> {
    let exchange = async {
        let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.ok()?;
        let request = format!("GET {path} HTTP/1.1\r\nHost: localhost:{port}\r\nAccept: application/json\r\nConnection: close\r\n\r\n");
        stream.write_all(request.as_bytes()).await.ok()?;
        let mut answer = Vec::new();
        stream.take(ANSWER_LIMIT).read_to_end(&mut answer).await.ok()?;
        Some(answer)
    };
    let answer = tokio::time::timeout(ASK_WAIT, exchange).await.ok()??;
    let split = answer.windows(4).position(|window| window == b"\r\n\r\n")?;
    let head = std::str::from_utf8(&answer[..split]).ok()?;
    if head.split_whitespace().nth(1)? != "200" {
        return None;
    }
    serde_json::from_slice(&answer[split + 4..]).ok()
}

fn text(value: &Value) -> Option<String> {
    value.as_str().map(str::to_string)
}

/// A path segment with everything but plain letters and digits escaped.
fn segment(text: &str) -> String {
    text.bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' => (byte as char).to_string(),
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

async fn project(port: u16) -> Option<(Option<String>, Vec<Page>)> {
    let state = ask(port, "/state").await?;
    let artifacts = state["artifacts"].as_object()?;
    let mut pages: Vec<Page> = artifacts
        .iter()
        .map(|(alias, artifact)| Page {
            alias: alias.clone(),
            name: text(&artifact["main_file"]).unwrap_or_else(|| alias.clone()),
            layout: text(&artifact["layout"]),
        })
        .collect();
    pages.sort_by(|a, b| a.name.cmp(&b.name));
    Some((text(&state["project_dir"]), pages))
}

async fn describe(kind: Kind, port: u16, projects: Arc<Projects>, now: i64) -> Review {
    let mut review = Review { kind, port, folder: None, items: Vec::new() };
    match kind {
        Kind::Paper => {
            let Some(paper) = ask(port, "/paper").await else { return review };
            let Some(name) = text(&paper["main_file"]) else { return review };
            review.folder = text(&paper["watch_dir"]);
            review.items.push(Item {
                name,
                artifact: None,
                layout: None,
                open: paper["comments"]["open"].as_u64().unwrap_or(0),
                busy: paper["compiling"].as_bool().unwrap_or(false),
            });
        }
        Kind::Pages => {
            let kept = {
                let kept = projects.0.lock().await;
                kept.get(&port).filter(|project| now - project.at < PAGES_KEPT).map(|project| (project.folder.clone(), project.pages.clone()))
            };
            let (folder, pages) = match kept {
                Some(kept) => kept,
                None => {
                    let Some((folder, pages)) = project(port).await else { return review };
                    projects.0.lock().await.insert(port, Project { at: now, folder: folder.clone(), pages: pages.clone() });
                    (folder, pages)
                }
            };
            review.folder = folder;
            for page in pages {
                let comments = ask(port, &format!("/artifacts/{}/comments?status=open", segment(&page.alias))).await;
                let open = comments.and_then(|comments| comments["comments"].as_array().map(Vec::len)).unwrap_or(0) as u64;
                review.items.push(Item { name: page.name, artifact: Some(page.alias), layout: page.layout, open, busy: false });
            }
        }
    }
    review
}

pub async fn list(config: Arc<Config>, projects: Arc<Projects>, now: i64) -> Vec<Review> {
    let found = tokio::task::spawn_blocking(move || find(&config)).await.unwrap_or_default();
    projects.0.lock().await.retain(|port, _| found.iter().any(|(kind, found)| *kind == Kind::Pages && found == port));
    let asked: Vec<_> = found.into_iter().map(|(kind, port)| tokio::spawn(describe(kind, port, projects.clone(), now))).collect();
    let mut reviews = Vec::new();
    for task in asked {
        if let Ok(review) = task.await {
            reviews.push(review);
        }
    }
    reviews
}
