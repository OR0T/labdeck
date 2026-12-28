import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { api } from "../api";
import type { ProgramsOverview } from "./types";
import WorkspaceView from "./WorkspaceView";

vi.mock("../events-context", () => {
  const client = { onPrograms: () => () => undefined };
  return { useEvents: () => ({ snapshot: { sessions: [] }, connected: true }), useEventsClient: () => client };
});
vi.mock("../session/Terminal", () => ({ default: () => null }));

const overview = {
  xpra: { available: true, install_hint: null },
  home: "/home/me",
  agents: [],
  workspaces: [
    {
      id: "w",
      name: "작업 1",
      created_at: 0,
      folder: "/home/me",
      terminal: { session: "$1", window: "@1", pane: "%1" },
      agent: null,
      display: { state: "off", number: 250, why: null },
      windows: [],
      memory_bytes: 0,
      control: { paused: false, state: "idle", what: null, at: null, used: null },
    },
  ],
  favourites: [{ id: 1, name: "KLayout", line: "klayout &" }],
  old_session: null,
} as unknown as ProgramsOverview;

beforeEach(() => {
  vi.restoreAllMocks();
  vi.stubGlobal("ResizeObserver", class { observe() {} disconnect() {} });
  vi.stubGlobal("matchMedia", () => ({ matches: false, addEventListener: () => undefined, removeEventListener: () => undefined }));
});
afterEach(() => {
  cleanup();
  localStorage.removeItem("labdeck.programs.left");
});

function openWorkspace() {
  render(
    <MemoryRouter initialEntries={["/programs/w/w?name=작업 1"]}>
      <Routes>
        <Route path="/programs/w/:id" element={<WorkspaceView />} />
      </Routes>
    </MemoryRouter>,
  );
}

it("keeps narrow workspace actions named and reaches display help without launching an AI", async () => {
  vi.spyOn(api, "get").mockResolvedValue({ ...overview, agents: [{ kind: "codex", available: true, path: "/bin/codex" }] });
  const post = vi.spyOn(api, "post").mockResolvedValue({});
  openWorkspace();
  const terminal = await screen.findByRole("tab", { name: "터미널" });
  expect(screen.getByRole("button", { name: "즐겨찾기" })).toHaveAttribute("aria-label", "즐겨찾기");
  fireEvent.keyDown(terminal, { key: "ArrowLeft" });
  expect(screen.getByRole("tab", { name: "에이전트", selected: true })).toHaveFocus();
  const panel = within(screen.getByTestId("agent-start"));
  expect(panel.getByRole("status")).toHaveTextContent("툴 창을 보거나 조작할 수 없습니다");
  expect(panel.getByRole("button", { name: "Codex 시작" })).toBeEnabled();
  fireEvent.click(panel.getByRole("button", { name: "툴 창으로 이동" }));
  expect(screen.getByRole("tab", { name: "툴 창", selected: true })).toBeInTheDocument();
  expect(post).not.toHaveBeenCalled();
});

it.each([true, false])("offers the correct recovery for a failed display (needs a terminal=%s)", async (needs_terminal) => {
  const workspace = overview.workspaces[0];
  const display = { ...workspace.display, state: "failed", why: "실패", needs_terminal };
  vi.spyOn(api, "get").mockResolvedValue({ ...overview, workspaces: [{ ...workspace, display }] });
  const post = vi.spyOn(api, "post").mockResolvedValue(workspace);
  openWorkspace();
  fireEvent.click(await screen.findByRole("tab", { name: "툴 창" }));
  expect(screen.queryByRole("button", { name: needs_terminal ? "화면 다시 시작" : "새 터미널" })).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: needs_terminal ? "새 터미널" : "화면 다시 시작" }));
  await waitFor(() => expect(post.mock.calls).toEqual([[`/api/programs/workspaces/w/${needs_terminal ? "terminal" : "display"}`]]));
  expect(await screen.findByRole("tab", { name: needs_terminal ? "터미널" : "툴 창", selected: true })).toBeInTheDocument();
});

it("puts a favourite's line at the prompt once, however often it is pressed until it stands there", async () => {
  vi.spyOn(api, "get").mockResolvedValue(overview);
  let answer = () => undefined as void;
  const post = vi.spyOn(api, "post").mockImplementation(() => new Promise<never>((done) => (answer = done as () => void)));
  openWorkspace();
  fireEvent.click(await screen.findByRole("button", { name: "즐겨찾기" }));
  const put = within(await screen.findByRole("dialog")).getByRole("button", { name: /^KLayout.*넣기/ });
  fireEvent.click(put);
  fireEvent.click(put);
  expect(post.mock.calls).toEqual([["/api/programs/workspaces/w/line", { line: "klayout &" }]]);
  await act(async () => answer());
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
});
