import { describe, expect, it } from "vitest";
import { strings } from "../strings";
import { around, groupOf, ordered, sameSession, type AgentSession, type Step } from "./view";

const session = (id: string, state: AgentSession["state"], since: number, asked = 0): AgentSession => ({
  id, name: id, folder: "~", state, pane: null, since, asked, goal: null, request: null, steps: [], now: null, question: "", plan: false, agents: { shown: [], total: 0, running: 0 },
});

it("links a live pane only to its current provider and conversation", () => {
  const old = session("s1", "working", 3);
  const current = { ...old, kind: "codex" as const };
  expect(sameSession(current, { kind: "codex", session_id: "s1" })).toBe(true);
  expect(sameSession(current, { kind: "codex", session_id: "s2" })).toBe(false);
  expect(sameSession(current, { kind: "claude", session_id: "s1" })).toBe(false);
  expect(sameSession(current, { kind: "codex" })).toBe(false);
  expect(sameSession(old, { kind: "claude" })).toBe(true);
});

describe("ordered", () => {
  it("puts those that wait first and those at rest last, the latest first in each", () => {
    const list = [session("rest-old", "done", 10), session("work-old", "working", 900, 5), session("ask-old", "question", 20), session("rest", "done", 30), session("ask", "permission", 40), session("work", "working", 100, 6)];
    expect(ordered(list).map((one) => one.id)).toEqual(["ask", "ask-old", "work", "work-old", "rest", "rest-old"]);
    expect(list.map(groupOf)).toEqual(["resting", "working", "waiting", "resting", "waiting", "working"]);
  });
});

describe("around", () => {
  const list = (done: number, running: number, left: number): Step[] => [
    ...Array.from({ length: done }, (_, n): Step => ({ title: `d${n}`, status: "completed" })),
    ...Array.from({ length: running }, (_, n): Step => ({ title: `r${n}`, status: "in_progress" })),
    ...Array.from({ length: left }, (_, n): Step => ({ title: `l${n}`, status: "pending" })),
  ];
  const seen = (steps: Step[]) => {
    const { before, shown, after } = around(steps);
    return [before, shown.map((step) => step.title).join(" "), after];
  };
  it("shows six or fewer whole", () => {
    expect(seen(list(2, 1, 3))).toEqual([0, "d0 d1 r0 l0 l1 l2", 0]);
    expect(seen([])).toEqual([0, "", 0]);
  });
  it("shows a longer list round the step in progress", () => {
    expect(seen(list(5, 1, 6))).toEqual([3, "d3 d4 r0 l0 l1", 4]);
    expect(seen(list(0, 1, 8))).toEqual([0, "r0 l0 l1 l2 l3", 4]);
    expect(seen(list(8, 1, 0))).toEqual([4, "d4 d5 d6 d7 r0", 0]);
  });
  it("goes by the next step when none is in progress, and by the last when all are done", () => {
    expect(seen(list(4, 0, 4))).toEqual([2, "d2 d3 l0 l1 l2", 1]);
    expect(seen(list(7, 0, 0))).toEqual([2, "d2 d3 d4 d5 d6", 0]);
  });
});

describe("the words", () => {
  const t = strings.agents;
  it("say in Korean what a tool does", () => {
    expect(t.tool("Read", "a.png")).toBe("a.png 읽는 중");
    expect(t.tool("Edit", "b.rs")).toBe("b.rs 고치는 중");
    expect(t.tool("Bash", "")).toBe("명령 실행 중");
    expect(t.tool("mcp__lab-notes__find", "")).toBe("lab-notes 쓰는 중");
    expect(t.tool("SomethingNew", "")).toBe("SomethingNew 쓰는 중");
    expect(t.tool("constructor", "")).toBe("constructor 쓰는 중");
  });
  it("say how long it has waited", () => {
    expect(t.waited(30)).toBe("방금 물음");
    expect(t.waited(6 * 60 + 5)).toBe("6분째 기다림");
    expect(t.waited(3 * 3600)).toBe("3시간째 기다림");
    expect(t.waited(50 * 3600)).toBe("2일째 기다림");
  });
});
