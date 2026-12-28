import { describe, expect, it } from "vitest";
import type { AgentState, Snapshot } from "../api";
import { newlyWaiting, waitingCount } from "./waiting";

function snap(states: Record<string, AgentState | null>): Snapshot {
  const panes = Object.entries(states).map(([id, state], index) => ({
    id, index, command: "claude", path: "/w", width: 80, height: 24, left: 0, top: 0, active: index === 0, dead: false,
    agent: state ? { kind: "claude" as const, state, summary: `summary of ${id}`, since: 1, background: 0 } : null,
  }));
  return { sessions: [{ id: "$0", name: "main", activity: 1, windows: [{ id: "@0", index: 0, name: "w", active: true, activity: 1, width: 80, height: 24, zoomed: false, panes }] }] };
}

describe("newlyWaiting", () => {
  it("reports panes that began to wait since the last listing", () => {
    const found = newlyWaiting(snap({ "%1": "working", "%2": "done", "%3": null }), snap({ "%1": "question", "%2": "permission", "%3": null }));
    expect(found.map((w) => w.pane.id)).toEqual(["%1", "%2"]);
    expect(found[0].session.name).toBe("main");
    expect(found[0].agent.summary).toBe("summary of %1");
  });
  it("says nothing about panes that were already waiting, or stopped", () => {
    expect(newlyWaiting(snap({ "%1": "question" }), snap({ "%1": "question" }))).toEqual([]);
    expect(newlyWaiting(snap({ "%1": "question" }), snap({ "%1": "permission" }))).toEqual([]);
    expect(newlyWaiting(snap({ "%1": "question" }), snap({ "%1": "working" }))).toEqual([]);
  });
  it("says nothing on the first listing, when everything is new", () => {
    expect(newlyWaiting(null, snap({ "%1": "question" }))).toEqual([]);
  });
  it("notifies when another provider asks in a pane that was already waiting", () => {
    const before = snap({ "%1": "permission" });
    const after = snap({ "%1": "permission" });
    after.sessions[0].windows[0].panes[0].agent!.kind = "codex";
    expect(newlyWaiting(before, after).map((p) => p.agent.kind)).toEqual(["codex"]);
  });
  it("reports a pane that appears already waiting", () => {
    expect(newlyWaiting(snap({}), snap({ "%1": "question" })).map((w) => w.pane.id)).toEqual(["%1"]);
  });
});

describe("waitingCount", () => {
  it("counts the panes waiting for an answer", () => {
    expect(waitingCount(snap({ "%1": "question", "%2": "permission", "%3": "done", "%4": null }))).toBe(2);
    expect(waitingCount(null)).toBe(0);
  });
});
