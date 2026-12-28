import { describe, expect, it } from "vitest";
import type { Snapshot } from "../api";
import { agentState, contents, DIVIDER_PX, doing, leftWidth, LEFT_MIN, marked, openTitles, retryIn, TOOL_MIN, WIDE_PX } from "./state";
import type { Workspace } from "./types";

const workspace: Workspace = {
  id: "0a1b2c3d",
  name: "작업 1",
  created_at: 0,
  folder: "/home/me",
  terminal: { session: "$1", window: "@1", pane: "%1" },
  agent: { session: "$1", window: "@2", pane: "%2", kind: "claude", alive: true },
  display: { state: "on", number: 300, why: null },
  windows: [{ wid: 4, title: "a", class_name: "x", pid: 1, pane: "%1" }],
  memory_bytes: 0,
  control: { paused: false, state: "idle", what: null, at: null, used: null },
};
const listing = (activity: number, state: "working" | "question") =>
  ({
    sessions: [
      {
        id: "$1",
        windows: [
          { id: "@1", activity, panes: [{ id: "%1", agent: null }] },
          { id: "@2", activity, panes: [{ id: "%2", agent: { kind: "claude", state } }] },
        ],
      },
    ],
  }) as unknown as Snapshot;

describe("a workspace's screen", () => {
  it("does not inherit the waiting state of a different pane, session or AI", () => {
    for (const change of [{ pane: "%9" }, { session: "$9" }, { kind: "codex" }]) {
      const another = { ...workspace, agent: { ...workspace.agent!, ...change } };
      expect(agentState(another, listing(1, "question"))).toContain("실행 중");
      expect(contents(another, listing(1, "question")).agent).not.toContain("question");
    }
  });

  it("leaves both sides room to work in, also at the narrowest it is shown side by side", () => {
    expect(leftWidth(0.5, 1609)).toBe(800);
    expect(leftWidth(0, 1609)).toBe(LEFT_MIN);
    expect(leftWidth(1, 1609)).toBe(1600 - TOOL_MIN);
    expect(leftWidth(1, WIDE_PX)).toBe(WIDE_PX - DIVIDER_PX - TOOL_MIN);
  });

  it("marks a hidden part whose content changed, until it is seen", () => {
    const shown = { terminal: true, tool: false, agent: false };
    const first = marked({}, contents(workspace, listing(1, "working")), shown);
    expect(first.dots).toEqual({ terminal: false, tool: false, agent: false });

    const more = { ...workspace, windows: [...workspace.windows, { ...workspace.windows[0], wid: 9 }] };
    const second = marked(first.seen, contents(more, listing(2, "question")), shown);
    expect(second.dots).toEqual({ terminal: false, tool: true, agent: true });
    const third = marked(second.seen, contents(more, listing(3, "question")), { terminal: false, tool: true, agent: false });
    expect(third.dots).toEqual({ terminal: true, tool: false, agent: true });

    // The same windows under other titles, or in another order, are nothing new.
    const same = { ...more, windows: [...more.windows].reverse().map((window) => ({ ...window, title: "saved" })) };
    expect(marked(third.seen, contents(same, listing(3, "question")), shown).dots.tool).toBe(false);
  });

  it("says what the agent does, and that it is stopped above all", () => {
    const control = workspace.control;
    expect(doing({ ...control, state: "acting", what: "클릭 (412, 300)" })).toBe("에이전트가 조작 중: 클릭 (412, 300)");
    expect(doing({ ...control, state: "waiting" })).toContain("기다립니다");
    expect(doing({ ...control, state: "acting", paused: true })).toContain("멈췄습니다");
    expect(agentState(workspace, listing(1, "question"))).toBe("Claude · 답을 기다림");
    expect(agentState({ ...workspace, agent: { ...workspace.agent!, alive: false } }, null)).toBe("Claude · 끝남");
  });

  it("names each open program once, and waits longer after each connection that did not hold", () => {
    const window = workspace.windows[0];
    expect(openTitles([window, { ...window, wid: 5 }, { ...window, wid: 6, title: "", class_name: "gvim" }])).toEqual(["a", "gvim"]);
    expect([0, 1, 2, 9].map(retryIn)).toEqual([500, 1000, 2000, 10_000]);
  });
});
