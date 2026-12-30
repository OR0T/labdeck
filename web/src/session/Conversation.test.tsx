import { act, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { api, type Conversation as Page } from "../api";
import type { ConversationListener } from "../events";
import { Seen } from "../shell/seen";
import Conversation from "./Conversation";
import { addTaker } from "./keyboard";
import * as groups from "./toolGroups";

let connected = true;
let socket = new AbortController();
let listed = true;
const unwatch = vi.fn();
const unlisten = vi.fn();
const client = { watch: vi.fn(() => unwatch), onConversation: vi.fn((_pane: string, _listener: ConversationListener) => unlisten) };
vi.mock("../events-context", () => ({ useEvents: () => ({ connected, snapshotSignal: listed ? socket.signal : null }), useEventsClient: () => client }));
vi.mock("../shell/useWide", () => ({ useWide: () => true }));

const props = { pane: "%34", kind: "codex", processId: "80", state: "done", background: 0, onOpenTerminal: vi.fn() } as const;
const chat = (sessionId = "one", seen = true) => (
  <Seen.Provider value={seen}><Conversation {...props} sessionId={sessionId} /></Seen.Provider>
);
const page: Page = { available: true, state: "done", items: [{ id: "u", ts: null, kind: "user", text: "first" }], before: 50 };
const earlier: Page = { ...page, items: [{ id: "old", kind: "user", text: "older", ts: null }], before: 20 };
const empty = { ...page, items: [], before: null };

afterEach(() => {
  connected = true;
  listed = true;
  socket = new AbortController();
  vi.useRealTimers();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  vi.clearAllMocks();
  localStorage.clear();
});

test("hidden chats release the watch slot and read the latest page again when shown", async () => {
  const get = vi.spyOn(api, "get").mockResolvedValue(page);
  const view = render(chat("one", false));
  expect(client.watch).not.toHaveBeenCalled();
  expect(get).not.toHaveBeenCalled();
  await act(async () => view.rerender(chat()));
  expect(client.watch).toHaveBeenCalledWith("%34");
  expect(get).toHaveBeenCalledWith("/api/panes/%2534/conversation?session_id=one");
  view.rerender(chat("one", false));
  expect(unwatch).toHaveBeenCalledOnce();
  expect(unlisten).toHaveBeenCalledOnce();
  await act(async () => view.rerender(chat()));
  expect(client.watch).toHaveBeenCalledTimes(2);
  expect(get).toHaveBeenCalledTimes(2);

  const visibility = vi.spyOn(document, "visibilityState", "get").mockReturnValue("hidden");
  fireEvent(document, new Event("visibilitychange"));
  expect(unwatch).toHaveBeenCalledTimes(2);
  visibility.mockReturnValue("visible");
  await act(async () => { fireEvent(document, new Event("visibilitychange")); });
  expect(client.watch).toHaveBeenCalledTimes(3);
  expect(get).toHaveBeenCalledTimes(3);
});

async function putAwayChat(following = false) {
  const view = render(chat());
  await act(async () => {});
  const list = screen.getByTestId("conversation-list");
  Object.defineProperty(list, "clientHeight", { value: 100 });
  Object.defineProperty(list, "scrollHeight", { value: 2000 });
  list.scrollTop = following ? 1900 : 900;
  fireEvent.scroll(list);
  view.rerender(chat("one", false));
  return { view, list };
}

test.each(["overlap", "gap", "replacement", "following", "failed look back"])("a hidden conversation resumes at the right page after %s", async (reason) => {
  const fresh = { ...page, before: 800, items: [{ ...page.items[0], id: "new" }] };
  const get = vi.spyOn(api, "get")
    .mockResolvedValueOnce(page)
    .mockResolvedValueOnce(reason === "overlap" ? page : fresh);
  if (reason === "failed look back") get.mockRejectedValueOnce(new Error("offline"));
  else get.mockResolvedValueOnce(reason === "replacement" ? earlier : page);
  get.mockResolvedValue(empty);
  const { view, list } = await putAwayChat(reason === "following");
  expect(get).toHaveBeenCalledTimes(1);
  await act(async () => view.rerender(chat()));
  if (reason !== "overlap" && reason !== "following") {
    expect(get).toHaveBeenCalledTimes(3);
    expect(get.mock.calls[2][0]).toContain("before=800");
    expect(get.mock.calls[2][0]).toContain("session_id=one");
    expect(get.mock.calls[2][0]).toContain("limit=200");
  } else expect(get).toHaveBeenCalledTimes(2);
  if (reason === "failed look back") {
    type("reply");
    expect(button()).toBeEnabled();
  }
  list.scrollTop = 0;
  fireEvent.scroll(list);
  // Only a confirmed overlap keeps the reader's own history cursor.
  const before = reason === "overlap" || reason === "gap" ? 50 : 800;
  expect(get).toHaveBeenLastCalledWith(`/api/panes/%2534/conversation?before=${before}&session_id=one`);
  await act(async () => {});
});

test("a look back updates both tools that finished while hidden, without appending older history", async () => {
  const rows = vi.spyOn(groups, "groupTools");
  const tools = ["a", "b"].map((id) => ({
    kind: "tool" as const, id, ts: null, name: "Bash", summary: id, input: {}, result: null, diff: null,
  }));
  const done = tools.map((tool) => ({ ...tool, result: { text: tool.id, truncated: false, error: false } }));
  vi.spyOn(api, "get")
    .mockResolvedValueOnce({ ...page, items: tools })
    .mockResolvedValueOnce({ ...page, before: 800 })
    .mockResolvedValueOnce({ ...earlier, items: [...earlier.items, ...done] })
    .mockResolvedValue(empty);
  const { view } = await putAwayChat();
  await act(async () => view.rerender(chat()));
  expect(rows).toHaveBeenLastCalledWith([...done, ...page.items]);
});

test("a late look back cannot replace the latest page or draft after another reconnect", async () => {
  const rows = vi.spyOn(groups, "groupTools");
  let finish!: (value: Page) => void;
  const pending = new Promise<Page>((resolve) => { finish = resolve; });
  const current = [...page.items, { ...page.items[0], id: "current" }];
  const get = vi.spyOn(api, "get")
    .mockResolvedValueOnce(page)
    .mockResolvedValueOnce(earlier)
    .mockReturnValueOnce(pending)
    .mockResolvedValueOnce({ ...page, items: current })
    .mockResolvedValue(empty);
  const { view } = await putAwayChat();
  await act(async () => view.rerender(chat()));
  expect(get).toHaveBeenCalledTimes(3);
  view.rerender(chat("one", false));
  await act(async () => view.rerender(chat()));
  type("keep this");
  await act(async () => finish(page));
  expect(rows).toHaveBeenLastCalledWith(current);
  expect(box()).toHaveValue("keep this");
  expect(button()).toBeEnabled();
});

test("a page interrupted by reconnect can be fetched again even when the latest pages overlap", async () => {
  let finish!: (value: Page) => void;
  const interrupted = new Promise<Page>((resolve) => { finish = resolve; });
  const get = vi.spyOn(api, "get")
    .mockResolvedValueOnce(page)
    .mockReturnValueOnce(interrupted)
    .mockResolvedValueOnce(page)
    .mockResolvedValue({ ...page, items: [], before: null });
  const view = render(chat());
  await act(async () => {});
  const list = screen.getByTestId("conversation-list");
  Object.defineProperty(list, "clientHeight", { value: 100 });
  fireEvent.scroll(list);
  const older = "/api/panes/%2534/conversation?before=50&session_id=one";
  expect(get).toHaveBeenLastCalledWith(older);
  connected = false;
  view.rerender(chat());
  await act(async () => finish({ ...page, before: null }));
  fireEvent.scroll(list);
  expect(get).toHaveBeenCalledTimes(2);
  connected = true;
  await act(async () => view.rerender(chat()));
  fireEvent.scroll(list);
  const latest = "/api/panes/%2534/conversation?session_id=one";
  expect(get.mock.calls.map(([url]) => url)).toEqual([latest, older, latest, older]);
});

test("a stale completion cannot unlock a replacement page or rewind the cursor on Safari before 17", async () => {
  vi.spyOn(URLSearchParams.prototype, "size", "get").mockImplementation(() => { throw new Error("no size"); });
  let stale!: (value: Page) => void;
  let current!: (value: Page) => void;
  const get = vi.spyOn(api, "get")
    .mockResolvedValueOnce(page)
    .mockResolvedValueOnce(earlier)
    .mockReturnValueOnce(new Promise<Page>((resolve) => { stale = resolve; }))
    .mockResolvedValueOnce(page)
    .mockReturnValueOnce(new Promise<Page>((resolve) => { current = resolve; }))
    .mockResolvedValue(empty);
  const view = render(chat());
  await act(async () => {});
  const list = screen.getByTestId("conversation-list");
  Object.defineProperty(list, "clientHeight", { value: 100 });
  await act(async () => { fireEvent.scroll(list); });
  fireEvent.scroll(list);
  connected = false;
  view.rerender(chat());
  connected = true;
  await act(async () => view.rerender(chat()));
  fireEvent.scroll(list);
  await act(async () => stale(empty));
  fireEvent.scroll(list);
  const latest = "/api/panes/%2534/conversation?session_id=one";
  const older = (n: number) => `/api/panes/%2534/conversation?before=${n}&session_id=one`;
  expect(get.mock.calls.map(([url]) => url)).toEqual([latest, older(50), older(20), latest, older(20)]);
  await act(async () => current({ ...empty, before: 10 }));
  expect(get).toHaveBeenLastCalledWith(older(10));
});

const box = () => screen.getByRole("textbox");
const type = (value: string) => fireEvent.change(box(), { target: { value } });
const button = () => screen.getByRole("button", { name: "보내기" });
const restore = () => screen.getByRole("button", { name: "이전 Codex 초안 불러오기" });
const send = (value: string) => {
  type(value);
  fireEvent.click(button());
};

test("a failed refresh followed by a retry keeps the earlier cursor until a real reset", async () => {
  const get = vi.spyOn(api, "get")
    .mockResolvedValueOnce(page)
    .mockResolvedValueOnce(earlier)
    .mockRejectedValueOnce(new Error("offline"))
    .mockResolvedValueOnce(page)
    .mockResolvedValueOnce(empty)
    .mockResolvedValueOnce(page)
    .mockResolvedValue(empty);
  const view = render(chat());
  await act(async () => {});
  const list = screen.getByTestId("conversation-list");
  let height = 0;
  Object.defineProperty(list, "clientHeight", { get: () => height });
  const scroll = () => act(async () => {
    height = 100;
    fireEvent.scroll(list);
    height = 0; // Keep automatic filling from requesting another page.
  });
  await scroll();
  connected = false;
  view.rerender(chat());
  connected = true;
  await act(async () => view.rerender(chat()));
  type("draft");
  expect(button()).toBeDisabled();
  await act(async () => { fireEvent.click(screen.getByRole("button", { name: "대화 다시 확인" })); });
  await scroll();
  expect(get).toHaveBeenLastCalledWith("/api/panes/%2534/conversation?before=20&session_id=one");
  const [, receive] = client.onConversation.mock.calls[2];
  await act(async () => receive([], true, "one"));
  await scroll();
  expect(get).toHaveBeenLastCalledWith("/api/panes/%2534/conversation?before=50&session_id=one");
  expect(box()).toHaveValue("draft");
});

test("Claude keeps the pane draft, queued sends and target through a context change and reset", async () => {
  const get = vi.spyOn(api, "get").mockImplementation((path) =>
    Promise.resolve(path.endsWith("/commands") ? [] : path.endsWith("/mode") ? { mode: null } : empty) as never);
  let finish!: () => void;
  const post = vi.spyOn(api, "post").mockReturnValueOnce(new Promise<void>((done) => { finish = done; })).mockResolvedValue(undefined);
  const claude = (sessionId: string, processId: string) =>
    <Conversation {...props} kind="claude" sessionId={sessionId} processId={processId} />;
  const view = render(claude("old", "80"));
  await act(async () => {});
  const editor = box();
  await act(async () => { send("/clear"); });
  send("next");
  type("draft");
  view.rerender(claude("fresh", "81"));
  expect(client.watch).toHaveBeenCalledOnce();
  const [, receive] = client.onConversation.mock.calls[0];
  await act(async () => receive([], true, "fresh"));
  expect(box()).toBe(editor);
  expect(box()).toHaveValue("draft");
  expect(localStorage.getItem("labdeck.draft.%34")).toBe(JSON.stringify("draft"));
  expect(post).toHaveBeenCalledOnce();
  await act(async () => finish());
  expect(post.mock.calls).toStrictEqual([
    ["/api/panes/%2534/message", { text: "/clear", kind: "claude" }],
    ["/api/panes/%2534/message", { text: "next", kind: "claude" }],
  ]);
  const url = "/api/panes/%2534/conversation";
  expect(get.mock.calls.filter(([path]) => path.includes("/conversation"))).toEqual([[url], [url]]);
  expect(box()).toHaveValue("draft");
  view.unmount();
  expect(unlisten).toHaveBeenCalledTimes(2);
  expect(unwatch).toHaveBeenCalledTimes(2);
});

test("replacing Claude with Codex withdraws queued text and sends a late refusal only to the old pane draft", async () => {
  vi.spyOn(api, "get").mockResolvedValue({ ...empty, mode: null });
  let fail!: (error: Error) => void;
  const post = vi.spyOn(api, "post").mockReturnValueOnce(new Promise<void>((_, reject) => { fail = reject; }));
  const view = render(<Conversation {...props} kind="claude" sessionId="old" />);
  await act(async () => {});
  await act(async () => { send("first"); });
  send("queued");
  type("later");
  await act(async () => view.rerender(<Conversation {...props} sessionId="one" />));
  expect(box()).toHaveValue("");
  type("codex");
  await act(async () => fail(new Error("refused")));
  expect(post).toHaveBeenCalledOnce();
  expect(box()).toHaveValue("codex");
  expect(localStorage.getItem("labdeck.draft.%34")).toBe(JSON.stringify("first\nqueued\nlater"));
  expect(localStorage.getItem("labdeck.draft.%34.codex.one")).toBe(JSON.stringify("codex"));
});

test("an empty latest page does not let an older identical message take a new send", async () => {
  let finish!: (page: Page) => void;
  const get = vi.spyOn(api, "get").mockResolvedValueOnce({ ...empty, before: 50 })
    .mockReturnValueOnce(new Promise<Page>((done) => { finish = done; }));
  const post = vi.spyOn(api, "post").mockResolvedValue(undefined);
  render(chat());
  await act(async () => {});
  expect(get).toHaveBeenLastCalledWith("/api/panes/%2534/conversation?before=50&session_id=one");
  send("first");
  expect(button()).toBeDisabled();
  expect(post).not.toHaveBeenCalled();
  await act(async () => finish({ ...page, before: null }));
  await act(async () => { fireEvent.click(button()); });
  const key = "labdeck.sent.%34.codex.one";
  expect(JSON.parse(localStorage.getItem(key)!)).toMatchObject([{ after: "u", text: "first", posted: true }]);
  const [, receive] = client.onConversation.mock.calls[0];
  await act(async () => receive([{ id: "u2", kind: "user", text: "first", ts: null }], false, "one"));
  expect(localStorage.getItem(key)).toBeNull();
  expect(post).toHaveBeenCalledOnce();
});

test("an echo received before the queue advances is already part of its boundary, even before React paints", async () => {
  vi.spyOn(api, "get").mockResolvedValue({ ...page, before: null });
  let finish!: () => void;
  const post = vi.spyOn(api, "post").mockReturnValueOnce(new Promise<void>((done) => { finish = done; })).mockResolvedValue(undefined);
  render(chat());
  await act(async () => {});
  await act(async () => { send("first request"); });
  send("same");
  const [, receive] = client.onConversation.mock.calls[0];
  await act(async () => {
    receive([{ id: "u1", kind: "user", text: "same", ts: null }], false, "one");
    finish();
  });
  expect(post).toHaveBeenCalledTimes(2);
  expect(JSON.parse(localStorage.getItem("labdeck.sent.%34.codex.one")!)).toMatchObject([
    { text: "first request", after: "u", posted: true },
    { text: "same", after: "u1", posted: true },
  ]);
});

test("a pending draft never follows /resume or /new without confirmation, even on the same process", async () => {
  vi.spyOn(api, "get").mockResolvedValue(empty);
  const post = vi.spyOn(api, "post").mockResolvedValue(undefined);
  vi.spyOn(window, "confirm").mockReturnValueOnce(false).mockReturnValue(true);
  const view = render(chat("pending-80"));
  const show = async (id: string) => act(async () => view.rerender(chat(id)));
  for (const id of ["one", "two", "three"]) {
    await show("pending-80");
    expect(box()).toHaveValue("");
    type(`draft ${id}`);
    await show(id);
    expect(box()).toHaveValue("");
    if (id === "one") {
      fireEvent.click(restore());
      expect(box()).toHaveValue("");
    }
    type("already typed");
    expect(screen.queryByText(/이전 Codex 초안/)).toBeNull();
    type("");
    fireEvent.click(restore());
    expect(box()).toHaveValue(`draft ${id}`);
  }
  await show("one");
  expect(box()).toHaveValue("draft one");
  await show("two");
  expect(box()).toHaveValue("draft two");
  expect(post).not.toHaveBeenCalled();
  expect(Object.keys(localStorage).sort()).toEqual(["one", "three", "two"].map((id) => `labdeck.draft.%34.codex.${id}`));
});

test("a reset can be a new visit even when the pending id did not change", async () => {
  const get = vi.spyOn(api, "get").mockResolvedValue(empty);
  const post = vi.spyOn(api, "post").mockResolvedValue(undefined);
  render(chat("pending-80"));
  await act(async () => {});
  type("previous");
  const [, receive] = client.onConversation.mock.calls[0];
  await act(async () => receive([], true, "pending-80"));
  expect(get).toHaveBeenCalledTimes(2);
  expect(box()).toHaveValue("");
  expect(restore()).toBeEnabled();
  expect(post).not.toHaveBeenCalled();
});

test("a pending id that does not belong to the displayed process cannot submit", async () => {
  vi.spyOn(api, "get").mockResolvedValue(empty);
  const post = vi.spyOn(api, "post").mockResolvedValue(undefined);
  render(chat("pending-81"));
  await act(async () => {});
  send("wrong process");
  fireEvent.keyDown(box(), { key: "Enter" });
  expect(button()).toBeDisabled();
  expect(box()).toHaveValue("wrong process");
  expect(post).not.toHaveBeenCalled();
});

test.each(["/model ", "/status", "/new", "/resume"])("a first %s opens the terminal once, after the server has accepted the command", async (command) => {
  vi.spyOn(api, "get").mockImplementation(async (url) => url.endsWith("/commands") ? [] : empty);
  let finish!: () => void;
  const post = vi.spyOn(api, "post").mockReturnValue(new Promise<void>((resolve) => { finish = resolve; }));
  const view = render(chat("pending-80"));
  await act(async () => {});
  await act(async () => { send(command); });
  expect(props.onOpenTerminal).not.toHaveBeenCalled();
  await act(async () => finish());
  await act(async () => view.rerender(chat("pending-80")));
  expect(props.onOpenTerminal).toHaveBeenCalledOnce();
  expect(post).toHaveBeenCalledOnce();
});

test.each(["/work/image.png", "/plan review changes", "/status\nnext", "/custom"])("a path or prompt (%s) stays in chat with a way to inspect the CLI", async (prompt) => {
  vi.spyOn(api, "get").mockImplementation(async (url) => url.endsWith("/commands") ? [] : empty);
  vi.spyOn(api, "post").mockResolvedValue(undefined);
  render(chat("pending-80"));
  await act(async () => {});
  await act(async () => { send(prompt); });
  expect(props.onOpenTerminal).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole("button", { name: "터미널에서 확인" }));
  expect(props.onOpenTerminal).toHaveBeenCalledOnce();
});

test.each(["refused", "new draft", "different chat", "disconnected"])("a pending command cannot steal focus after %s", async (reason) => {
  vi.spyOn(api, "get").mockImplementation(async (url) => url.endsWith("/commands") ? [] : empty);
  let finish!: () => void;
  vi.spyOn(api, "post").mockReturnValue(new Promise<void>((resolve, reject) => {
    finish = () => reason === "refused" ? reject(new Error("unavailable")) : resolve();
  }));
  const view = render(chat("pending-80"));
  await act(async () => {});
  await act(async () => { send("/model"); });
  if (reason === "new draft") type("working");
  if (reason === "different chat") await act(async () => view.rerender(chat()));
  if (reason === "disconnected") socket.abort();
  await act(async () => finish());
  expect(props.onOpenTerminal).not.toHaveBeenCalled();
  if (reason === "new draft") expect(box()).toHaveValue("working");
  if (reason === "refused") expect(box()).toHaveValue("/model");
});

test.each(["directly", "after reset"])("a neighbouring terminal cannot take the next keystroke when Codex attaches %s", async (when) => {
  vi.useFakeTimers();
  vi.stubGlobal("matchMedia", () => ({ matches: true }));
  vi.spyOn(api, "get").mockResolvedValue(empty);
  const post = vi.spyOn(api, "post").mockResolvedValue(undefined);
  const view = render(chat("pending-80"));
  await act(async () => {});
  const terminal = document.createElement("div");
  terminal.tabIndex = -1;
  document.body.append(terminal);
  const remove = addTaker({ field: terminal, wanted: () => true, take: () => terminal.focus(), lead() {} });
  try {
    box().focus();
    type("first");
    await act(async () => { fireEvent.keyDown(box(), { key: "Enter" }); });
    type("second");
    if (when === "after reset") {
      const [, receive] = client.onConversation.mock.calls.at(-1)!;
      await act(async () => receive([], true, "recorded"));
      expect(box()).toHaveFocus();
    }
    await act(async () => view.rerender(chat("recorded")));
    fireEvent.keyDown(document.activeElement!, { key: "a" });
    expect(terminal).not.toHaveFocus();
    expect(box()).toHaveFocus();
    expect(box()).toHaveValue("");
    expect(restore()).toBeVisible();
    expect(post).toHaveBeenCalledOnce();
  } finally {
    remove();
    terminal.remove();
    vi.clearAllTimers();
  }
});

test.each(["other field", "other process", "other pane", "lost connection", "another thread"])("Codex does not claim focus after %s", async (reason) => {
  vi.spyOn(api, "get").mockResolvedValue(empty);
  const view = render(chat(reason === "another thread" ? "one" : "pending-80"));
  await act(async () => {});
  box().focus();
  const elsewhere = document.createElement("button");
  document.body.append(elsewhere);
  try {
    if (reason === "other field") elsewhere.focus();
    if (reason === "lost connection") socket.abort();
    const pane = reason === "other pane" ? "%35" : props.pane;
    const processId = reason === "other process" ? "81" : props.processId;
    await act(async () => view.rerender(
      <Seen.Provider value={true}><Conversation {...props} pane={pane} processId={processId} sessionId="recorded" /></Seen.Provider>,
    ));
    expect(box()).not.toHaveFocus();
    if (reason === "other field") expect(elsewhere).toHaveFocus();
  } finally {
    elsewhere.remove();
  }
});

test("a second pending send stays editable both during and after the first POST, even if /new went unseen", async () => {
  vi.spyOn(api, "get").mockResolvedValue(empty);
  let finish!: () => void;
  const post = vi.spyOn(api, "post").mockReturnValueOnce(new Promise<void>((resolve) => { finish = resolve; })).mockResolvedValue(undefined);
  const view = render(chat("pending-80"));
  await act(async () => {});
  await act(async () => { send("first"); });
  type("second");
  expect(button()).toBeDisabled();
  fireEvent.keyDown(box(), { key: "Enter" });
  expect(box()).toHaveValue("second");
  await act(async () => finish());
  await act(async () => view.rerender(chat("pending-80")));
  expect(button()).toBeDisabled();
  fireEvent.click(button());
  fireEvent.keyDown(box(), { key: "Enter" });
  expect(box()).toHaveValue("second");
  await act(async () => view.rerender(chat("new-thread")));
  expect(box()).toHaveValue("");
  vi.spyOn(window, "confirm").mockReturnValue(true);
  fireEvent.click(restore());
  expect(box()).toHaveValue("second");
  expect(post).toHaveBeenCalledExactlyOnceWith("/api/panes/%2534/message", { kind: "codex", session_id: "pending-80", process_id: "80", text: "first" });
  expect(Object.keys(localStorage)).toEqual(["labdeck.draft.%34.codex.new-thread"]);
});

test("a pending refusal returns the text before later edits and permits a manual retry", async () => {
  vi.spyOn(api, "get").mockResolvedValue(empty);
  let fail!: (e: Error) => void;
  const post = vi.spyOn(api, "post").mockReturnValueOnce(new Promise<void>((_, reject) => { fail = reject; })).mockResolvedValue(undefined);
  render(chat("pending-80"));
  await act(async () => {});
  await act(async () => { send("first"); });
  type("later");
  await act(async () => fail(new Error("refused")));
  expect(box()).toHaveValue("first\nlater");
  expect(button()).toBeEnabled();
  expect(post).toHaveBeenCalledTimes(1);
  await act(async () => { fireEvent.click(button()); });
  expect(post).toHaveBeenCalledTimes(2);
});

test("a late refusal after a hidden prompt is recoverable without touching a new draft", async () => {
  vi.spyOn(api, "get").mockResolvedValue(empty);
  let fail!: (e: Error) => void;
  const post = vi.spyOn(api, "post").mockReturnValueOnce(new Promise<void>((_, reject) => { fail = reject; }));
  const view = render(chat("pending-80"));
  await act(async () => {});
  await act(async () => { send("first"); });
  view.rerender(chat("pending-80", false));
  await act(async () => view.rerender(chat("pending-80")));
  expect(screen.queryByText(/이전 Codex 초안/)).toBeNull();
  type("other");
  expect(button()).toBeDisabled();
  await act(async () => fail(new Error("no")));
  expect(box()).toHaveValue("other");
  type("");
  vi.spyOn(window, "confirm").mockReturnValue(true);
  fireEvent.click(restore());
  expect(box()).toHaveValue("first");
  expect(post).toHaveBeenCalledTimes(1);
});

test("pending draft recovery survives a remount and a storage failure without a process-wide assignment", async () => {
  vi.spyOn(api, "get").mockResolvedValue(empty);
  const storage = vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => { throw new Error("quota"); });
  const view = render(chat("pending-80"));
  await act(async () => {});
  type("local only");
  view.unmount();
  const other = render(chat("pending-80"));
  await act(async () => {});
  expect(box()).toHaveValue("");
  expect(restore()).toBeEnabled();
  await act(async () => other.rerender(chat("quota-one")));
  expect(box()).toHaveValue("");
  storage.mockRestore();
  vi.spyOn(window, "confirm").mockReturnValue(true);
  fireEvent.click(restore());
  expect(box()).toHaveValue("local only");
  await act(async () => other.rerender(chat("pending-80")));
  expect(box()).toHaveValue("");
  expect(screen.queryByText(/이전 Codex 초안/)).toBeNull();
});

test("late attachments return only to the original pending draft", async () => {
  vi.spyOn(api, "get").mockResolvedValue(empty);
  let complete!: (response: Response) => void;
  vi.stubGlobal("fetch", vi.fn(() => new Promise<Response>((done) => { complete = done; })));
  const view = render(chat("pending-80"));
  await act(async () => {});
  fireEvent.change(document.querySelector("input[type=file]")!, { target: { files: [new File(["x"], "sample.png")] } });
  await act(async () => view.rerender(chat("another")));
  expect(screen.queryByText(/이전 Codex 초안/)).toBeNull();
  await act(async () => complete(new Response(JSON.stringify({ path: "/uploads/sample.png" }))));
  expect(box()).toHaveValue("");
  vi.spyOn(window, "confirm").mockReturnValue(true);
  fireEvent.click(restore());
  expect(box()).toHaveValue("/uploads/sample.png");
});

test.each(["hide", "tab", "disconnect", "replace", "process", "unmount"])("queued writes stop on %s and preserve the addressed thread", async (gap) => {
  vi.spyOn(api, "get").mockResolvedValue(page);
  let finish!: () => void;
  const post = vi.spyOn(api, "post").mockReturnValueOnce(new Promise<void>((resolve) => { finish = resolve; })).mockResolvedValue(undefined);
  const view = render(chat());
  await act(async () => {});
  await act(async () => { send("first"); });
  send("queued");
  type("later");
  if (gap === "hide") view.rerender(chat("one", false));
  if (gap === "tab") {
    vi.spyOn(document, "visibilityState", "get").mockReturnValue("hidden");
    fireEvent(document, new Event("visibilitychange"));
  }
  if (gap === "disconnect") act(() => socket.abort()); // even before React sees the disconnect
  if (gap === "replace") await act(async () => view.rerender(chat("two")));
  if (gap === "process") await act(async () => view.rerender(
    <Seen.Provider value={true}><Conversation {...props} sessionId="one" processId="81" /></Seen.Provider>,
  ));
  if (gap === "unmount") view.unmount();
  expect(localStorage.getItem("labdeck.draft.%34.codex.one")).toBe(JSON.stringify("queued\nlater"));
  await act(async () => finish());
  expect(post).toHaveBeenCalledExactlyOnceWith("/api/panes/%2534/message", { kind: "codex", session_id: "one", process_id: "80", text: "first" });
  expect(localStorage.getItem("labdeck.draft.%34.codex.one")).toBe(JSON.stringify("queued\nlater"));
  if (gap === "replace") expect(box()).toHaveValue("");
});

test("a Codex thread without a current process can be read but cannot receive input", async () => {
  vi.spyOn(api, "get").mockResolvedValue(empty);
  const post = vi.spyOn(api, "post").mockResolvedValue(undefined);
  render(<Conversation {...props} sessionId="one" processId={undefined} />);
  await act(async () => {});
  send("old snapshot");
  expect(button()).toBeDisabled();
  expect(box()).toHaveValue("old snapshot");
  expect(post).not.toHaveBeenCalled();
});

test("the first read must succeed, and an explicit refresh never submits or replaces a real draft", async () => {
  vi.spyOn(api, "get")
    .mockRejectedValueOnce(new Error("offline"))
    .mockResolvedValueOnce({ ...empty, available: false })
    .mockResolvedValueOnce(page);
  const post = vi.spyOn(api, "post").mockResolvedValue(undefined);
  render(chat());
  await act(async () => {});
  send("first");
  expect(button()).toBeDisabled();
  const retry = () => act(async () => { fireEvent.click(screen.getByRole("button", { name: "대화 다시 확인" })); });
  await retry();
  expect(button()).toBeDisabled();
  await retry();
  expect(button()).toBeEnabled();
  expect(box()).toHaveValue("first");
  expect(post).not.toHaveBeenCalled();
});

test("reconnection requires a fresh snapshot and a successful read before the next send", async () => {
  let finish!: (page: Page) => void;
  const get = vi.spyOn(api, "get").mockResolvedValueOnce(page).mockReturnValueOnce(new Promise<Page>((done) => { finish = done; }));
  const post = vi.spyOn(api, "post").mockResolvedValue(undefined);
  const view = render(chat());
  await act(async () => {});
  type("draft");
  connected = false;
  listed = false;
  socket.abort();
  view.rerender(chat());
  expect(button()).toBeDisabled();
  socket = new AbortController();
  connected = true;
  view.rerender(chat());
  expect(button()).toBeDisabled();
  fireEvent.keyDown(box(), { key: "Enter" });
  expect(get).toHaveBeenCalledTimes(1);
  listed = true;
  view.rerender(chat());
  fireEvent.click(button());
  expect(box()).toHaveValue("draft");
  expect(post).not.toHaveBeenCalled();
  await act(async () => finish(page));
  expect(button()).toBeEnabled();
  await act(async () => { fireEvent.click(button()); });
  expect(post).toHaveBeenCalledOnce();
});

test("a disconnected pending draft is not reused after the first new snapshot", async () => {
  connected = false;
  listed = false;
  const get = vi.spyOn(api, "get").mockResolvedValue(empty);
  const post = vi.spyOn(api, "post").mockResolvedValue(undefined);
  const view = render(chat("pending-80"));
  send("offline");
  expect(box()).toHaveValue("offline");
  connected = true;
  view.rerender(chat("pending-80"));
  fireEvent.keyDown(box(), { key: "Enter" });
  expect(button()).toBeDisabled();
  expect(get).not.toHaveBeenCalled();
  listed = true;
  await act(async () => view.rerender(chat("pending-80")));
  expect(box()).toHaveValue("");
  expect(restore()).toBeEnabled();
  expect(post).not.toHaveBeenCalled();
});
