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
afterEach(cleanup);

it("puts a favourite's line at the prompt once, however often it is pressed until it stands there", async () => {
  vi.spyOn(api, "get").mockResolvedValue(overview);
  let answer = () => undefined as void;
  const post = vi.spyOn(api, "post").mockImplementation(() => new Promise<never>((done) => (answer = done as () => void)));
  render(
    <MemoryRouter initialEntries={["/programs/w/w?name=작업 1"]}>
      <Routes>
        <Route path="/programs/w/:id" element={<WorkspaceView />} />
      </Routes>
    </MemoryRouter>,
  );
  fireEvent.click(await screen.findByRole("button", { name: "즐겨찾기" }));
  const put = within(await screen.findByRole("dialog")).getByRole("button", { name: /^KLayout.*넣기/ });
  fireEvent.click(put);
  fireEvent.click(put);
  expect(post.mock.calls).toEqual([["/api/programs/workspaces/w/line", { line: "klayout &" }]]);
  await act(async () => answer());
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
});
