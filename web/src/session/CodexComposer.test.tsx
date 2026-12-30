import { act, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { api, ApiError } from "../api";
import { Composer } from "./Composer";
import { deliveryTab, draftText, mailbox, previousDrafts, saveDraft } from "./destination";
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

test("every pending visit is distinct, including a remount with the same process id", () => {
  const pending = { ...target, session_id: "pending-80" };
  const initial = mailbox(pane, pending);
  expect(mailbox(pane, pending)).not.toBe(initial);
  expect(mailbox(pane, target)).toBe("%34.codex.thread-1");
  expect(mailbox(pane, { ...target, kind: "claude" })).not.toBe(props.mailbox);
  expect(localStorage.length).toBe(0);
});

test("legacy assignments are not trusted and only text on this pane and process is recoverable", () => {
  localStorage.setItem("labdeck.first.%34", JSON.stringify({ process: "80", id: target.session_id }));
  localStorage.setItem(`labdeck.mailbox.${props.mailbox}`, JSON.stringify({ process: "80", number: 1 }));
  for (const key of ["%34.first.80", "%34.pending.80.1", "%34.pending.81.1", "%34.pending.801.1", "%35.pending.80.1", "%34", "%34.codex.other"]) {
    saveDraft(key, "draft");
  }
  localStorage.setItem("labdeck.sent.%34.pending.80.2", JSON.stringify([{ posted: false, text: "unknown" }]));
  expect(mailbox(pane, target)).toBe(props.mailbox);
  expect(previousDrafts(pane, "80", props.mailbox)).toEqual(["%34.pending.80.1", "%34.first.80"]);
  expect(previousDrafts(pane, "80", "%34.pending.80.1")).toEqual(["%34.first.80"]);
});

test("choose a previous draft explicitly and recheck both drafts after confirmation", () => {
  const first = "%34.pending.80.1";
  const second = "%34.pending.80.2";
  saveDraft(first, "first");
  saveDraft(second, "second");
  const send = vi.fn();
  render(<Composer {...props} processId="80" state="done" onSend={send} />);
  const recover = screen.getByRole("button", { name: "이전 Codex 초안 불러오기" });
  const box = screen.getByRole("textbox");
  fireEvent.change(screen.getByRole("combobox"), { target: { value: first } });
  const confirm = vi.spyOn(window, "confirm")
    .mockImplementationOnce(() => saveDraft(first, "edited elsewhere"))
    .mockImplementationOnce(() => saveDraft(props.mailbox, "already here"))
    .mockReturnValue(true);
  fireEvent.click(recover);
  expect(box).toHaveValue("");
  expect(draftText(first)).toBe("edited elsewhere");
  fireEvent.click(recover);
  expect(draftText(props.mailbox)).toBe("already here");
  expect(draftText(first)).toBe("edited elsewhere");
  saveDraft(props.mailbox, "");
  fireEvent.click(recover);
  expect(confirm).toHaveBeenLastCalledWith(expect.stringContaining("edited elsewhere"));
  expect(box).toHaveValue("edited elsewhere");
  expect(draftText(first)).toBe("");
  expect(draftText(second)).toBe("second");
  expect(send).not.toHaveBeenCalled();
});

test("an interrupted pending POST is offered as unconfirmed text only, never retried", () => {
  const old = "%34.pending.80.9.unconfirmed";
  saveDraft(old, "check history first");
  const confirm = vi.spyOn(window, "confirm").mockReturnValueOnce(false).mockReturnValue(true);
  const send = vi.fn();
  render(<Composer {...props} processId="80" state="done" onSend={send} />);
  const recover = screen.getByRole("button", { name: "이전 Codex 초안 불러오기" });
  fireEvent.click(recover);
  expect(confirm).toHaveBeenCalledWith(expect.stringContaining("이미 전송됐을 수 있습니다"));
  expect(screen.getByRole("textbox")).toHaveValue("");
  expect(draftText(old)).toBe("check history first");
  fireEvent.click(recover);
  expect(screen.getByRole("textbox")).toHaveValue("check history first");
  expect(draftText(old)).toBe("");
  expect(send).not.toHaveBeenCalled();
});

test("a legacy first POST needs confirmation and only the chosen unacknowledged entry moves", () => {
  const key = "labdeck.sent.%34.first.80";
  const old = { id: "old", posted: false, text: "예전 글", after: null, skip: [] };
  const others = [{ ...old, id: "accepted", posted: true }, { ...old, id: "foreign", tab: "elsewhere" }];
  localStorage.setItem(key, JSON.stringify([old, ...others]));
  localStorage.setItem("labdeck.sent.%34.first.801", JSON.stringify([old]));
  localStorage.setItem("labdeck.sent.%35.first.80", JSON.stringify([old]));
  const send = vi.fn();
  render(<Composer {...props} processId="80" state="done" onSend={send} />);
  expect(screen.queryByRole("combobox")).toBeNull();
  const recover = screen.getByRole("button", { name: "이전 Codex 초안 불러오기" });
  const confirm = vi.spyOn(window, "confirm").mockImplementationOnce(() => {
    localStorage.setItem(key, JSON.stringify([{ ...old, posted: true }, ...others]));
    return true;
  }).mockReturnValue(true);
  fireEvent.click(recover);
  expect(confirm).toHaveBeenCalledWith(expect.stringContaining("이미 전송됐을 수 있습니다"));
  expect(screen.getByRole("textbox")).toHaveValue("");
  localStorage.setItem(key, JSON.stringify([old, ...others]));
  fireEvent.click(recover);
  expect(screen.getByRole("textbox")).toHaveValue(old.text);
  expect(draftText(props.mailbox)).toBe(old.text);
  expect(JSON.parse(localStorage.getItem(key)!)).toEqual(others);
  expect(send).not.toHaveBeenCalled();
});

test("a failed recovery write keeps the original draft and does not lock the first send", async () => {
  const pending = { ...target, session_id: "pending-80", process_id: "80" };
  const box = mailbox(pane, pending);
  const post = vi.spyOn(api, "post").mockResolvedValue(undefined);
  const send = (text: string) => outbox.send(box, text, null, { pane, target: pending });
  render(<Composer {...props} mailbox={box} target={pending} processId="80" state="done" onSend={send} />);
  const field = screen.getByRole("textbox");
  fireEvent.change(field, { target: { value: "첫 글" } });
  expect(deliveryTab(true)).toBeTruthy();
  const write = vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => { throw new Error("quota"); });
  await act(async () => { fireEvent.keyDown(field, { key: "Enter" }); });
  expect(post).not.toHaveBeenCalled();
  expect(field).toHaveValue("첫 글");
  expect(localStorage.getItem(`labdeck.draft.${box}`)).toBe(JSON.stringify("첫 글"));
  expect(previousDrafts(pane, "80", box)).toEqual([]);
  expect(screen.getByRole("alert")).toHaveTextContent("저장할 수 없어 보내지 않았습니다");
  write.mockRestore();
  await act(async () => { fireEvent.keyDown(field, { key: "Enter" }); });
  expect(post).toHaveBeenCalledExactlyOnceWith("/api/panes/%2534/message", { ...pending, text: "첫 글" });
  expect(field).toHaveValue("");
  expect(screen.getByRole("button", { name: "터미널에서 확인" })).toBeEnabled();
});

test("a lost first reply survives another send in the same visit and is never retried on reconnect", async () => {
  const pending = { ...target, session_id: "pending-80" };
  const box = mailbox(pane, pending);
  const post = vi.spyOn(api, "post").mockRejectedValueOnce(new ApiError(0, "offline", "연결 끊김")).mockResolvedValue(undefined);
  const send = (text: string) => outbox.send(box, text, null, { pane, target: pending });
  const view = render(<Composer {...props} mailbox={box} target={pending} processId="80" state="done" onSend={send} />);
  const field = screen.getByRole("textbox");
  const submit = async (value: string) => {
    fireEvent.change(field, { target: { value } });
    await act(async () => { fireEvent.keyDown(field, { key: "Enter" }); });
  };
  await submit("응답 없음");
  expect(field).toHaveValue("");
  expect(screen.getByRole("alert")).toHaveTextContent("전송 여부");
  expect(screen.getByRole("button", { name: "이전 Codex 초안 불러오기" })).toBeEnabled();
  await submit("별도 글");
  view.unmount();
  const resume = vi.fn();
  render(<Composer {...props} processId="80" state="done" onSend={resume} />);
  expect(screen.getByRole("textbox")).toHaveValue("");
  vi.spyOn(window, "confirm").mockReturnValue(true);
  fireEvent.click(screen.getByRole("button", { name: "이전 Codex 초안 불러오기" }));
  expect(screen.getByRole("textbox")).toHaveValue("응답 없음");
  expect(post).toHaveBeenCalledTimes(2);
  expect(resume).not.toHaveBeenCalled();
});

test("a failed move leaves the source intact and the new thread keeps its own in-memory draft", () => {
  const old = "%34.pending.80.3";
  const scoped = { ...props, mailbox: "%34.codex.quota" };
  saveDraft(old, "only copy");
  vi.spyOn(window, "confirm").mockReturnValue(true);
  vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => { throw new Error("quota"); });
  const view = render(<Composer {...scoped} processId="80" state="done" onSend={vi.fn()} />);
  fireEvent.click(screen.getByRole("button", { name: "이전 Codex 초안 불러오기" }));
  expect(screen.getByRole("textbox")).toHaveValue("only copy");
  expect(draftText(old)).toBe("only copy");
  fireEvent.change(screen.getByRole("textbox"), { target: { value: "edited" } });
  view.unmount();
  render(<Composer {...scoped} processId="80" state="done" onSend={vi.fn()} />);
  expect(screen.getByRole("textbox")).toHaveValue("edited");
  expect(screen.queryByText(/이전 Codex 초안/)).toBeNull();
  fireEvent.change(screen.getByRole("textbox"), { target: { value: "" } });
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
  expect(post).toHaveBeenCalledWith("/api/panes/%2534/menu", { ...target, number: 1, label: "No", title: "Allow?", context: menu.context, choices: menu.choices });
  await act(async () => { outbox.send(props.mailbox, "안녕", null, { pane, target }); });
  expect(post).toHaveBeenCalledWith("/api/panes/%2534/message", { ...target, text: "안녕" });
  expect(outbox.list(mailbox(pane, { ...target, kind: "claude" }))).toEqual([]);
  outbox.expire(props.mailbox);
});
