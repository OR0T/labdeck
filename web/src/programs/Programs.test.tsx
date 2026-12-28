import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { api, ApiError } from "../api";
import { Seen } from "../shell/seen";
import { AgentDialog, AgentPane } from "./AgentPane";
import Programs from "./Programs";
import type { ProgramsOverview } from "./types";
import type { Change } from "./usePrograms";

const live = vi.hoisted(() => ({ sessions: [] as unknown[] }));
vi.mock("../events-context", () => ({
  useEvents: () => ({ snapshot: { sessions: live.sessions }, connected: true }),
  useEventsClient: () => ({ onPrograms: () => () => undefined }),
}));

vi.mock("../session/Terminal", () => ({ default: () => <div data-testid="agent-terminal" /> }));
vi.mock("../session/Conversation", () => ({ default: () => <div data-testid="agent-chat" /> }));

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

const agents = ["claude", "codex", "agy"].map((kind) => ({ kind, path: null, available: kind !== "agy" }));
const change: Change = (work) => work();
const workspace = baseOverview.workspaces[0];
const attached = { ...workspace, agent: { ...place, pane: "%2", kind: "claude", alive: true, version: "first" } };
const endpoint = `/api/programs/workspaces/${workspace.id}/agent`;

describe("Programs screen", () => {
  beforeEach(() => {
    vi.restoreAllMocks();
    live.sessions = [];
  });
  afterEach(() => {
    cleanup();
  });

  it("attaches only the selected installed AI to the open program", async () => {
    const post = vi.spyOn(api, "post").mockResolvedValue({});
    render(<AgentPane workspace={workspace} agents={agents} change={change} onAsk={vi.fn()} />);
    expect(screen.getByTestId("agent-start")).toHaveTextContent("KLayout 0.30.12");
    expect(screen.queryByRole("button", { name: /Antigravity/ })).toBeNull();
    expect(post).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: "Codex 시작" }));
    expect(post).toHaveBeenCalledWith(endpoint, { kind: "codex", folder: "/home/me/chip", expected: "none" });
    await waitFor(() => expect(screen.getByRole("button", { name: "Codex 시작" })).toBeEnabled());
  });

  it("does not mount the terminal in a workspace whose agent tab has not been visited", async () => {
    const tab = (seen: boolean) => (
      <Seen.Provider value={seen}>
        <AgentPane workspace={attached} agents={agents} change={change} onAsk={vi.fn()} />
      </Seen.Provider>
    );
    const { rerender } = render(tab(false));
    expect(screen.queryByTestId("agent-terminal")).toBeNull();
    rerender(tab(true));
    expect(await screen.findByTestId("agent-terminal")).toBeInTheDocument();
  });

  const talks = (kind: string, session_id = "one") => [
    { id: "$1", name: "w", windows: [{ id: "@1", panes: [{ id: "%2", agent: { kind, session_id, state: "done", summary: "", since: 0 } }] }] },
  ];
  const agentPane = (agent: Partial<typeof attached.agent>) => (
    <AgentPane workspace={{ ...attached, agent: { ...attached.agent, ...agent } }} agents={agents} change={change} onAsk={vi.fn()} />
  );

  it("shows the talk of the Claude Code in the pane, also one started there by hand", async () => {
    live.sessions = talks("claude");
    // In place of the shell, as with exec; or after another agent has ended.
    const { rerender } = render(agentPane({ alive: false }));
    expect(await screen.findByTestId("agent-chat")).toBeInTheDocument();
    expect(screen.queryByRole("group", { name: "사용할 AI 선택" })).toBeNull();
    expect(screen.getByRole("button", { name: "끝내기" })).toBeDisabled();
    rerender(agentPane({ kind: "codex" }));
    expect(screen.getByTestId("agent-chat")).toBeInTheDocument();
    expect(screen.getByText("Claude")).toBeVisible();
    expect(screen.queryByRole("button", { name: /AI 변경/ })).toBeNull();
    expect(screen.getByRole("button", { name: "끝내기" })).toBeDisabled();
  });

  it("never shows a chat from a sibling pane, another window or another session", async () => {
    live.sessions = talks("claude");
    const { rerender } = render(agentPane({ pane: "%3" }));
    expect(await screen.findByTestId("agent-terminal")).toBeInTheDocument();
    for (const other of [{ window: "@3" }, { session: "$3" }]) {
      rerender(agentPane(other));
      expect(screen.getByTestId("agent-terminal")).toBeInTheDocument();
    }
  });

  it("keeps the terminal in view when the agent in it is started again by hand", async () => {
    live.sessions = talks("claude");
    const { rerender } = render(agentPane({}));
    expect(await screen.findByTestId("agent-chat")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "터미널" }));
    expect(await screen.findByTestId("agent-terminal")).toBeInTheDocument();
    rerender(agentPane({ version: "second" }));
    expect(screen.getByTestId("agent-terminal")).toBeInTheDocument();
  });

  it("explains how to reopen a missing terminal without starting anything", () => {
    const show = vi.fn();
    const post = vi.spyOn(api, "post").mockResolvedValue({});
    render(<AgentPane workspace={{ ...workspace, terminal: null }} agents={agents} change={change} onAsk={vi.fn()} onShow={show} />);
    expect(screen.getByRole("status")).toHaveTextContent("새 터미널");
    expect(screen.getByRole("button", { name: "Codex 시작" })).toBeDisabled();
    fireEvent.click(screen.getByRole("button", { name: "터미널로 이동" }));
    expect(show).toHaveBeenCalledWith("terminal");
    expect(post).not.toHaveBeenCalled();
  });

  it("never sends an unversioned end, even when an old server returns a pane", () => {
    const legacy = { ...attached, agent: { ...attached.agent, version: undefined } };
    const del = vi.spyOn(api, "del").mockResolvedValue(undefined);
    const { rerender } = render(<AgentPane workspace={legacy} agents={agents} change={change} onAsk={vi.fn()} />);
    expect(screen.getByRole("status")).toHaveTextContent("새로고침");
    expect(screen.getByRole("button", { name: "끝내기" })).toBeDisabled();
    expect(screen.queryByRole("button", { name: /AI 변경/ })).toBeNull();
    rerender(<AgentDialog workspace={legacy} agents={agents} switching={false} change={change} onClose={vi.fn()} />);
    expect(screen.getByRole("alert")).toHaveTextContent("새로고침");
    fireEvent.click(screen.getByRole("button", { name: "끝내기" }));
    expect(del).not.toHaveBeenCalled();
  });

  it("ends only the version shown in the confirmation", async () => {
    const del = vi.spyOn(api, "del").mockResolvedValue(undefined);
    const closed = vi.fn();
    render(<AgentDialog workspace={attached} agents={agents} switching={false} change={change} onClose={closed} />);
    expect(del).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: "끝내기" }));
    await waitFor(() => expect(closed).toHaveBeenCalledOnce());
    expect(del.mock.calls).toEqual([[`${endpoint}?expected=first`]]);
  });

  it("replaces just the confirmed AI, without closing the program first", async () => {
    const post = vi.spyOn(api, "post").mockResolvedValue({});
    const del = vi.spyOn(api, "del").mockResolvedValue(undefined);
    const closed = vi.fn();
    render(<AgentDialog workspace={attached} agents={agents} switching change={change} onClose={closed} />);
    expect(screen.getByRole("button", { name: "Codex" })).toHaveAttribute("aria-pressed", "true");
    expect(screen.getByRole("button", { name: "취소" })).toHaveFocus();
    expect(screen.getByRole("button", { name: "끝내고 변경" })).toHaveAccessibleDescription(/Claude.*저장하지 않은 작업.*이전 대화/);
    expect(post).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: "끝내고 변경" }));
    await waitFor(() => expect(closed).toHaveBeenCalled());
    expect(post).toHaveBeenCalledWith(endpoint, { kind: "codex", folder: "/home/me/chip", replace: true, expected: "first" });
    expect(del).not.toHaveBeenCalled();
  });

  it("keeps the dialog open after a failed launch and never ends the old agent as a fallback", async () => {
    const post = vi.spyOn(api, "post").mockRejectedValue(new ApiError(409, "agent_start_failed", "새 AI를 시작하지 못했습니다."));
    const del = vi.spyOn(api, "del").mockResolvedValue(undefined);
    const closed = vi.fn();
    render(<AgentDialog workspace={attached} agents={agents} switching change={change} onClose={closed} />);
    const confirm = screen.getByRole("button", { name: "끝내고 변경" });
    fireEvent.click(confirm);
    fireEvent.click(confirm);
    expect(await screen.findByRole("alert")).toHaveTextContent("새 AI를 시작하지 못했습니다.");
    expect(confirm).toBeEnabled();
    expect(post).toHaveBeenCalledOnce();
    expect(del).not.toHaveBeenCalled();
    expect(closed).not.toHaveBeenCalled();
  });

  it("does not change projects underneath an open AI confirmation", () => {
    const dialog = (folder: string) => (
      <AgentDialog workspace={{ ...attached, folder }} agents={agents} switching change={change} onClose={vi.fn()} />
    );
    const { rerender } = render(dialog("/home/me/chip"));
    expect(screen.getByText(/시작할 폴더.*chip/)).toBeVisible();
    rerender(dialog("/home/me/another"));
    expect(screen.getByRole("alert")).toHaveTextContent("폴더가 바뀌었습니다");
    expect(screen.getByRole("button", { name: "끝내고 변경" })).toBeDisabled();
  });

  it("does not silently switch to another CLI if the selected one disappears", () => {
    const installed = agents.map((one) => ({ ...one, available: true }));
    const dialog = (available: typeof agents) => <AgentDialog workspace={attached} agents={available} switching change={change} onClose={vi.fn()} />;
    const { rerender } = render(dialog(installed));
    fireEvent.click(screen.getByRole("button", { name: "Antigravity" }));
    rerender(dialog(agents));
    expect(screen.getByRole("alert")).toHaveTextContent("선택한 AI");
    expect(screen.getByRole("button", { name: "끝내고 변경" })).toBeDisabled();
  });

  it.each([true, false])("refuses an old confirmation after another device restarts the AI (switching=%s)", (switching) => {
    const dialog = (version: string) => (
      <AgentDialog workspace={{ ...attached, agent: { ...attached.agent, version } }} agents={agents} switching={switching} change={change} onClose={vi.fn()} />
    );
    const { rerender } = render(dialog("first"));
    rerender(dialog("second"));
    expect(screen.getByRole("alert")).toHaveTextContent("바뀌었습니다");
    expect(screen.getByRole("button", { name: switching ? "끝내고 변경" : "끝내기" })).toBeDisabled();
  });

  it.each([true, false])("rejects a changed chat before the workspace version catches up (switching=%s)", (switching) => {
    const post = vi.spyOn(api, "post").mockResolvedValue({});
    const del = vi.spyOn(api, "del").mockResolvedValue(undefined);
    const dialog = () => <AgentDialog workspace={attached} agents={agents} switching={switching} change={change} onClose={vi.fn()} />;
    live.sessions = talks("claude");
    const { rerender } = render(dialog());
    const confirm = screen.getByRole("button", { name: switching ? "끝내고 변경" : "끝내기" });
    expect(confirm).toBeEnabled();
    live.sessions = talks("claude", "two");
    rerender(dialog());
    expect(confirm).toBeDisabled();
    fireEvent.click(confirm);
    expect(post).not.toHaveBeenCalled();
    expect(del).not.toHaveBeenCalled();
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
