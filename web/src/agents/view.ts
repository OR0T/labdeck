// What the agents screen makes of the sessions the server lists.
import type { Agent, AgentKind } from "../api";

/** The overview and tmux refresh independently. Even the same pane can be on a new conversation. */
export function sameSession(session: AgentSession, agent: Pick<Agent, "kind" | "session_id">): boolean {
  if ((session.kind ?? "claude") !== agent.kind) return false;
  // Only pre-Codex snapshots lacked session IDs.
  if (agent.session_id === undefined) return session.kind === undefined && agent.kind === "claude";
  return session.id === agent.session_id;
}

export interface Step {
  title: string;
  status: "pending" | "in_progress" | "completed";
}
export type Now = { kind: "said"; text: string } | { kind: "tool"; name: string; target: string } | { kind: "thinking" } | { kind: "waiting"; text: string };
export interface Subagent {
  id: string;
  name: string;
  state: "running" | "ended" | "stopped";
  now: Now | null;
}
export interface AgentSession {
  kind?: AgentKind;
  id: string;
  name: string;
  folder: string;
  state: "question" | "permission" | "done" | "working";
  /** None for a session outside tmux, which cannot be opened here. */
  pane: string | null;
  /** Since when it waits or rests, in seconds since the epoch. */
  since: number;
  /** When its owner last asked something. */
  asked: number;
  goal: string | null;
  request: string | null;
  steps: Step[];
  now: Now | null;
  question: string;
  plan: boolean;
  agents: { shown: Subagent[]; total: number; running: number };
}

export type Group = "waiting" | "working" | "resting";
export const GROUPS: Group[] = ["waiting", "working", "resting"];

export const groupOf = ({ state }: AgentSession): Group => (state === "working" ? "working" : state === "done" ? "resting" : "waiting");

/** Those that wait for an answer first, then those at work, then those at rest; the latest first.
 *  Everything at work goes on this very moment, so there it is the latest asked for, and a card
 *  does not jump whenever its session does something. */
export function ordered(sessions: AgentSession[]): AgentSession[] {
  const at = (session: AgentSession) => (groupOf(session) === "working" ? session.asked : session.since);
  return [...sessions].sort((a, b) => GROUPS.indexOf(groupOf(a)) - GROUPS.indexOf(groupOf(b)) || at(b) - at(a) || a.id.localeCompare(b.id));
}

/** The most steps shown whole, and how many of a longer list. */
const MOST = 6;
const SOME = 5;

/** The steps round the one in progress, and how many are left out before and after them. */
export function around(steps: Step[]): { before: number; shown: Step[]; after: number } {
  if (steps.length <= MOST) return { before: 0, shown: steps, after: 0 };
  const at = (status: Step["status"]) => steps.findIndex((step) => step.status === status);
  const current = [at("in_progress"), at("pending"), steps.length - 1].find((index) => index >= 0) ?? 0;
  const before = Math.min(Math.max(current - 2, 0), steps.length - SOME);
  return { before, shown: steps.slice(before, before + SOME), after: steps.length - before - SOME };
}
