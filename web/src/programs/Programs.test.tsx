import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { api } from "../api";
import Programs from "./Programs";
import type { ProgramsOverview } from "./types";

vi.mock("../events-context", () => ({
  useEvents: () => ({ snapshot: { sessions: [] }, connected: true }),
  useEventsClient: () => ({ onPrograms: () => () => undefined }),
}));

const place = { session: "$1", window: "@1", pane: "%1" };
const baseOverview: ProgramsOverview = {
  xpra: { available: true, path: "/usr/bin/xpra", version: "6.2.2", major: 6, html_dir: "/usr/share/xpra/www", reason: null, install_hint: null },
  home: "/home/me",
  agents: [],
  workspaces: [
    {
      id: "0a1b2c3d",
      name: "작업 1",
      created_at: Math.floor(Date.now() / 1000) - 60,
      folder: "/home/me/chip",
      terminal: place,
      agent: null,
      display: { state: "on", number: 250, why: null },
      windows: [{ wid: 1, pid: 2002, title: "KLayout 0.30.12", class_name: "klayout", pane: "%1" }],
      memory_bytes: 96 * 1024 * 1024,
      control: { paused: false, state: "idle", what: null, at: null, used: null },
    },
  ],
  favourites: [
    { id: 1, name: "KLayout", line: "klayout &" },
    { id: 2, name: "XTerm", line: "cd ~ && xterm -fa Monospace &" },
  ],
  old_session: null,
};

const show = () =>
  render(
    <MemoryRouter>
      <Programs />
    </MemoryRouter>,
  );

describe("Programs screen", () => {
  beforeEach(() => {
    vi.restoreAllMocks();
  });
  afterEach(() => {
    cleanup();
  });

  it("shows installation hint when xpra is missing or too old", async () => {
    vi.spyOn(api, "get").mockResolvedValue({
      ...baseOverview,
      xpra: { available: false, path: null, version: null, major: null, html_dir: null, reason: "서버에 xpra가 설치되어 있지 않습니다.", install_hint: "xpra 5.0+를 설치하세요." },
      workspaces: [],
    });
    show();
    expect(await screen.findByTestId("xpra-unavailable")).toHaveTextContent("서버에 xpra가 설치되어 있지 않습니다.");
  });

  it("names the open programs and asks before closing a workspace, and the old session", async () => {
    vi.spyOn(api, "get").mockResolvedValue({ ...baseOverview, old_session: { display: ":251", windows: [{ wid: 3, pid: 9, title: "Old viewer", class_name: "x", pane: null }] } });
    const del = vi.spyOn(api, "del").mockResolvedValue(undefined);
    show();

    const row = await screen.findByTestId("workspace-row");
    expect(row).toHaveTextContent("KLayout 0.30.12");
    expect(row).toHaveTextContent("96.0 MB");

    for (const [shown, address, open] of [["workspace-row", "/api/programs/workspaces/0a1b2c3d", "KLayout 0.30.12"], ["old-session-row", "/api/programs/workspaces/old", "Old viewer"]]) {
      fireEvent.click(within(screen.getByTestId(shown)).getByRole("button", { name: "닫기" }));
      const dialog = await screen.findByRole("dialog");
      expect(dialog).toHaveTextContent("저장하지 않은 작업이 사라집니다");
      expect(dialog).toHaveTextContent(open);
      expect(del).not.toHaveBeenCalledWith(address);
      fireEvent.click(within(dialog).getByRole("button", { name: "닫기" }));
      await waitFor(() => expect(del).toHaveBeenCalledWith(address));
      await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    }
  });

  it("opens a workspace with a favourite's line and reorders favourites", async () => {
    vi.spyOn(api, "get").mockResolvedValue(baseOverview);
    const postSpy = vi.spyOn(api, "post").mockResolvedValue({});
    show();
    fireEvent.click((await screen.findAllByRole("button", { name: "새 작업 공간에서 열기" }))[0]);
    await waitFor(() => expect(postSpy).toHaveBeenCalledWith("/api/programs/workspaces", { line: "klayout &" }));

    fireEvent.click(screen.getByRole("button", { name: "XTerm 위로" }));
    await waitFor(() => expect(postSpy).toHaveBeenCalledWith("/api/programs/favourites/reorder", { ids: [2, 1] }));
  });

  it("keeps a new favourite once, however often saving it is pressed until it is kept", async () => {
    vi.spyOn(api, "get").mockResolvedValue(baseOverview);
    const post = vi.spyOn(api, "post").mockReturnValue(new Promise(() => undefined));
    show();
    fireEvent.click(await screen.findByRole("button", { name: /즐겨찾기 추가/ }));
    const dialog = within(await screen.findByRole("dialog"));
    fireEvent.change(dialog.getByLabelText("이름"), { target: { value: "KLayout" } });
    fireEvent.change(dialog.getByLabelText(/명령/), { target: { value: "klayout" } });
    fireEvent.click(dialog.getByRole("button", { name: "저장" }));
    fireEvent.click(dialog.getByRole("button", { name: "저장" }));
    expect(post).toHaveBeenCalledTimes(1);
  });
});
