import { describe, expect, it } from "vitest";
import type { Pane, Session, TmuxWindow } from "../api";
import { agentPlaces, isWaiting, pick, sessionPath, showsWhole } from "./select";

const pane = (id: string, active = false, agent: Pane["agent"] = null): Pane => ({
  id, index: 0, command: "sh", path: "/", width: 80, height: 24, left: 0, top: 0, active, dead: false, agent,
});
const win = (id: string, active: boolean, panes: Pane[]): TmuxWindow => ({ id, index: 0, name: id, active, activity: 0, width: 80, height: 24, zoomed: false, panes });
const session: Session = {
  id: "$0",
  name: "main",
  activity: 0,
  windows: [win("@1", false, [pane("%1", true)]), win("@2", true, [pane("%2"), pane("%3", true)])],
};

describe("pick", () => {
  it("falls back to what tmux has in front", () => {
    const got = pick(session, {}, {})!;
    expect([got.window.id, got.pane.id]).toEqual(["@2", "%3"]);
  });
  it("prefers the address over what was remembered", () => {
    const got = pick(session, { window: "@1" }, { window: "@2", pane: "%2" })!;
    expect([got.window.id, got.pane.id]).toEqual(["@1", "%1"]);
  });
  it("uses what was remembered when the address says nothing", () => {
    const got = pick(session, {}, { window: "@2", pane: "%2" })!;
    expect([got.window.id, got.pane.id]).toEqual(["@2", "%2"]);
  });
  it("finds the window from a pane alone", () => {
    const got = pick(session, { pane: "%2" }, {})!;
    expect([got.window.id, got.pane.id]).toEqual(["@2", "%2"]);
  });
  it("ignores a window or pane that no longer exists", () => {
    const got = pick(session, { window: "@9", pane: "%9" }, { window: "@8" })!;
    expect([got.window.id, got.pane.id]).toEqual(["@2", "%3"]);
  });
  it("ignores a pane that belongs to another window", () => {
    const got = pick(session, { window: "@1", pane: "%3" }, {})!;
    expect([got.window.id, got.pane.id]).toEqual(["@1", "%1"]);
  });
  it("has nothing to show for a session without windows", () => {
    expect(pick({ ...session, windows: [] }, {}, {})).toBeNull();
  });
});

describe("helpers", () => {
  it("counts questions and permission requests as waiting", () => {
    const agent = (state: "question" | "permission" | "done" | "working") => ({ kind: "claude" as const, state, summary: "", since: 0, background: 0 });
    expect(isWaiting(agent("question"))).toBe(true);
    expect(isWaiting(agent("permission"))).toBe(true);
    expect(isWaiting(agent("working"))).toBe(false);
    expect(isWaiting(agent("done"))).toBe(false);
    expect(isWaiting(null)).toBe(false);
  });
  it("lists panes with agents and where they are", () => {
    const agent = { kind: "claude" as const, state: "done" as const, summary: "", since: 0, background: 0 };
    const withAgent: Session = { ...session, windows: [win("@1", true, [pane("%1"), pane("%2", true, agent)])] };
    expect(agentPlaces([session, withAgent]).map((p) => p.pane.id)).toEqual(["%2"]);
  });
  it("escapes names and ids in a session address", () => {
    expect(sessionPath("a b/c")).toBe("/s/a%20b%2Fc");
    expect(sessionPath("main", "@1", "%2")).toBe("/s/main?w=%401&p=%252");
  });
});

describe("showsWhole", () => {
  const split = win("@1", true, [pane("%1", true), pane("%2")]);
  it("shows a split window whole on a wide screen until one pane is asked for", () => {
    expect(showsWhole(split, {}, {}, true)).toBe(true);
    expect(showsWhole(split, { pane: "%2" }, {}, true)).toBe(false);
    expect(showsWhole(split, { view: "term" }, {}, true)).toBe(false);
  });
  it("keeps to one pane on a narrow screen unless asked", () => {
    expect(showsWhole(split, {}, {}, false)).toBe(false);
    expect(showsWhole(split, { view: "whole" }, {}, false)).toBe(true);
  });
  it("remembers that one pane was chosen last time", () => {
    expect(showsWhole(split, {}, { whole: false }, true)).toBe(false);
    expect(showsWhole(split, { view: "whole" }, { whole: false }, true)).toBe(true);
    expect(showsWhole(split, {}, { whole: true }, false)).toBe(true);
  });
  it("has nothing to show whole for a single pane", () => {
    expect(showsWhole(win("@2", true, [pane("%3", true)]), { view: "whole" }, {}, true)).toBe(false);
  });
});
