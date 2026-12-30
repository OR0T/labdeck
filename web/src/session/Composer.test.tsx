import { act, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { api, ApiError } from "../api";
import { Composer } from "./Composer";
import { mailbox, type Target } from "./destination";
import { outbox } from "./outbox";

vi.mock("../shell/useWide", () => ({ useWide: () => false }));

const box = () => screen.getByLabelText("메시지") as HTMLTextAreaElement;
const composer = <Composer pane="%1" mailbox="%1" target={{ kind: "claude" }} state="done" onSend={() => {}} onOpenTerminal={() => {}} />;

beforeEach(() => localStorage.clear());
afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

function scoped(kind: "claude" | "codex", onSend = vi.fn()) {
  const target: Target = kind === "claude" ? { kind } : { kind, session_id: "one" };
  return <Composer pane="%1" mailbox={mailbox("%1", target)} target={target} state="done" onSend={onSend} onOpenTerminal={() => {}} />;
}

test("Claude opens its existing pane draft directly without moving it or submitting anything", async () => {
  vi.spyOn(api, "get").mockResolvedValue({ mode: null });
  const confirm = vi.spyOn(window, "confirm");
  const send = vi.fn();
  localStorage.setItem("labdeck.draft.%1", JSON.stringify("이전 글"));
  localStorage.setItem("labdeck.sent.%1", "[]");
  await act(async () => { render(scoped("claude", send)); });
  expect(box()).toHaveValue("이전 글");
  expect(confirm).not.toHaveBeenCalled();
  expect(screen.queryByText(/이전 Claude 초안/)).toBeNull();
  expect(send).not.toHaveBeenCalled();
  expect(localStorage.getItem("labdeck.draft.%1.claude.one")).toBeNull();
  expect(localStorage.getItem("labdeck.draft.%1")).toBe(JSON.stringify("이전 글"));
  expect(localStorage.getItem("labdeck.sent.%1")).toBe("[]");
  expect(localStorage.getItem("labdeck.sent.%1.claude.one")).toBeNull();
});

test("only Claude uses the pane draft, even when a session-specific key exists", async () => {
  vi.spyOn(api, "get").mockResolvedValue({ mode: null });
  localStorage.setItem("labdeck.draft.%1", JSON.stringify("이전 글"));
  localStorage.setItem("labdeck.draft.%1.claude.one", JSON.stringify("현재 글"));
  const codex = render(scoped("codex"));
  expect(box()).toHaveValue("");
  expect(screen.queryByText(/이전 Claude 초안/)).toBeNull();
  codex.unmount();
  await act(async () => { render(scoped("claude")); });
  expect(box()).toHaveValue("이전 글");
  expect(screen.queryByText(/이전 Claude 초안/)).toBeNull();
  expect(localStorage.getItem("labdeck.draft.%1.claude.one")).toBe(JSON.stringify("현재 글"));
  expect(localStorage.getItem("labdeck.draft.%1")).toBe(JSON.stringify("이전 글"));
});

test("Claude keeps edits to its pane draft across a remount when storage fails", async () => {
  vi.spyOn(api, "get").mockResolvedValue({ mode: null });
  localStorage.setItem("labdeck.draft.%1", JSON.stringify("이전 글"));
  const view = render(scoped("claude"));
  const write = vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => { throw new Error("quota"); });
  fireEvent.change(box(), { target: { value: "수정한 글" } });
  view.unmount();
  await act(async () => { render(scoped("claude")); });
  expect(box()).toHaveValue("수정한 글");
  expect(localStorage.getItem("labdeck.draft.%1")).toBe(JSON.stringify("이전 글"));
  write.mockRestore();
  fireEvent.change(box(), { target: { value: "" } });
});

test("Claude keeps a lost reply separate from later edits across unmount, expiry and manual recovery", async () => {
  vi.spyOn(api, "get").mockResolvedValue({ mode: null });
  let fail!: () => void;
  const post = vi.spyOn(api, "post").mockReturnValue(new Promise<void>((_, reject) => {
    fail = () => reject(new ApiError(0, "offline", "연결 끊김"));
  }));
  const send = vi.fn((text: string) => outbox.send("%1", text, null));
  const view = render(scoped("claude", send));
  fireEvent.change(box(), { target: { value: "처리 여부 모름" } });
  await act(async () => { fireEvent.click(screen.getByRole("button", { name: "보내기" })); });
  expect(screen.queryByText("전송 미확인 글 불러오기")).toBeNull();
  fireEvent.change(box(), { target: { value: "새 글" } });
  view.unmount();
  await act(async () => fail());
  outbox.expire("%1");
  await act(async () => { render(scoped("claude", send)); });
  expect(box()).toHaveValue("새 글");
  expect(screen.queryByText("전송 미확인 글 불러오기")).toBeNull();
  fireEvent.change(box(), { target: { value: "" } });
  const recover = screen.getByRole("button", { name: "전송 미확인 글 불러오기" });
  const confirm = vi.spyOn(window, "confirm").mockReturnValueOnce(false).mockReturnValue(true);
  fireEvent.click(recover);
  expect(confirm).toHaveBeenCalledWith(expect.stringContaining("이미 전송됐을 수 있습니다"));
  expect(box()).toHaveValue("");
  fireEvent.click(recover);
  expect(box()).toHaveValue("처리 여부 모름");
  expect(localStorage.getItem("labdeck.draft.%1")).toBe(JSON.stringify("처리 여부 모름"));
  expect(localStorage.getItem("labdeck.sent.%1")).toBeNull();
  expect(send).toHaveBeenCalledOnce();
  expect(post).toHaveBeenCalledOnce();
});

test("commands are suggested once the server is reached again", async () => {
  let up = false;
  vi.spyOn(api, "get").mockImplementation((path) => {
    if (!path.endsWith("/commands")) return Promise.resolve({ mode: null }) as never;
    return (up ? Promise.resolve([{ name: "compact", description: "", source: "" }]) : Promise.reject(new Error("offline"))) as never;
  });
  render(composer);
  const type = (value: string) => act(async () => void fireEvent.change(box(), { target: { value } }));
  await type("/c");
  expect(screen.queryByRole("option")).toBeNull();
  up = true;
  await type("/co");
  expect(screen.getByRole("option").textContent).toContain("/compact");
});

test("a file still being stored when the conversation is left is in the message on coming back", async () => {
  vi.spyOn(api, "get").mockResolvedValue({ mode: null });
  let stored = (_: Response) => {};
  vi.stubGlobal("fetch", () => new Promise<Response>((done) => (stored = done)));
  const first = render(composer);
  fireEvent.change(box(), { target: { value: "보세요" } });
  await act(async () => void fireEvent.change(document.querySelector("input[type=file]")!, { target: { files: [new File(["x"], "a.png")] } }));
  first.unmount();
  render(composer);
  fireEvent.change(box(), { target: { value: "보세요, 급합니다" } });
  await act(async () => stored(new Response(JSON.stringify({ path: "/home/me/a.png" }))));
  expect(box().value).toContain("/home/me/a.png");
  expect(box().value).toContain("보세요, 급합니다");
  expect(localStorage.getItem("labdeck.draft.%1")).toBe(JSON.stringify(box().value));
});
