import { act, render, screen } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";
import { expect, test, vi } from "vitest";
import type { AgentState, Snapshot } from "../api";
import { Notices } from "./Notices";

let snapshot: Snapshot;
vi.mock("../events-context", () => ({ useEvents: () => ({ snapshot, connected: true }) }));

const pane = (id: string, state: AgentState) => ({
  id, index: 0, command: "claude", path: "/w", width: 80, height: 24, left: 0, top: 0, active: true, dead: false,
  agent: { kind: "claude" as const, state, summary: "s", since: 1, background: 0 },
});
const listing = (state: AgentState): Snapshot => ({
  sessions: ["one", "two"].map((name, n) => ({
    id: `$${n}`, name, activity: 1,
    windows: [{ id: `@${n}`, index: 0, name: "w", active: true, activity: 1, width: 80, height: 24, zoomed: false, panes: [pane(`%${n}`, state)] }],
  })),
});
const page = () => (
  <MemoryRouter>
    <Notices />
  </MemoryRouter>
);

test("two agents that start waiting at the same moment are both told of", async () => {
  snapshot = listing("working");
  const { rerender } = render(page());
  snapshot = listing("question");
  await act(async () => rerender(page()));
  expect(screen.getAllByTestId("notice").map((notice) => notice.textContent)).toEqual([expect.stringContaining("one"), expect.stringContaining("two")]);
});
