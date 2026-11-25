import type { Agent, Pane, Session, TmuxWindow } from "../api";

export interface Choice {
  window: TmuxWindow;
  pane: Pane;
}

export interface Wanted {
  window?: string | null;
  pane?: string | null;
  /** Remembered: whether a split window was last shown whole. */
  whole?: boolean;
}

/**
 * Whether a split window is shown as tmux lays it out, every pane at once. That is what a
 * wide screen starts with; a narrow one starts with one pane. Asking for a pane, or for
 * the whole, wins, and the last choice is remembered.
 */
export function showsWhole(window: TmuxWindow, asked: { pane?: string | null; view?: string | null }, remembered: Wanted, wide: boolean): boolean {
  if (window.panes.length < 2) return false;
  if (asked.view === "whole") return true;
  if (asked.pane || asked.view) return false;
  return remembered.whole ?? wide;
}

/**
 * Which window and pane to show. What the address asks for wins, then what was
 * shown last time, then whatever tmux itself has in front.
 */
export function pick(session: Session, asked: Wanted, remembered: Wanted): Choice | null {
  if (session.windows.length === 0) return null;
  const byPane = (id?: string | null) => (id ? session.windows.find((w) => w.panes.some((p) => p.id === id)) : undefined);
  const byId = (id?: string | null) => (id ? session.windows.find((w) => w.id === id) : undefined);
  const window =
    byId(asked.window) ??
    byPane(asked.pane) ??
    byId(remembered.window) ??
    byPane(remembered.pane) ??
    session.windows.find((w) => w.active) ??
    session.windows[0];
  const inWindow = (id?: string | null) => (id ? window.panes.find((p) => p.id === id) : undefined);
  const pane = inWindow(asked.pane) ?? inWindow(remembered.pane) ?? window.panes.find((p) => p.active) ?? window.panes[0];
  return pane ? { window, pane } : null;
}

export const isWaiting = (agent: Agent | null) => agent?.state === "question" || agent?.state === "permission";

export interface AgentPlace {
  session: Session;
  window: TmuxWindow;
  pane: Pane;
  agent: Agent;
}

/** Every pane that has an agent in it, with where it lives. */
export function agentPlaces(sessions: Session[]): AgentPlace[] {
  const places: AgentPlace[] = [];
  for (const session of sessions)
    for (const window of session.windows)
      for (const pane of window.panes) if (pane.agent) places.push({ session, window, pane, agent: pane.agent });
  return places;
}

export function sessionPath(name: string, window?: string, pane?: string): string {
  const query = new URLSearchParams();
  if (window) query.set("w", window);
  if (pane) query.set("p", pane);
  const text = query.toString();
  return `/s/${encodeURIComponent(name)}${text ? `?${text}` : ""}`;
}
