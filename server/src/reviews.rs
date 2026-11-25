//! The paper and page review servers (tex-mcp-web, html-mcp-web) the user has running.
//!
//! Each is a program of the user's listening on its own loopback port. They are found
//! through `/proc` and asked for a short summary; labdeck does not start, stop or relay them.

use std::collections::HashMap;
use std::path::Path;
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
        "tex-mcp" => Some(Kind::Paper),
        "html-mcp" => Some(Kind::Pages),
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

async fn describe(kind: Kind, port: u16) -> Review {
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
            let Some(state) = ask(port, "/state").await else { return review };
            let Some(artifacts) = state["artifacts"].as_object() else { return review };
            review.folder = text(&state["project_dir"]);
            for (alias, artifact) in artifacts {
                review.items.push(Item {
                    name: text(&artifact["main_file"]).unwrap_or_else(|| alias.clone()),
                    artifact: Some(alias.clone()),
                    layout: text(&artifact["layout"]),
                    open: artifact["comment_counts"]["open"].as_u64().unwrap_or(0),
                    busy: false,
                });
            }
            review.items.sort_by(|a, b| a.name.cmp(&b.name));
        }
    }
    review
}

pub async fn list(config: std::sync::Arc<Config>) -> Vec<Review> {
    let found = tokio::task::spawn_blocking(move || find(&config)).await.unwrap_or_default();
    let asked: Vec<_> = found.into_iter().map(|(kind, port)| tokio::spawn(describe(kind, port))).collect();
    let mut reviews = Vec::new();
    for task in asked {
        if let Ok(review) = task.await {
            reviews.push(review);
        }
    }
    reviews
}
