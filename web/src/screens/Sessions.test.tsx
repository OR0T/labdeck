import { render, screen } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";
import { expect, test } from "vitest";
import type { Agent, Pane, Session, TmuxWindow } from "../api";
import { SessionRow, waitingAgent } from "./Sessions";

const pane = (id: string, state: Agent["state"], active = false): Pane => ({
  id, active, index: 0, command: "codex", path: "/", width: 80, height: 24, left: 0, top: 0, dead: false,
  agent: { kind: "codex", state, summary: `summary ${id}`, since: 0, background: 0 },
});
const win = (id: string, active: boolean, ...panes: Pane[]): TmuxWindow => ({
  id, active, panes, name: id, index: 0, activity: 0, width: 80, height: 24, zoomed: false,
});
const session: Session = { id: "$0", name: "two words", activity: 0, windows: [win("@1", true, pane("%1", "working", true))] };

test("a waiting row links to the very question it shows, even outside the active window and pane", () => {
  const other = win("@2", false, pane("%2", "done", true), pane("%3", "question"), pane("%4", "permission"));
  const waiting = { ...session, windows: [...session.windows, other] };
  render(<MemoryRouter><SessionRow session={waiting} /></MemoryRouter>);
  expect(waitingAgent(waiting)).toBe(other.panes[1].agent);
  expect(screen.getByRole("link")).toHaveTextContent("summary %3");
  expect(screen.getByRole("link")).toHaveAttribute("href", "/s/two%20words?w=%402&p=%253");
});

test("without a waiting agent the remembered pane still wins", () => {
  render(<MemoryRouter><SessionRow session={session} /></MemoryRouter>);
  expect(screen.getByRole("link")).toHaveTextContent("summary %1");
  expect(screen.getByRole("link")).toHaveAttribute("href", "/s/two%20words");
});
