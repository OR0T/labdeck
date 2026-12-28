import type { Pane, Snapshot, TmuxWindow } from "../api";
import { strings } from "../strings";
import type { Workspace } from "./types";

const t = strings.programs;

const agentNames: Record<string, string> = { ...strings.agentName, agy: "Antigravity" };
export const agentName = (kind: string) => agentNames[kind] ?? kind;

export type Tab = "terminal" | "tool" | "agent";

/** The terminal and the programs stand beside each other from this width of the screen's own frame. */
export const WIDE_PX = 900;
export const LEFT_MIN = 320;
export const TOOL_MIN = 420;
export const DIVIDER_PX = 9;

/** How wide the left column is, both sides keeping room to work in. */
export function leftWidth(ratio: number, width: number): number {
  const room = width - DIVIDER_PX;
  return Math.round(Math.max(LEFT_MIN, Math.min(ratio * room, room - TOOL_MIN)));
}

/** Where tmux has the terminal or the agent now. */
export function placeIn(snapshot: Snapshot | null, place: Workspace["terminal"] | Workspace["agent"]): { window: TmuxWindow; pane: Pane } | null {
  if (!place) return null;
  for (const session of snapshot?.sessions ?? []) {
    if (session.id !== place.session) continue;
    const window = session.windows.find((window) => window.id === place.window);
    // A split window may outlive an agent. Never inherit another pane's chat or alerts.
    const exact = window?.panes.find((pane) => pane.id === place.pane);
    if ("kind" in place && (!exact || (exact.agent && exact.agent.kind !== place.kind))) return null;
    const pane = exact ?? window?.panes[0];
    if (window && pane) return { window, pane };
  }
  return null;
}

/** What each part shows, short: when it differs from what was last seen, the part has something new. */
export function contents(workspace: Workspace, snapshot: Snapshot | null): Record<Tab, string> {
  const agent = placeIn(snapshot, workspace.agent);
  return {
    terminal: workspace.terminal ? `${placeIn(snapshot, workspace.terminal)?.window.activity ?? ""}` : "closed",
    tool: workspace.windows.map((window) => window.wid).sort((a, b) => a - b).join(" "),
    // Prefer a known agent state. Terminal-only providers expose just activity.
    agent: workspace.agent ? `${workspace.agent.alive} ${agent?.pane.agent?.state ?? agent?.window.activity ?? ""}` : "none",
  };
}

/** What was last seen of each part, and which hidden ones changed since. */
export function marked(seen: Partial<Record<Tab, string>>, now: Record<Tab, string>, shown: Record<Tab, boolean>) {
  const next = { ...seen };
  const dots = { terminal: false, tool: false, agent: false };
  for (const tab of ["terminal", "tool", "agent"] as const) {
    if (shown[tab] || next[tab] === undefined) next[tab] = now[tab];
    else dots[tab] = next[tab] !== now[tab];
  }
  return { seen: next, dots };
}

/** What the agent does with the programs, in words. */
export function doing({ paused, state, what }: Workspace["control"]): string {
  if (paused) return t.paused;
  return state === "acting" ? t.acting(what) : state === "waiting" ? t.waiting : t.idle;
}

/** The agent and how it is, for the list. */
export function agentState(workspace: Workspace, snapshot: Snapshot | null): string {
  const { agent, control } = workspace;
  if (!agent) return "";
  const state = placeIn(snapshot, agent)?.pane.agent?.state;
  const how = !agent.alive ? t.agentOver : control.paused ? t.agentPaused : state ? strings.state[state] : t.agentRunning;
  return `${agentName(agent.kind)} · ${how}`;
}

/** The names of the programs that have windows open, each once. */
export const openTitles = (windows: Workspace["windows"]) => [...new Set(windows.map((window) => window.title || window.class_name).filter(Boolean))];

const LONGEST_WAIT_MS = 10_000;
/** How long to wait before connecting again, after this many connections in a row that did not hold. */
export const retryIn = (failures: number) => Math.min(LONGEST_WAIT_MS, 500 * 2 ** failures);

export const workspacePath = ({ id, name }: { id: string; name: string }) => `/programs/w/${id}?name=${encodeURIComponent(name)}`;
