//! Every Claude Code and Codex session at one look: its steps, what it does now
//! and what its subagents do.

use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use super::locate::safe_id;
use super::reading::{open, Now, Reading};
use super::{status::State, Info};
use crate::app::AppState;
use crate::tmux::ids::PaneId;
use crate::tmux::list;

mod rollout;
pub(super) use rollout::Rollout;

/// The most subagents shown of a session, those at work aside, which all are.
const MOST_AGENTS: usize = 8;
/// A subagent that ended is shown this long, or for as long as the turn it ended in goes on.
const ENDED_FOR: i64 = 30 * 60;
/// The most one of the small files may hold, and the most tasks read of a session.
const SMALL: u64 = 256 * 1024;
const MOST_TASKS: usize = 500;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Progress {
    Pending,
    InProgress,
    Completed,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
pub struct Step {
    #[serde(rename(deserialize = "subject"))]
    title: String,
    status: Progress,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct Meta {
    #[serde(default)]
    description: String,
    /// Written when the agent stops, and taken out again when it is sent on.
    #[serde(default)]
    finished: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
enum Going {
    Running,
    Ended,
    Stopped,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Agent {
    id: String,
    name: String,
    state: Going,
    now: Option<Now>,
    #[serde(skip)]
    changed: i64,
}

#[derive(Debug, Default, PartialEq, Serialize)]
pub struct Agents {
    shown: Vec<Agent>,
    /// How many there are, with those left out of `shown`, and how many are at work.
    total: usize,
    running: usize,
}

#[derive(Debug, Serialize)]
pub struct Session {
    kind: &'static str,
    id: String,
    name: String,
    folder: String,
    state: &'static str,
    /// Where labdeck can open it; none for one outside tmux.
    pane: Option<PaneId>,
    /// Since when it waits or rests.
    since: i64,
    /// When the owner last asked something.
    asked: i64,
    /// What it works for, when it has steps or was given a goal.
    goal: Option<String>,
    request: Option<String>,
    steps: Vec<Step>,
    now: Option<Now>,
    /// What it waits to hear, in its own words.
    question: String,
    plan: bool,
    agents: Agents,
}

/// What a small file held when it was last read, for as long as it stays as it is.
struct Files<T> {
    known: HashMap<PathBuf, (SystemTime, u64, Option<T>)>,
}

impl<T> Default for Files<T> {
    fn default() -> Self {
        Files { known: HashMap::new() }
    }
}

impl<T: DeserializeOwned + Clone> Files<T> {
    /// What the file holds and when it was written; none when it is gone, is no regular file or
    /// does not say what it should.
    fn get(&mut self, path: PathBuf) -> Option<(T, SystemTime)> {
        let found = std::fs::symlink_metadata(&path).ok().filter(|meta| meta.is_file())?;
        let (modified, len) = (found.modified().ok()?, found.len());
        if self.known.get(&path).is_none_or(|(at, size, _)| (*at, *size) != (modified, len)) {
            let mut bytes = Vec::new();
            open(&path).ok()?.take(SMALL).read_to_end(&mut bytes).ok()?;
            self.known.insert(path.clone(), (modified, len, serde_json::from_slice(&bytes).ok()));
        }
        self.known[&path].2.clone().map(|held| (held, modified))
    }

    /// Forgets the files outside these folders.
    fn keep(&mut self, folders: &HashSet<PathBuf>) {
        self.known.retain(|path, _| path.parent().is_some_and(|parent| folders.contains(parent)));
    }
}

/// What is kept from one look to the next.
#[derive(Default)]
pub struct Kept {
    readings: HashMap<PathBuf, Reading>,
    tasks: Files<Step>,
    metas: Files<Meta>,
}

fn seconds(time: SystemTime) -> i64 {
    time.duration_since(UNIX_EPOCH).unwrap_or(Duration::ZERO).as_secs() as i64
}

/// `path` with every link followed, if it is still in the folder `root`.
fn inside(root: &Path, path: &Path) -> Option<PathBuf> {
    path.canonicalize().ok().filter(|real| real.starts_with(root))
}

/// The names in a folder that begin and end so, without both, when what is between is an id.
fn ids(folder: &Path, begins: &str, ends: &str) -> Vec<String> {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let id = |name: &str| name.strip_prefix(begins)?.strip_suffix(ends).filter(|id| safe_id(id)).map(str::to_string);
    entries.filter_map(|entry| id(entry.file_name().to_str()?)).collect()
}

impl Kept {
    /// The session's list of tasks in its order, and when it was last changed.
    fn steps(&mut self, folder: &Path) -> (Vec<Step>, i64) {
        let mut numbers: Vec<u64> = ids(folder, "", ".json").iter().filter_map(|id| id.parse().ok()).collect();
        numbers.sort_unstable();
        let found = numbers.into_iter().take(MOST_TASKS).filter_map(|n| self.tasks.get(folder.join(format!("{n}.json"))));
        let (steps, changed): (Vec<Step>, Vec<i64>) = found.map(|(step, at)| (step, seconds(at))).unzip();
        (steps, changed.into_iter().max().unwrap_or(0))
    }

    /// The subagents of a session that are at work or ended a short while ago.
    ///
    /// Claude Code writes `finished` in an agent's `.meta.json` when it stops and takes it out
    /// when it is sent on. One without it is at work, unless its last line says it was
    /// interrupted, or it was last written to before the session's process began: a restart ends
    /// every agent and writes nothing. One with it is at work all the same while the last the
    /// session heard of it is that it waits on background work of its own.
    fn agents(&mut self, folder: &Path, of: &Reading, started: i64, ended_since: i64) -> Agents {
        let waiting: HashSet<&str> = of.waiting(started).collect();
        let mut found = Vec::new();
        for id in ids(folder, "agent-", ".meta.json") {
            let Some((meta, written)) = self.metas.get(folder.join(format!("agent-{id}.meta.json"))) else { continue };
            let waits = waiting.contains(id.as_str());
            let talk = folder.join(format!("agent-{id}.jsonl"));
            let mut changed = seconds(written);
            let mut state = Going::Ended;
            let mut now = None;
            if !meta.finished || waits {
                changed = changed.max(std::fs::symlink_metadata(&talk).and_then(|meta| meta.modified()).map_or(0, seconds));
                if changed < started {
                    continue;
                }
                let reading = self.readings.entry(talk.clone()).or_insert_with(|| Reading::new(true));
                // One that has not written yet is at work as well.
                let _ = reading.follow(&talk);
                state = if reading.interrupted { Going::Stopped } else { Going::Running };
                now = (state == Going::Running).then(|| reading.now(started, waits));
            }
            if state == Going::Running || changed >= ended_since {
                let name = meta.description.chars().take(200).collect();
                found.push(Agent { id, name, state, now, changed });
            }
        }
        Self::shown(found)
    }

    fn shown(mut found: Vec<Agent>) -> Agents {
        let running = found.iter().filter(|agent| agent.state == Going::Running).count();
        let total = found.len();
        // Those at work by name, so that a row stays where it is; then the latest that ended.
        found.sort_by(|a, b| {
            let rests = |agent: &Agent| agent.state != Going::Running;
            rests(a).cmp(&rests(b)).then_with(|| if rests(a) { b.changed.cmp(&a.changed) } else { a.name.cmp(&b.name) }).then_with(|| a.id.cmp(&b.id))
        });
        found.truncate(running.max(MOST_AGENTS));
        Agents { shown: found, total, running }
    }

    fn session(&mut self, root: &Path, home: &Path, pane: Option<PaneId>, info: Info, now: i64) -> Session {
        let located = info.located;
        let started = located.started;
        let id = located.session_id;
        // Codex paths come from live process ownership checks, never a directory match.
        let codex = super::is_codex(&located.transcript);
        let transcript = if codex {
            (!located.transcript.as_os_str().is_empty()).then_some(located.transcript)
        } else {
            inside(root, &located.transcript)
        };
        let key = transcript.clone().unwrap_or_default();
        let mut reading = self.readings.remove(&key).unwrap_or_else(|| Reading::new(false));
        if let Some(path) = &transcript {
            let _ = reading.follow(path);
        }

        let (mut steps, changed) = if codex {
            reading.codex.as_ref().map(|s| (s.steps.clone(), s.changed)).unwrap_or_default()
        } else {
            inside(root, &root.join("tasks").join(&id)).map_or_else(Default::default, |folder| self.steps(&folder))
        };
        let asked = reading.request.as_ref().map_or(0, |said| said.at);
        if steps.iter().all(|step| step.status == Progress::Completed) && asked > changed {
            // The list of work done before what was asked last.
            steps.clear();
        }

        let agents = if codex {
            reading.codex.as_ref().map_or_else(Agents::default, |s| s.agents(started, now))
        } else {
            transcript
                .and_then(|path| inside(root, &path.with_extension("").join("subagents")))
                .map_or_else(Agents::default, |folder| {
                    let turn = if reading.ended { now } else { reading.turn };
                    self.agents(&folder, &reading, started, turn.min(now - ENDED_FOR))
                })
        };

        let request = reading.request.as_ref().map(|said| said.text.clone());
        let planned = reading.planned.as_ref().map(|said| said.text.clone());
        let goal = reading.goal.clone().or_else(|| if steps.is_empty() { None } else { planned.or_else(|| request.clone()) });
        let cwd = Path::new(&located.cwd);
        // What it left running is work still going on, though the session itself takes a new request.
        let state = if info.state == State::Done && located.background > 0 { State::Working } else { info.state };
        let session = Session {
            kind: if codex { "codex" } else { "claude" },
            // One without a name goes by its folder's, and one of no such folder by its id.
            name: [located.name, cwd.file_name().unwrap_or_default().to_string_lossy().into_owned()].into_iter().find(|name| !name.is_empty()).unwrap_or_else(|| id.clone()),
            folder: match cwd.strip_prefix(home) {
                Ok(rest) if rest.as_os_str().is_empty() => "~".into(),
                Ok(rest) => format!("~/{}", rest.display()),
                Err(_) => located.cwd,
            },
            state: state.as_str(),
            pane,
            since: match located.status.as_deref() {
                Some("waiting") if located.status_since > 0 => located.status_since,
                _ if reading.last > 0 => reading.last,
                _ => started.max(info.since),
            },
            asked,
            goal,
            request,
            now: (state == State::Working).then(|| reading.now(started, false)),
            question: if info.state.needs_terminal() { info.summary } else { String::new() },
            plan: info.plan,
            steps,
            agents,
            id,
        };
        if !key.as_os_str().is_empty() {
            self.readings.insert(key, reading);
        }
        session
    }

    /// Reads what changed of these sessions, and forgets every other.
    fn look(&mut self, claude_dir: &Path, home: &Path, found: Vec<(Option<PaneId>, Info)>, now: i64) -> Vec<Session> {
        let root = claude_dir.canonicalize().ok();
        let mut folders = HashSet::new();
        let mut transcripts = HashSet::new();
        for (_, info) in &found {
            if super::is_codex(&info.located.transcript) {
                transcripts.insert(info.located.transcript.clone());
                continue;
            }
            let Some(root) = &root else { continue };
            folders.insert(root.join("tasks").join(&info.located.session_id));
            folders.extend(inside(root, &info.located.transcript.with_extension("").join("subagents")));
            transcripts.extend(inside(root, &info.located.transcript));
        }
        self.tasks.keep(&folders);
        self.metas.keep(&folders);
        self.readings.retain(|path, _| transcripts.contains(path) || path.parent().is_some_and(|parent| folders.contains(parent)));
        found.into_iter()
            .filter(|(_, info)| root.is_some() || super::is_codex(&info.located.transcript))
            .map(|(pane, info)| self.session(root.as_deref().unwrap_or(claude_dir), home, pane, info, now))
            .collect()
    }
}

/// Every session of the account that runs now.
pub async fn sessions(state: &AppState) -> Vec<Session> {
    let snapshot = list::snapshot(&state.tmux).await.unwrap_or_default();
    let (inside, outside) = super::look_everywhere(state, super::panes_of(&snapshot)).await;
    let found = inside.into_iter().map(|(pane, info)| (Some(pane), info)).chain(outside.into_iter().map(|info| (None, info))).collect();
    let files = state.clone();
    tokio::task::spawn_blocking(move || {
        let mut kept = files.claude.overview.lock().unwrap_or_else(|p| p.into_inner());
        kept.look(&files.config.claude_dir, &files.config.account, found, files.clock.now())
    })
    .await
    .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::super::locate::Located;
    use super::*;
    use serde_json::{json, Value};

    const NOW: i64 = 1_800_000_000;
    /// When the made-up session's process began.
    const STARTED: i64 = NOW - 10_000;

    struct World {
        dir: tempfile::TempDir,
        kept: Kept,
    }

    /// `at` as Claude Code writes it, for the hours round NOW (2027-01-15T08:00:00Z).
    fn time(at: i64) -> String {
        let of_day = at - (NOW - 8 * 3600);
        format!("2027-01-15T{:02}:{:02}:{:02}.000Z", of_day / 3600, of_day / 60 % 60, of_day % 60)
    }

    impl World {
        fn new() -> World {
            let dir = tempfile::tempdir().unwrap();
            for folder in ["projects/p/s1/subagents", "tasks/s1"] {
                std::fs::create_dir_all(dir.path().join(folder)).unwrap();
            }
            World { dir, kept: Kept::default() }
        }

        fn put(&self, name: &str, text: &str, at: i64) {
            let path = self.dir.path().join(name);
            std::fs::write(&path, text).unwrap();
            let file = std::fs::OpenOptions::new().append(true).open(path).unwrap();
            file.set_modified(UNIX_EPOCH + Duration::from_secs(at as u64)).unwrap();
        }

        fn task(&self, n: u32, subject: &str, status: &str, at: i64) {
            self.put(&format!("tasks/s1/{n}.json"), &json!({"id": n.to_string(), "subject": subject, "description": "d", "status": status, "blocks": [], "blockedBy": []}).to_string(), at);
        }

        fn talk(&self, lines: &[Value]) {
            let text: String = lines.iter().map(|line| format!("{line}\n")).collect();
            self.put("projects/p/s1.jsonl", &text, NOW);
        }

        /// A subagent whose files were last written at these times.
        fn agent(&self, id: &str, name: &str, finished: bool, meta_at: i64, lines: &[Value], at: i64) {
            let mut meta = json!({"agentType": "general-purpose", "description": name, "model": "m"});
            if finished {
                meta["finished"] = json!(true);
            }
            self.put(&format!("projects/p/s1/subagents/agent-{id}.meta.json"), &meta.to_string(), meta_at);
            let text: String = lines.iter().map(|line| format!("{line}\n")).collect();
            self.put(&format!("projects/p/s1/subagents/agent-{id}.jsonl"), &text, at);
        }

        fn info(&self, state: State) -> Info {
            let located = Located {
                transcript: self.dir.path().join("projects/p/s1.jsonl"),
                process_id: None,
                session_id: "s1".into(),
                pid: Some(1),
                proc_start: Some(1),
                status: None,
                waiting_for: None,
                background: 0,
                name: "표 만들기".into(),
                cwd: "/home/me/work".into(),
                started: STARTED,
                status_since: 0,
            };
            Info { located, state, summary: "어느 쪽으로 할까요?".into(), plan: false, since: NOW }
        }

        fn look(&mut self, state: State) -> Value {
            let info = self.info(state);
            let sessions = self.kept.look(&self.dir.path().to_path_buf(), Path::new("/home/me"), vec![(None, info)], NOW);
            serde_json::to_value(&sessions[0]).unwrap()
        }
    }

    fn typed(at: i64, text: &str) -> Value {
        json!({"type": "user", "timestamp": time(at), "origin": {"kind": "human"}, "message": {"role": "user", "content": text}})
    }

    fn working(at: i64, says: &str) -> Value {
        json!({"type": "assistant", "isSidechain": true, "timestamp": time(at), "message": {"stop_reason": "tool_use", "content": [{"type": "tool_use", "id": "t", "name": "Bash", "input": {"description": says}}]}})
    }

    fn stopped(at: i64) -> Value {
        json!({"type": "user", "isSidechain": true, "timestamp": time(at), "message": {"content": [{"type": "text", "text": "[Request interrupted by user]"}]}})
    }

    fn titles(session: &Value) -> Vec<String> {
        session["steps"].as_array().unwrap().iter().map(|step| format!("{} {}", step["title"].as_str().unwrap(), step["status"].as_str().unwrap())).collect()
    }

    fn rows(session: &Value) -> Vec<String> {
        session["agents"]["shown"].as_array().unwrap().iter().map(|agent| format!("{} {}", agent["name"].as_str().unwrap(), agent["state"].as_str().unwrap())).collect()
    }

    #[test]
    fn a_session_without_any_file_is_shown_with_its_name() {
        let mut w = World::new();
        std::fs::remove_dir_all(w.dir.path().join("projects")).unwrap();
        std::fs::remove_dir_all(w.dir.path().join("tasks")).unwrap();
        let session = w.look(State::Done);
        assert_eq!((&session["name"], &session["folder"], &session["state"]), (&json!("표 만들기"), &json!("~/work"), &json!("done")));
        assert_eq!((&session["request"], &session["goal"], &session["pane"], &session["now"]), (&Value::Null, &Value::Null, &Value::Null, &Value::Null));
        assert_eq!(session["since"], NOW);
    }

    #[test]
    fn steps_come_in_their_order_and_bad_files_are_passed_over() {
        let mut w = World::new();
        w.talk(&[typed(NOW - 60, "표를 만들어줘")]);
        // 3 was deleted, 4 is half written, and the others are no tasks.
        w.task(10, "다섯", "pending", NOW - 50);
        w.task(2, "둘", "in_progress", NOW - 50);
        w.task(1, "하나", "completed", NOW - 50);
        w.task(5, "뜻 모를 상태", "deleted", NOW - 50);
        w.put("tasks/s1/4.json", "{\"id\":\"4\",\"subj", NOW - 50);
        w.put("tasks/s1/.lock", "", NOW - 50);
        std::os::unix::fs::symlink(w.dir.path().join("tasks/s1/1.json"), w.dir.path().join("tasks/s1/6.json")).unwrap();
        let session = w.look(State::Working);
        assert_eq!(titles(&session), ["하나 completed", "둘 in_progress", "다섯 pending"]);
        assert_eq!(session["goal"], "표를 만들어줘");
        w.task(2, "둘", "completed", NOW - 40);
        std::fs::remove_file(w.dir.path().join("tasks/s1/10.json")).unwrap();
        assert_eq!(titles(&w.look(State::Working)), ["하나 completed", "둘 completed"]);
    }

    #[test]
    fn a_finished_list_gives_way_to_a_newer_request() {
        let mut w = World::new();
        w.task(1, "하나", "completed", NOW - 100);
        w.talk(&[typed(NOW - 200, "표를 만들어줘")]);
        assert_eq!(titles(&w.look(State::Working)).len(), 1);
        w.talk(&[typed(NOW - 200, "표를 만들어줘"), typed(NOW - 50, "이제 그림도 부탁해요")]);
        let session = w.look(State::Working);
        assert!(titles(&session).is_empty());
        assert_eq!((&session["goal"], &session["request"]), (&Value::Null, &json!("이제 그림도 부탁해요")));
        // With something left to do the list stays, whatever is asked meanwhile.
        w.task(2, "둘", "pending", NOW - 100);
        assert_eq!(titles(&w.look(State::Working)).len(), 2);
    }

    #[test]
    fn only_a_session_at_work_does_something_and_only_one_that_waits_asks() {
        let mut w = World::new();
        w.talk(&[typed(NOW - 60, "해줘")]);
        assert_eq!(w.look(State::Working)["now"], json!({"kind": "thinking"}));
        assert_eq!(w.look(State::Working)["question"], "");
        for state in [State::Question, State::Permission] {
            assert_eq!(w.look(state)["question"], "어느 쪽으로 할까요?");
            assert_eq!(w.look(state)["now"], Value::Null);
        }
        assert_eq!(w.look(State::Done)["question"], "");
    }

    #[test]
    fn an_agent_is_at_work_until_something_says_it_is_not() {
        let mut w = World::new();
        let word = |at: i64, id: &str, summary: &str| json!({"type": "user", "timestamp": time(at), "origin": {"kind": "task-notification"}, "message": {"content": format!("<task-notification>\n<task-id>{id}</task-id>\n<status>completed</status>\n<summary>{summary}</summary>\n</task-notification>")}});
        w.talk(&[typed(NOW - 9000, "나눠서 해줘"), word(NOW - 5000, "a5", "Agent \"e\" is waiting on its own background work"), word(NOW - 100, "a2", "Agent \"b\" completed")]);
        w.agent("a1", "a", false, NOW - 9000, &[working(NOW - 20, "Read the log")], NOW - 20);
        w.agent("a2", "b", true, NOW - 100, &[working(NOW - 120, "x")], NOW - 100);
        // Stopped by hand: nothing is written in its meta.
        w.agent("a3", "c", false, NOW - 900, &[working(NOW - 500, "x"), stopped(NOW - 400)], NOW - 400);
        // Of the process before this one, which a restart ended.
        w.agent("a4", "d", false, STARTED - 500, &[working(STARTED - 100, "x")], STARTED - 100);
        w.agent("a5", "e", true, NOW - 5000, &[working(NOW - 5010, "x")], NOW - 5000);
        // Ended long ago, begun but nothing written yet, and names that are no agent's.
        w.agent("a6", "f", true, NOW - 4000, &[], NOW - 4000);
        w.agent("a7", "g", false, NOW - 3, &[], NOW - 3);
        std::fs::remove_file(w.dir.path().join("projects/p/s1/subagents/agent-a7.jsonl")).unwrap();
        w.put("projects/p/s1/subagents/agent-a b.meta.json", "{\"description\":\"bad\"}", NOW);
        w.put("projects/p/s1/subagents/agent-a8.meta.json", "{\"descri", NOW);
        w.put("projects/p/s1/subagents/calls.jsonl", "", NOW);
        let session = w.look(State::Working);
        assert_eq!(rows(&session), ["a running", "e running", "g running", "b ended", "c stopped"]);
        assert_eq!((&session["agents"]["total"], &session["agents"]["running"]), (&json!(5), &json!(3)));
        let shown = &session["agents"]["shown"];
        assert_eq!(shown[0]["now"], json!({"kind": "said", "text": "Read the log"}));
        assert_eq!(shown[1]["now"], json!({"kind": "waiting", "text": ""}));
        assert_eq!(shown[2]["now"], json!({"kind": "thinking"}));

        // Sent on again: the mark is taken out, and it is at work.
        w.agent("a2", "b", false, NOW - 5, &[working(NOW - 1, "again")], NOW - 1);
        assert_eq!(rows(&w.look(State::Working))[1], "b running");
        // Files that go away between two looks are no longer there.
        std::fs::remove_dir_all(w.dir.path().join("projects/p/s1")).unwrap();
        assert!(rows(&w.look(State::Working)).is_empty());
    }

    #[test]
    fn those_that_ended_are_eight_at_most_and_those_at_work_all() {
        let mut w = World::new();
        w.talk(&[typed(NOW - 9000, "나눠서 해줘")]);
        for n in 0..12 {
            w.agent(&format!("e{n}"), &format!("ended {n}"), true, NOW - 1000 - n, &[], NOW - 1000 - n);
        }
        let session = w.look(State::Working);
        assert_eq!(rows(&session).len(), MOST_AGENTS);
        assert_eq!(rows(&session)[0], "ended 0 ended", "the latest first");
        assert_eq!(session["agents"]["total"], 12);
        for n in 0..10 {
            w.agent(&format!("r{n}"), &format!("at work {n}"), false, NOW - 100, &[working(NOW - 5, "x")], NOW - 5);
        }
        let session = w.look(State::Working);
        assert_eq!(rows(&session).len(), 10);
        assert_eq!((&session["agents"]["total"], &session["agents"]["running"]), (&json!(22), &json!(10)));
    }

    #[test]
    fn what_ended_in_the_turn_that_goes_on_stays() {
        let mut w = World::new();
        let turn = NOW - 7000;
        w.agent("a1", "long ago", true, turn + 60, &[], turn + 60);
        w.talk(&[typed(turn, "해줘"), working(NOW - 5, "x")]);
        // `working` is a line of a subagent; this one is the session's own.
        let mut own = working(NOW - 5, "x");
        own["isSidechain"] = json!(false);
        w.talk(&[typed(turn, "해줘"), own]);
        assert_eq!(rows(&w.look(State::Working)), ["long ago ended"]);
        let over = json!({"type": "assistant", "timestamp": time(NOW - 4), "message": {"stop_reason": "end_turn", "content": [{"type": "text", "text": "끝"}]}});
        w.talk(&[typed(turn, "해줘"), over]);
        assert!(rows(&w.look(State::Done)).is_empty());
    }

    #[test]
    fn nothing_is_read_through_a_link_out_of_the_folder() {
        let mut w = World::new();
        let other = tempfile::tempdir().unwrap();
        std::fs::create_dir(other.path().join("subagents")).unwrap();
        std::fs::write(other.path().join("1.json"), "{\"subject\":\"비밀\",\"status\":\"pending\"}").unwrap();
        std::fs::write(other.path().join("subagents/agent-a1.meta.json"), "{\"description\":\"비밀\"}").unwrap();
        std::fs::write(other.path().join("talk"), format!("{}\n", typed(NOW - 5, "비밀"))).unwrap();
        for (name, to) in [("tasks/s1", other.path().to_path_buf()), ("projects/p/s1/subagents", other.path().join("subagents"))] {
            std::fs::remove_dir_all(w.dir.path().join(name)).unwrap();
            std::os::unix::fs::symlink(to, w.dir.path().join(name)).unwrap();
        }
        std::os::unix::fs::symlink(other.path().join("talk"), w.dir.path().join("projects/p/s1.jsonl")).unwrap();
        let session = w.look(State::Working);
        assert!(!session.to_string().contains("비밀"), "{session}");
    }

    #[test]
    fn a_session_without_a_name_has_a_title_all_the_same() {
        let mut w = World::new();
        for (cwd, title) in [("/home/me/work", "work"), ("/", "s1"), ("", "s1")] {
            let mut info = w.info(State::Done);
            info.located.name = String::new();
            info.located.cwd = cwd.into();
            let root = w.dir.path().to_path_buf();
            assert_eq!(w.kept.look(&root, Path::new("/home/me"), vec![(None, info)], NOW)[0].name, title);
        }
    }

    #[test]
    fn the_folder_itself_may_be_a_link() {
        let mut w = World::new();
        w.talk(&[typed(NOW - 60, "표를 만들어줘")]);
        w.task(1, "하나", "pending", NOW - 50);
        let other = tempfile::tempdir().unwrap();
        let link = other.path().join("claude");
        std::os::unix::fs::symlink(w.dir.path(), &link).unwrap();
        let mut info = w.info(State::Working);
        info.located.transcript = link.join("projects/p/s1.jsonl");
        let session = &w.kept.look(&link, Path::new("/"), vec![(None, info)], NOW)[0];
        assert_eq!((session.request.as_deref(), session.steps.len()), (Some("표를 만들어줘"), 1));
    }

    #[test]
    fn codex_alone_reads_the_plan_goal_and_children_incrementally() {
        use std::io::Write;
        let mut w = World::new();
        let dir = w.dir.path().to_path_buf();
        let path = dir.join("rollout-2026-12-20-test.jsonl");
        let mut pending = w.info(State::Working);
        pending.located.transcript = PathBuf::new();
        let empty = w.kept.look(&dir.join("missing-claude"), &dir, vec![(None, pending)], NOW);
        assert_eq!(empty[0].kind, "codex");
        assert!(w.kept.readings.is_empty());
        let look = |w: &mut World| {
            let mut info = w.info(State::Working);
            info.located.transcript = path.clone();
            let sessions = w.kept.look(&dir.join("missing-claude"), &dir, vec![(None, info)], NOW);
            serde_json::to_value(&sessions[0]).unwrap()
        };
        let record = |kind: &str, payload: Value| format!("{}\n",json!({"type":kind,"payload":payload,"timestamp":time(NOW-1)}));
        assert_eq!(look(&mut w)["kind"],"codex");
        let mut file = std::fs::File::create(&path).unwrap();
        let plan = json!({"plan":[{"step":"실험","status":"in_progress"}]});
        for line in [
            record("event_msg", json!({"type":"item_completed","item":{"type":"UserMessage","content":[{"type":"text","text":"해줘"}]}})),
            record("event_msg", json!({"type":"thread_goal_updated","goal":{"objective":"목표","status":"active"}})),
            record("response_item",json!({"type":"function_call","name":"update_plan","call_id":"a","arguments":plan.to_string()})),
            record("response_item",json!({"type":"function_call","name":"spawn_agent","call_id":"b","arguments":r#"{"task_name":"test"}"#})),
            record("response_item",json!({"type":"function_call_output","call_id":"b","output":r#"{"agent_id":"123"}"#})),
            record("response_item",json!({"type":"function_call","name":"exec_command","call_id":"c","arguments":r#"{"cmd":"pwd"}"#})),
        ] { file.write_all(line.as_bytes()).unwrap(); }
        let s = look(&mut w);
        assert_eq!(s["request"],"해줘");
        assert_eq!(s["goal"],"목표");
        assert_eq!(s["steps"][0]["title"],"실험");
        assert_eq!(s["steps"][0]["status"],"in_progress");
        assert_eq!(s["agents"]["running"],1);
        assert_eq!(s["now"]["target"],"pwd");
        file.write_all(&vec![b'x';700_000]).unwrap();
        writeln!(file).unwrap();
        let done = record("event_msg",json!({"type":"item_completed","item":{"type":"SubAgentActivity","kind":"completed","agent_thread_id":"123"}}));
        file.write_all(done.trim_end().as_bytes()).unwrap();
        assert_eq!(look(&mut w)["agents"]["running"],1);
        writeln!(file).unwrap();
        let after = look(&mut w);
        assert_eq!(after["agents"]["running"],0);
        assert_eq!(after["agents"]["shown"][0]["name"],"test");
        assert_eq!(after["request"],"해줘");
        w.kept.look(&dir,&dir,vec![],NOW);
        assert!(w.kept.readings.is_empty());
    }

    #[test]
    fn nothing_is_kept_of_a_session_that_is_gone() {
        let mut w = World::new();
        w.task(1, "하나", "pending", NOW);
        w.talk(&[typed(NOW - 5, "해줘")]);
        w.agent("a1", "a", false, NOW, &[working(NOW, "x")], NOW);
        w.look(State::Working);
        assert_eq!((w.kept.readings.len(), w.kept.tasks.known.len(), w.kept.metas.known.len()), (2, 1, 1));
        let root = w.dir.path().to_path_buf();
        w.kept.look(&root, Path::new("/"), Vec::new(), NOW);
        assert_eq!((w.kept.readings.len(), w.kept.tasks.known.len(), w.kept.metas.known.len()), (0, 0, 0));
    }
}
