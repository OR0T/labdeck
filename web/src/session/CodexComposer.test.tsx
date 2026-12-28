import { act, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { api } from "../api";
import { Composer } from "./Composer";
import { mailbox, rememberFirst } from "./destination";
import { outbox } from "./outbox";

vi.mock("../shell/useWide", () => ({ useWide: () => true }));

const pane = "%34";
const target = { kind: "codex", session_id: "thread-1" } as const;
const props = { pane, target, mailbox: mailbox(pane, target), onOpenTerminal: vi.fn() };

afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  vi.useRealTimers();
  localStorage.clear();
});

test("the first Codex rollout keeps the pending draft, but a different thread or process does not", () => {
  const pending = { ...target, session_id: "pending-80" };
  const initial = mailbox(pane, pending, "80");
  rememberFirst(pane, pending, "80");
  expect(mailbox(pane, target, "80")).toBe(initial);
  rememberFirst(pane, target, "80");
  expect(mailbox(pane, target, "80")).toBe(initial);
  expect(mailbox(pane, { ...target, session_id: "thread-2" }, "80")).not.toBe(initial);
  expect(mailbox(pane, pending, "80")).not.toBe(initial);
  expect(mailbox(pane, pending, "81")).not.toBe(initial);
  expect(mailbox(pane, { ...target, kind: "claude" })).not.toBe(initial);
});

test("Codex offers its own slash commands without polling Claude's mode or changing the draft while browsing", async () => {
  const get = vi.spyOn(api, "get").mockResolvedValue([{ name: "plan", description: "계획", source: "builtin" }]);
  const send = vi.fn();
  render(<Composer {...props} state="done" onSend={send} />);
  expect(get).not.toHaveBeenCalled();
  expect(screen.queryByRole("button", { name: /모드 바꾸기/ })).toBeNull();
  const field = screen.getByRole("textbox") as HTMLTextAreaElement;
  fireEvent.change(field, { target: { value: "분석" } });
  fireEvent.click(screen.getByRole("button", { name: "Codex 명령 보기" }));
  const plan = await screen.findByRole("option");
  expect(field.value).toBe("분석");
  expect(get).toHaveBeenCalledWith("/api/panes/%2534/commands");
  fireEvent.click(plan);
  expect(field.value).toBe("/plan 분석");
  fireEvent.keyDown(field, { key: "Enter", isComposing: true });
  fireEvent.keyDown(field, { key: "Enter", shiftKey: true });
  expect(send).not.toHaveBeenCalled();
  fireEvent.keyDown(field, { key: "Enter" });
  expect(send).toHaveBeenCalledWith("/plan 분석");
});

test("Codex adds the server attachment path, keeping the user's text", async () => {
  vi.stubGlobal("fetch", vi.fn(async () => new Response(JSON.stringify({ path: "/uploads/한글.txt" }))));
  render(<Composer {...props} state="done" onSend={vi.fn()} />);
  const field = screen.getByRole("textbox") as HTMLTextAreaElement;
  fireEvent.change(field, { target: { value: "내용 확인" } });
  await act(async () => {
    fireEvent.change(screen.getByLabelText("파일 첨부"), { target: { files: [new File(["ok"], "한글.txt")] } });
  });
  expect(field.value).toBe("내용 확인\n/uploads/한글.txt");
});

test("the stop key, question answer and a queued message carry the original session", async () => {
  vi.useFakeTimers();
  const menu = {
    title: "Allow?", context: ["Allow?", "command"], next: false, last: false,
    choices: [{ number: 1, label: "No", typed: false }],
  };
  vi.spyOn(api, "get").mockResolvedValue({ menu });
  const post = vi.spyOn(api, "post").mockResolvedValue({ menu: null });
  const send = vi.fn();
  const { rerender } = render(<Composer {...props} state="working" onSend={send} />);
  await act(async () => { fireEvent.click(screen.getByRole("button", { name: "중단" })); });
  expect(post).toHaveBeenCalledWith("/api/panes/%2534/keys", { ...target, key: "escape" });
  rerender(<Composer {...props} state="permission" onSend={send} />);
  await act(() => vi.advanceTimersByTimeAsync(0));
  await act(() => vi.advanceTimersByTimeAsync(400));
  expect(screen.queryByRole("textbox")).toBeNull();
  expect(screen.getByRole("group", { name: "Codex의 선택지" })).toBeTruthy();
  expect(screen.getAllByText("Allow?")).toHaveLength(1);
  await act(async () => { fireEvent.click(screen.getByRole("button", { name: "No" })); });
  expect(post).toHaveBeenCalledWith("/api/panes/%2534/menu", { ...target, number: 1, label: "No", title: "Allow?", context: menu.context });
  await act(async () => { outbox.send(props.mailbox, "안녕", null, { pane, target }); });
  expect(post).toHaveBeenCalledWith("/api/panes/%2534/message", { ...target, text: "안녕" });
  expect(outbox.list(mailbox(pane, { ...target, kind: "claude" }))).toEqual([]);
  outbox.expire(props.mailbox);
});
