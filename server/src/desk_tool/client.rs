//! The other end of the socket: `labdeck tool` in a shell, and the same as an MCP server.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use base64::Engine;
use serde_json::{json, Value};

use serde::{Deserialize, Serialize};

use super::{lock, now, Answer, Asked, Request, Shown, Workspace};

/// A labdeck that is being restarted is back within this.
const RESTART: Duration = Duration::from_secs(20);
/// Milliseconds in which nobody has read an answer and decided on it.
const THOUGHT: u64 = 700;

/// What this asker was shown. An agent asks for several things at once, and they come one after the
/// other: each was decided on what was there before the first.
#[derive(Serialize, Deserialize, Default)]
struct Memory {
    decided: Shown,
    last: Shown,
    at: u64,
}

impl Memory {
    /// A request comes. Gives what it was decided on.
    fn asks(&mut self, now: u64) -> Shown {
        if now.saturating_sub(self.at) >= THOUGHT {
            self.decided = self.last;
        }
        self.decided
    }

    /// Its answer is given.
    fn hears(&mut self, shown: Shown, now: u64) {
        self.last = Shown { picture: shown.picture.or(self.last.picture), terminal: shown.terminal.or(self.last.terminal) };
        self.at = now;
    }
}

/// The command line is a new process each time. An agent's shells all belong to the pane it runs in.
fn remembered(folder: &Path) -> PathBuf {
    folder.join(format!("asker{}", std::env::var("TMUX_PANE").unwrap_or_default().replace('/', "")))
}

#[derive(clap::Subcommand)]
pub enum Command {
    #[command(flatten)]
    Do(Request),
    /// Serve the same commands to an agent as an MCP server on stdin and stdout
    Mcp,
}

pub fn run(command: Command) -> Result<(), String> {
    let folder = std::env::var_os("LABDECK_WORKSPACE").map(PathBuf::from);
    let folder = folder.ok_or("LABDECK_WORKSPACE is not set: `labdeck tool` works in the terminal of a workspace in labdeck's Programs (프로그램) app")?;
    match command {
        Command::Mcp => {
            mcp(&folder);
            Ok(())
        }
        Command::Do(request) => {
            let file = remembered(&folder);
            let read = || std::fs::read(&file).ok().and_then(|bytes| serde_json::from_slice::<Memory>(&bytes).ok()).unwrap_or_default();
            let mut memory = read();
            let shown = memory.asks(now());
            let answer = ask(connect(&folder, RESTART)?, Asked { shown, request })?;
            memory.hears(answer.shown, now());
            let kept = super::private_file(&file).and_then(|mut file| file.write_all(&serde_json::to_vec(&memory)?));
            kept.map_err(|e| format!("{}\n[this cannot be kept in the workspace's folder: {e}]", answer.text))?;
            if !answer.ok {
                return Err(answer.text);
            }
            println!("{}", answer.text);
            Ok(())
        }
    }
}

fn connect(folder: &Path, limit: Duration) -> Result<UnixStream, String> {
    let start = Instant::now();
    loop {
        match UnixStream::connect(Workspace::socket(folder)) {
            Ok(stream) => return Ok(stream),
            Err(e) if start.elapsed() > limit => return Err(format!("labdeck does not answer for this workspace ({e}). Nothing was sent. It may be stopped, or the workspace is closed")),
            Err(_) => std::thread::sleep(Duration::from_millis(200)),
        }
    }
}

/// Sends the request, once: a click asked for a second time would happen twice.
fn ask(stream: UnixStream, asked: Asked) -> Result<Answer, String> {
    let lost = "labdeck stopped before it answered. The action may have happened or not: look before you do it again";
    let mut line = serde_json::to_vec(&asked).map_err(|e| e.to_string())?;
    line.push(b'\n');
    (&stream).write_all(&line).map_err(|_| lost)?;
    let mut answer = String::new();
    match BufReader::new(stream).read_line(&mut answer) {
        Ok(n) if n > 0 => serde_json::from_str(&answer).map_err(|_| lost.to_string()),
        _ => Err(lost.into()),
    }
}

/// The calls that are not answered yet, each with its connection once it has one. One that was
/// called off is not among them.
type Calls = HashMap<String, Option<UnixStream>>;

/// JSON-RPC, a message a line. Each call has a thread and a connection of its own, so one that
/// is called off ends at the other end too.
fn mcp(folder: &Path) {
    let calls: Arc<Mutex<Calls>> = Arc::default();
    let memory: Arc<Mutex<Memory>> = Arc::default();
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { return };
        let Ok(message) = serde_json::from_str::<Value>(&line) else {
            if !line.trim().is_empty() {
                say(&json!({"jsonrpc": "2.0", "id": null, "error": {"code": -32700, "message": "not JSON"}}));
            }
            continue;
        };
        let (id, params) = (message["id"].clone(), &message["params"]);
        if id.is_null() {
            if message["method"] == "notifications/cancelled" {
                if let Some(Some(call)) = lock(&calls).remove(&params["requestId"].to_string()) {
                    let _ = call.shutdown(std::net::Shutdown::Both);
                }
            }
            continue;
        }
        let result = match message["method"].as_str().unwrap_or_default() {
            "initialize" => {
                let mut hello = json!({
                    "protocolVersion": params["protocolVersion"].as_str().unwrap_or("2025-06-18"),
                    "capabilities": {"tools": {}},
                    "serverInfo": {"name": "labdeck", "version": env!("CARGO_PKG_VERSION")},
                });
                if std::env::var("LABDECK_MCP_GUIDE").as_deref() == Ok("1") {
                    use crate::workspaces::agent;
                    hello["instructions"] = agent::instructions(&agent::labdeck().to_string_lossy()).into();
                }
                Ok(hello)
            }
            "ping" => Ok(json!({})),
            "tools/list" => Ok(json!({"tools": tools()})),
            "tools/call" => {
                let mut request = params["arguments"].clone();
                if !request.is_object() {
                    request = json!({});
                }
                request["do"] = params["name"].clone();
                let (folder, calls, memory) = (folder.to_path_buf(), calls.clone(), memory.clone());
                let shown = lock(&memory).asks(now());
                lock(&calls).insert(id.to_string(), None);
                std::thread::spawn(move || {
                    let answer = call(&folder, &calls, &id, shown, request);
                    lock(&calls).remove(&id.to_string());
                    lock(&memory).hears(answer.shown, now());
                    let result = result(answer);
                    say(&json!({"jsonrpc": "2.0", "id": id, "result": result}));
                });
                continue;
            }
            other => Err(json!({"code": -32601, "message": format!("no method {other}")})),
        };
        say(&match result {
            Ok(result) => json!({"jsonrpc": "2.0", "id": id, "result": result}),
            Err(error) => json!({"jsonrpc": "2.0", "id": id, "error": error}),
        });
    }
    // The agent is gone: what it still asked for ends.
    for call in lock(&calls).values().flatten() {
        let _ = call.shutdown(std::net::Shutdown::Both);
    }
}

fn call(folder: &Path, calls: &Mutex<Calls>, id: &Value, shown: Shown, request: Value) -> Answer {
    let answer = (|| {
        let request: Request = serde_json::from_value(request).map_err(|e| format!("not understood: {e}"))?;
        let stream = connect(folder, RESTART)?;
        // labdeck may have been away for a while.
        *lock(calls).get_mut(&id.to_string()).ok_or("called off. Nothing was sent")? = Some(stream.try_clone().map_err(|e| e.to_string())?);
        ask(stream, Asked { shown, request })
    })();
    answer.unwrap_or_else(Answer::failed)
}

fn result(answer: Answer) -> Value {
    let mut content = vec![json!({"type": "text", "text": answer.text})];
    if let Some(picture) = answer.picture.and_then(|path| std::fs::read(path).ok()) {
        let data = base64::engine::general_purpose::STANDARD.encode(picture);
        content.push(json!({"type": "image", "data": data, "mimeType": "image/png"}));
    }
    json!({"content": content, "isError": !answer.ok})
}

fn say(message: &Value) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{message}");
    let _ = out.flush();
}

fn tools() -> Value {
    let number = |what: &str| json!({"type": "integer", "description": what});
    let text = |what: &str| json!({"type": "string", "description": what});
    let mods = json!({"type": "array", "items": {"type": "string", "enum": ["ctrl", "shift", "alt", "super"]}, "description": "Keys held meanwhile"});
    let look = number("The picture the coordinates are of; the last one you got unless given. Give it when several agents share these tools");
    let window = text("A window's number from `windows` or a picture");
    let into = text("The number of a window in your last picture; the window you used last unless given");
    let at = |more: Value| {
        let mut all = json!({"x": number("In the picture"), "y": number("In the picture"), "mods": mods, "look": look});
        all.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        all
    };
    let tool = |name: &str, what: &str, properties: Value, required: &[&str], looks: bool| {
        json!({
            "name": name,
            "description": what,
            "inputSchema": {"type": "object", "properties": properties, "required": required, "additionalProperties": false},
            "annotations": {"readOnlyHint": looks},
            // These few are wanted at every step: Claude Code then does not make the agent search for them.
            "_meta": {"anthropic/alwaysLoad": true},
        })
    };
    json!([
        tool("windows", "List the windows of the programs in the workspace: number, program, kind, title, size, terminal pane.", json!({}), &[], true),
        tool("look", "Take a picture of all windows of one program as they lie on the screen, with their numbers and places.", json!({"window": window}), &[], true),
        tool("click", "Click at a place of the picture. Refused, with a new picture, when the owner used the display or the windows changed since.", at(json!({})), &["x", "y"], false),
        tool("double", "Double click at a place of the picture.", at(json!({})), &["x", "y"], false),
        tool("right", "Click the right button at a place of the picture.", at(json!({})), &["x", "y"], false),
        tool("move", "Move the pointer to a place of the picture.", at(json!({})), &["x", "y"], false),
        tool("drag", "Drag with the left button from the first point over the others to the last.",
            json!({"points": {"type": "array", "items": {"type": "integer"}, "minItems": 4, "description": "x1, y1, x2, y2, and more points"}, "slow": {"type": "boolean", "description": "Spread it over time, for a program that ignores a quick one"}, "mods": mods, "look": look}),
            &["points"], false),
        tool("scroll", "Turn the wheel at a place of the picture.", at(json!({"dx": number("Steps to the right, negative to the left"), "dy": number("Steps down, negative up")})), &["x", "y", "dx", "dy"], false),
        tool("type", "Type text into the window you clicked last, or into a named one. Any language.", json!({"text": text("A line break is Enter"), "window": into}), &["text"], false),
        tool("key", "Press a key or a chord: enter, escape, tab, f5, ctrl+s.", json!({"key": text("The key"), "window": into}), &["key"], false),
        tool("shell", "Show the last lines of the workspace's terminal and what it waits for.", json!({"lines": number("40 unless given")}), &[], true),
        tool("run", "Give a line to the prompt in the workspace's terminal (a shell, Tcl, Python) and wait up to 100 s for its output.", json!({"line": text("The line"), "no_wait": {"type": "boolean", "description": "Come back at once"}}), &["line"], false),
        tool("answer", "Answer a program that asks something in the terminal.", json!({"text": text("The answer; Enter is added")}), &["text"], false),
        tool("wait", "Wait for a window, for text in the terminal, or with neither for what runs now to end.",
            json!({"window": text("Part of the window's title"), "text": text("A regular expression, as of grep -E"), "seconds": number("At most 120; 30 unless given")}), &[], true),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::{FromArgMatches, Subcommand};

    #[test]
    fn what_is_asked_for_at_once_was_decided_on_what_was_there_before() {
        let picture = |id| Shown { picture: Some(id), terminal: None };
        let mut memory = Memory::default();
        assert_eq!(memory.asks(10_000), Shown::default());
        memory.hears(picture(1), 10_500);
        assert_eq!(memory.asks(10_600), Shown::default(), "a look and a click at once");
        memory.hears(Shown { picture: None, terminal: Some(7) }, 11_100);
        assert_eq!(memory.asks(14_000), Shown { picture: Some(1), terminal: Some(7) });
        for id in 2..5 {
            memory.hears(picture(id), 14_000 + 900 * u64::from(id));
            assert_eq!(memory.asks(14_010 + 900 * u64::from(id)).picture, Some(1), "{id}");
        }
        assert_eq!(memory.asks(20_000).picture, Some(4));
    }

    #[test]
    fn mcp_and_the_command_line_have_the_same_commands() {
        let line = Request::augment_subcommands(clap::Command::new("tool"));
        let mut commands: Vec<&str> = line.get_subcommands().map(clap::Command::get_name).collect();
        let tools = tools();
        let mut names: Vec<&str> = tools.as_array().unwrap().iter().map(|tool| tool["name"].as_str().unwrap()).collect();
        commands.sort();
        names.sort();
        assert_eq!(commands, names);
        // Every property of a tool is one the request knows.
        for tool in tools.as_array().unwrap() {
            let mut request = json!({"do": tool["name"]});
            for (name, property) in tool["inputSchema"]["properties"].as_object().unwrap() {
                request[name] = match property["type"].as_str().unwrap() {
                    "integer" => json!(3),
                    "boolean" => json!(true),
                    "array" if name == "points" => json!([1, 2, 3, 4]),
                    "array" => json!(["ctrl"]),
                    _ => json!("x"),
                };
            }
            let read: Request = serde_json::from_value(request.clone()).unwrap();
            assert_eq!(serde_json::to_value(&read).unwrap(), request, "{}", tool["name"]);
        }
    }

    #[test]
    fn the_command_line_takes_negative_numbers_and_dashes() {
        let read = |args: &[&str]| {
            let line = Request::augment_subcommands(clap::Command::new("tool"));
            let read = line.try_get_matches_from([&["tool"], args].concat()).map_err(|e| e.to_string())?;
            Request::from_arg_matches(&read).map_err(|e| e.to_string()).map(|r| serde_json::to_value(r).unwrap())
        };
        assert_eq!(read(&["scroll", "10", "20", "0", "-3"]).unwrap()["dy"], -3);
        assert_eq!(read(&["type", "-rf --x"]).unwrap()["text"], "-rf --x");
        assert_eq!(read(&["click", "1", "2", "--mods", "ctrl,shift", "--look", "7"]).unwrap(), json!({"do": "click", "x": 1, "y": 2, "mods": ["ctrl", "shift"], "look": 7}));
        assert_eq!(read(&["drag", "1", "2", "3", "4", "--slow"]).unwrap()["points"], json!([1, 2, 3, 4]));
        assert!(read(&["drag", "1", "2"]).is_err());
    }
}
