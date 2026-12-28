//! A bounded projection of one Codex thread. Never search other rollouts by working
//! directory: only explicit child references in this thread are evidence of delegation.
use super::*;
use crate::claude::reading::Said;
use crate::claude::transcript::rollout::{arguments, message, record};
use crate::usage::iso;
use serde_json::Value;

#[derive(Debug, Default)]
pub(in crate::claude) struct Rollout {
    pub(super) steps: Vec<Step>,
    pub(super) changed: i64,
    children: HashMap<String, Agent>,
    calls: HashMap<String, (String, String)>,
    active: String,
}

fn short(s: &str) -> String {
    s.trim().chars().take(200).collect()
}

impl Rollout {
    pub(super) fn agents(&self, started: i64, now: i64) -> Agents {
        let found =
            self.children.values().filter(|a| if a.state == Going::Running { a.changed >= started } else { a.changed >= now - ENDED_FOR });
        Kept::shown(found.cloned().collect())
    }

    fn child(&mut self, id: &str, name: &str, state: Going, at: i64) {
        if !safe_id(id) {
            return;
        }
        if self.children.len() >= 64 && !self.children.contains_key(id) {
            let Some(old) = self.children.values().min_by_key(|a| (a.state == Going::Running, a.changed)) else { return };
            self.children.remove(&old.id.clone());
        }
        let name = if !name.is_empty() { short(name) } else { self.children.get(id).map_or_else(|| id.to_string(), |a| a.name.clone()) };
        let now = (state == Going::Running).then_some(Now::Thinking);
        self.children.insert(id.into(), Agent { id: id.into(), name, state, now, changed: at });
    }

    fn update(&mut self, statuses: &Value, at: i64) {
        for (id, status) in statuses.as_object().into_iter().flatten().take(64) {
            let state = match status.as_str().or_else(|| status.as_object()?.keys().next().map(String::as_str)) {
                Some("completed" | "Completed") => Going::Ended,
                Some("errored" | "interrupted" | "shutdown" | "not_found" | "Errored" | "Interrupted") => Going::Stopped,
                Some("running" | "pending_init" | "Running") => Going::Running,
                _ => continue,
            };
            self.child(id, "", state, at);
        }
    }

    fn plan(&mut self, r: &mut Reading, plan: &Value, at: i64) {
        let Some(plan) = plan.as_array() else { return };
        self.steps = plan
            .iter()
            .take(MOST_TASKS)
            .filter_map(|row| {
                Some(Step {
                    title: short(row["step"].as_str()?),
                    status: match row["status"].as_str()? {
                        "pending" => Progress::Pending,
                        "in_progress" => Progress::InProgress,
                        "completed" => Progress::Completed,
                        _ => return None,
                    },
                })
            })
            .collect();
        self.changed = at;
        r.planned = r.request.clone();
    }

    pub(in crate::claude) fn take(&mut self, r: &mut Reading, line: &[u8]) {
        let Some((ts, p)) = record(line) else { return };
        let at = iso(&ts).unwrap_or(r.last);
        let field = |key: &str| p[key].as_str().unwrap_or_default();
        match field("type") {
            "task_started" | "turn_started" => {
                self.calls.clear();
                r.turn = at;
                r.ended = false;
                r.tool = None;
            }
            "user_message" | "UserMessage" => {
                if let Some(text) = message(&p) {
                    r.request = Some(Said { text: short(&text), at });
                }
            }
            "agent_message" | "AgentMessage" => {
                r.tool = None;
                r.ended = field("phase") == "final_answer";
            }
            "task_complete" | "turn_complete" | "turn_aborted" => {
                r.ended = true;
                r.tool = None;
                self.calls.clear();
            }
            "thread_goal_updated" => {
                r.goal = p["goal"]["objective"].as_str().filter(|_| p["goal"]["status"] != "complete").map(short);
            }
            "plan_update" => self.plan(r, &p["plan"], at),
            "function_call" | "custom_tool_call" => {
                let args = arguments(&p);
                let name = field("name");
                let id = field("call_id");
                let target =
                    ["cmd", "path", "command", "task_name", "explanation"].iter().find_map(|key| args[*key].as_str()).unwrap_or_default();
                self.active = short(id);
                r.tool = Some(Now::Tool { name: short(name), target: short(target) });
                if name == "update_plan" {
                    self.plan(r, &args["plan"], at);
                }
                if matches!(name, "spawn_agent" | "wait" | "wait_agent" | "close_agent" | "send_input" | "resume_agent" | "followup_task")
                    && self.calls.len() < 64
                    && id.len() <= 200
                {
                    let arg = ["task_name", "id", "target", "message", "agent_type"]
                        .iter()
                        .find_map(|key| args[*key].as_str())
                        .unwrap_or_default();
                    self.calls.insert(id.into(), (name.into(), short(arg)));
                }
            }
            "function_call_output" | "custom_tool_call_output" => {
                let id = field("call_id");
                if id == self.active {
                    r.tool = None;
                }
                if let Some((name, arg)) = self.calls.remove(id) {
                    if let Ok(out) = serde_json::from_str::<Value>(field("output")) {
                        match name.as_str() {
                            "spawn_agent" => {
                                if let Some(id) = out["agent_id"].as_str() {
                                    self.child(id, out["nickname"].as_str().unwrap_or(&arg), Going::Running, at);
                                }
                            }
                            "wait" | "wait_agent" => self.update(&out["status"], at),
                            "close_agent" => self.child(&arg, "", Going::Stopped, at),
                            _ => self.child(&arg, "", Going::Running, at),
                        }
                    }
                }
            }
            "sub_agent_activity" | "SubAgentActivity" => {
                let state = match field("kind") {
                    "started" | "interacted" => Going::Running,
                    "completed" => Going::Ended,
                    "interrupted" => Going::Stopped,
                    _ => return,
                };
                self.child(field("agent_thread_id"), field("agent_path"), state, at);
            }
            "collab_agent_spawn_end" => self.child(field("new_thread_id"), field("new_agent_nickname"), Going::Running, at),
            "collab_waiting_end" => self.update(&p["statuses"], at),
            "CollabAgentToolCall" => self.update(&p["agents_states"], at),
            _ => return,
        }
        r.last = at;
    }
}
