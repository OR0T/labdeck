import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Item } from "../api";
import { draftText, mailbox, previousDrafts } from "./destination";
import { match, outbox, type Sent } from "./outbox";

const user = (id: string, text: string): Item => ({ id, ts: null, kind: "user", text });
const sent = (id: string, text: string, after: string | null = null, skip: string[] = []): Sent => ({ id, text, after, skip, posted: true });
const claims = (entries: Sent[], items: Item[]) => [...match(entries, items).claimed];

describe("match", () => {
  it("takes the message as the transcript gives it: other line ends, trailing space, tabs", () => {
    expect(claims([sent("s", "one\r\n\ttwo  \n")], [user("u1", "one\n    two")])).toEqual([["u1", "s"]]);
  });

  it("a picture's path may have become Claude Code's mark for it", () => {
    expect(claims([sent("s", "look\n/home/me/.cache/a-1.png")], [user("u1", "look\n[Image #1]")])).toEqual([["u1", "s"]]);
  });

  it("an uncertain request is only reconciled by the exact message, including attachments and spacing", () => {
    const entry = { ...sent("s", "look\n/attachments/a.png", "old"), posted: false, dispatched: true };
    const old = user("old", "look\n/attachments/a.png");
    for (const text of ["look", "look\n/attachments/b.png", "look\n[Image #1]", "look /attachments/a.png"]) {
      expect(claims([entry], [old, user("later", text)])).toEqual([]);
    }
    expect(claims([entry], [old, user("later", entry.text)])).toEqual([["later", "s"]]);
  });

  it("two different image URLs or server paths must not collapse into one message", () => {
    for (const prefix of ["https://example.test/", "/attachments/"]) {
      expect(claims([sent("s", prefix + "a.png")], [user("u1", prefix + "b.png")])).toEqual([]);
    }
  });

  it("a slash command is read back with its arguments", () => {
    expect(claims([sent("s", "/model  opus ")], [user("u1", "/model opus")])).toEqual([["u1", "s"]]);
  });

  it("an equal message from before the send is not the one sent", () => {
    const items = [user("u1", "계속"), user("u2", "계속해")];
    expect(claims([sent("s", "계속", "u2")], items)).toEqual([]);
    expect(claims([sent("s", "계속", "u2")], [...items, user("u3", "계속")])).toEqual([["u3", "s"]]);
  });

  it("requires a confirmed POST and its transcript boundary before matching", () => {
    const entry = sent("s", "same", "u0");
    const items = [user("u0", "before"), user("u1", "same")];
    expect(claims([{ ...entry, posted: false }], items)).toEqual([]);
    expect(claims([entry], items.slice(1))).toEqual([]);
    expect(claims([entry], items)).toEqual([["u1", "s"]]);
  });

  it("two equal messages are two, taken in order", () => {
    const two = [sent("a", "네"), sent("b", "네")];
    const once = match(two, [user("u1", "네")]);
    expect([...once.claimed]).toEqual([["u1", "a"]]);
    expect(once.left.map((e) => e.id)).toEqual(["b"]);
    expect(claims(two, [user("u1", "네"), user("u2", "네")])).toEqual([["u1", "a"], ["u2", "b"]]);
    expect(claims([sent("b", "네", null, ["u1"])], [user("u1", "네")])).toEqual([]);
  });

  it("only what the reader typed counts", () => {
    expect(claims([sent("s", "네")], [{ id: "a", ts: null, kind: "assistant", text: "네" }])).toEqual([]);
  });
});

describe("outbox", () => {
  let posts: { text: string; done: (ok: boolean) => void }[];
  let pane = 0;
  beforeEach(() => {
    localStorage.clear();
    posts = [];
    pane += 1;
    vi.stubGlobal(
      "fetch",
      vi.fn(
        (_url: string, init: RequestInit) =>
          new Promise<Response>((resolve) => {
            posts.push({
              text: (JSON.parse(init.body as string) as { text: string }).text,
              done: (ok) => resolve(ok ? new Response(null, { status: 204 }) : new Response(JSON.stringify({ error: "needs_terminal", message: "터미널에서 답해 주세요." }), { status: 409 })),
            });
          }),
      ),
    );
  });
  const name = () => `%${pane}`;
  const tick = () => new Promise((r) => setTimeout(r, 0));

  afterEach(() => {
    vi.restoreAllMocks();
    vi.unstubAllGlobals();
  });

  it("sends one after another, in the order sent", async () => {
    outbox.send(name(), "one", null);
    outbox.send(name(), "two", null);
    await tick();
    expect(posts.map((p) => p.text)).toEqual(["one"]);
    expect(outbox.list(name()).map((e) => e.text)).toEqual(["one", "two"]);
    posts[0].done(true);
    await vi.waitFor(() => expect(posts.map((p) => p.text)).toEqual(["one", "two"]));
    posts[1].done(true);
    await tick();
  });

  it("does not remove a queued message on an old echo or a command reset before a refusal", async () => {
    outbox.send(name(), "one", null);
    outbox.send(name(), "two", null);
    outbox.send(name(), "/new", null);
    await tick();
    outbox.taken(name(), match(outbox.list(name()), [user("u1", "two")]).claimed);
    outbox.dropCommands(name());
    posts[0].done(false);
    await tick();
    expect(posts.map((p) => p.text)).toEqual(["one"]);
    expect(draftText(name())).toBe("one\ntwo\n/new");
    expect(outbox.list(name())).toEqual([]);
  });

  it("after reload, only a dispatched request can be reconciled with a later transcript", async () => {
    const lastItem = { current: "u0" };
    const address = { pane: name(), target: { kind: "claude" as const, session_id: "thread" }, lastItem };
    outbox.send(name(), "one", null, address);
    outbox.send(name(), "two", null, address);
    await tick();
    const items = [user("u0", "before"), user("u1", "one"), user("u2", "two")];
    expect(claims(outbox.list(name()), items)).toEqual([]);
    const saved: Sent[] = JSON.parse(localStorage.getItem(`labdeck.sent.${name()}`)!);
    expect(saved[0].after).toBe("u0");
    expect(saved[0].posted).toBe(false);
    // Finish the original queue. The next load sees only the saved snapshot.
    posts[0].done(false);
    await tick();
    expect(claims(saved, items.slice(1))).toEqual([]);
    expect(claims(saved, items)).toEqual([["u1", saved[0].id]]);
  });

  it("measures the boundary again just before dispatching a queued write", async () => {
    const lastItem = { current: "u0" };
    const address = { pane: name(), target: { kind: "claude" as const, session_id: "thread" }, lastItem };
    outbox.send(name(), "first", lastItem.current, address);
    outbox.send(name(), "same", lastItem.current, address);
    await tick();
    lastItem.current = "u1";
    posts[0].done(true);
    await tick();
    posts[1].done(true);
    await tick();
    const saved = outbox.list(name());
    expect(saved[1].after).toBe("u1");
    const history = [user("u0", "old"), user("u1", "same")];
    expect(claims(saved, history)).toEqual([]);
    expect(claims(saved, [...history, user("u2", "same")])).toEqual([["u2", saved[1].id]]);
  });

  it("rejects a second pending request synchronously, including one from another view", async () => {
    const target = { kind: "codex" as const, session_id: "pending-80" };
    const box = mailbox(name(), target);
    const other = mailbox(name(), target);
    const address = { pane: name(), target };
    const close = outbox.onBack(box, vi.fn());
    expect(outbox.send(box, "first", null, address)).toBe(true);
    expect(outbox.send(box, "second", null, address)).toBe(false);
    expect(outbox.send(other, "another", null, address)).toBe(false);
    await tick();
    expect(draftText(`${box}.unconfirmed`)).toBe("first");
    posts[0].done(true);
    await tick();
    expect(draftText(`${box}.unconfirmed`)).toBe("");
    expect(outbox.send(box, "later", null, address)).toBe(false);
    expect(outbox.send(other, "later in another view", null, address)).toBe(false);
    expect(posts).toHaveLength(1);
    close();
    expect(outbox.list(box)).toEqual([]);
  });

  it("releases persisted entries and errors only after the last editor closes", async () => {
    const leave = outbox.onBack(name(), vi.fn());
    const close = outbox.onBack(name(), vi.fn());
    outbox.send(name(), "first", null);
    await tick();
    posts[0].done(true);
    await tick();
    outbox.send(name(), "refused", null);
    await tick();
    posts[1].done(false);
    await tick();
    const kept = outbox.list(name());
    leave();
    expect(outbox.list(name())).toBe(kept);
    expect(outbox.error(name())).toBeTruthy();
    close();
    expect(outbox.error(name())).toBe("");
    expect(outbox.list(name())).not.toBe(kept);
    expect(outbox.list(name())).toEqual(kept);
  });

  it("returns a cancelled queue before the first response and prepends a late refusal once", async () => {
    const owner = new AbortController();
    const target = { kind: "claude" as const, session_id: "old" };
    const address = { pane: name(), target, signal: owner.signal };
    outbox.send(name(), "first", null, address);
    outbox.send(name(), "second", null, address);
    outbox.send(name(), "third", null, address);
    await tick();
    owner.abort();
    expect(draftText(name())).toBe("second\nthird");
    expect(outbox.list(name()).map((entry) => entry.text)).toEqual(["first"]);
    posts[0].done(false);
    await tick();
    expect(posts).toHaveLength(1);
    expect(outbox.list(name())).toEqual([]);
    expect(draftText(name())).toBe("first\nsecond\nthird");
  });

  it("cancels even the head before dispatch if the view is already gone", async () => {
    const owner = new AbortController();
    const target = { kind: "codex" as const, session_id: "pending-80" };
    const box = mailbox(name(), target);
    const address = { pane: name(), target, signal: owner.signal };
    outbox.send(box, "cancelled", null, address);
    owner.abort();
    await tick();
    expect(draftText(box)).toBe("cancelled");
    expect(draftText(`${box}.unconfirmed`)).toBe("");
    expect(posts).toHaveLength(0);
    expect(outbox.send(box, "again", null, address)).toBe(false);
  });

  it("keeps the first recovery copy if a late refusal cannot be saved to the draft", async () => {
    const target = { kind: "codex" as const, session_id: "pending-80" };
    const box = mailbox(name(), target);
    outbox.send(box, "first", null, { pane: name(), target });
    await tick();
    localStorage.setItem(`labdeck.draft.${box}`, JSON.stringify("later"));
    vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => { throw new Error("quota"); });
    posts[0].done(false);
    await tick();
    expect(draftText(box)).toBe("first\nlater");
    expect(JSON.parse(localStorage.getItem(`labdeck.draft.${box}.unconfirmed`)!)).toMatchObject({ text: "first" });
    expect(localStorage.getItem(`labdeck.draft.${box}`)).toBe(JSON.stringify("later"));
  });

  it("does not retain posted session commands after closing before their replies", async () => {
    const addresses = Array.from({ length: 20 }, (_, i) => `${name()}.codex.${i}`);
    for (const address of addresses) {
      const close = outbox.onBack(address, vi.fn());
      outbox.send(address, "/new", null);
      close();
    }
    await tick();
    expect(posts).toHaveLength(addresses.length);
    for (const post of posts) post.done(true);
    await tick();
    for (const address of addresses) {
      expect(outbox.list(address)).toEqual([]);
      expect(localStorage.getItem(`labdeck.sent.${address}`)).toBeNull();
    }
  });

  it("does not evict the only copy of a message after a failed storage write", async () => {
    vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => { throw new Error("quota"); });
    const close = outbox.onBack(name(), vi.fn());
    outbox.send(name(), "not persisted", null);
    await tick();
    posts[0].done(true);
    await tick();
    close();
    expect(outbox.list(name())).toMatchObject([{ text: "not persisted", posted: true }]);
    outbox.expire(name());
  });

  it("a refused message and those waiting behind it go back, in order, and are not sent", async () => {
    const back: string[] = [];
    const stop = outbox.onBack(name(), (text) => back.push(text));
    outbox.send(name(), "one", null);
    outbox.send(name(), "two", null);
    await tick();
    posts[0].done(false);
    await vi.waitFor(() => expect(back).toEqual(["one\ntwo"]));
    expect(outbox.list(name())).toEqual([]);
    expect(outbox.error(name())).toBe("터미널에서 답해 주세요.");
    expect(posts).toHaveLength(1);
    stop();
    // The next one is sent as usual.
    outbox.send(name(), "three", null);
    await vi.waitFor(() => expect(posts).toHaveLength(2));
    expect(outbox.error(name())).toBe("");
    posts[1].done(true);
    await tick();
  });

  it("a round trip through the page cache cannot revive waiting sends", async () => {
    outbox.send(name(), "first", null);
    outbox.send(name(), "second", null);
    await tick();
    window.dispatchEvent(new Event("pagehide"));
    window.dispatchEvent(new Event("pageshow"));
    expect(draftText(name())).toBe("second");
    posts[0].done(true);
    await tick();
    expect(posts).toHaveLength(1);
    expect(outbox.list(name())).toMatchObject([{ text: "first", posted: true }]);
  });

  it.each([0, 200, 408, 504])("an uncertain reply (%i) only returns the unsent tail and still reconciles the head", async (status) => {
    if (status) vi.mocked(fetch).mockResolvedValueOnce(new Response("truncated", { status }));
    else vi.mocked(fetch).mockRejectedValueOnce(new TypeError("lost response"));
    outbox.send(name(), "maybe sent", "u0");
    outbox.send(name(), "second", "u0");
    outbox.send(name(), "third", "u0");
    localStorage.setItem(`labdeck.draft.${name()}`, JSON.stringify("new draft"));
    await tick();
    expect(fetch).toHaveBeenCalledOnce();
    expect(draftText(name())).toBe("second\nthird\nnew draft");
    const entries = outbox.list(name());
    expect(entries).toMatchObject([{ text: "maybe sent", posted: false, dispatched: true }]);
    const { claimed } = match(entries, [user("u0", "before"), user("u1", "maybe sent")]);
    expect(claimed.get("u1")).toBe(entries[0].id);
    outbox.taken(name(), claimed);
    expect(outbox.list(name())).toEqual([]);
    expect(draftText(name())).toBe("second\nthird\nnew draft");
  });

  it("a page going away does not take its broken request for a refusal", async () => {
    vi.stubGlobal("fetch", vi.fn(() => new Promise((_done, fail) => posts.push({ text: "", done: () => fail(new TypeError("gone")) }))));
    outbox.send(name(), "one", null);
    await tick();
    window.dispatchEvent(new Event("pagehide"));
    posts[0].done(false);
    await new Promise((r) => setTimeout(r, 1100));
    window.dispatchEvent(new Event("pageshow"));
    expect(outbox.list(name())).toMatchObject([{ text: "one", posted: false }]);
    expect(localStorage.getItem(`labdeck.draft.${name()}`)).toBeNull();
  });

  it("with no box on screen the text goes into the draft kept, in front of what is there", async () => {
    localStorage.setItem(`labdeck.draft.${name()}`, JSON.stringify("typed since"));
    outbox.send(name(), "one", null);
    await tick();
    posts[0].done(false);
    await vi.waitFor(() => expect(JSON.parse(localStorage.getItem(`labdeck.draft.${name()}`)!)).toBe("one\ntyped since"));
  });

  it("is kept on the device until the transcript has it", async () => {
    outbox.send(name(), "one", "u0");
    expect(JSON.parse(localStorage.getItem(`labdeck.sent.${name()}`)!)).toMatchObject([{ text: "one", after: "u0", posted: false }]);
    await tick();
    posts[0].done(true);
    await vi.waitFor(() => expect(outbox.list(name())[0].posted).toBe(true));
    const [entry] = outbox.list(name());
    outbox.taken(name(), match(outbox.list(name()), [user("u0", "before"), user("u1", "one")]).claimed);
    expect(entry.text).toBe("one");
    expect(outbox.list(name())).toEqual([]);
    expect(localStorage.getItem(`labdeck.sent.${name()}`)).toBeNull();
  });

  it("expiry drops accepted messages but keeps unknown ones for explicit recovery, apart from live sends", async () => {
    // Left by a page that went away while the message was on its way.
    localStorage.setItem(`labdeck.sent.${name()}`, JSON.stringify([sent("old", "/status"), { ...sent("lost", "half sent"), posted: false }]));
    outbox.send(name(), "on its way", null);
    outbox.expire(name());
    const entries = outbox.list(name());
    expect(match(entries, []).left.map((e) => e.text)).toEqual(["on its way"]);
    expect(entries.map((e) => e.id)).not.toContain("old");
    expect(outbox.interrupted(name(), entries).map((item) => item.read())).toEqual(["half sent"]);
    expect(draftText(name())).toBe("");
    expect(JSON.parse(localStorage.getItem(`labdeck.sent.${name()}`)!)).toContainEqual(expect.objectContaining({ id: "lost", text: "half sent" }));
    expect(outbox.error(name())).not.toBe("");
    await tick();
    posts[0].done(true);
    await tick();
  });

  it("too far back to be found, what the server took is let go and the rest is kept", () => {
    localStorage.setItem(`labdeck.sent.${name()}`, JSON.stringify([sent("taken", "one"), { ...sent("unknown", "two"), posted: false }]));
    outbox.forget(name(), outbox.list(name()));
    expect(outbox.list(name()).map((e) => e.id)).toEqual(["unknown"]);
  });

  it("what another tab of the browser is sending is left to that tab", () => {
    expect(outbox.list(name())).toEqual([]);
    localStorage.setItem(`labdeck.sent.${name()}`, JSON.stringify([{ ...sent("other", "/compact"), posted: false }]));
    expect(outbox.list(name())).toEqual([]);
    outbox.expire(name());
    expect(localStorage.getItem(`labdeck.draft.${name()}`)).toBeNull();
  });

  it("a newly opened editor leaves another tab's POST intact while reconciling this tab's interrupted POST", async () => {
    const key = `labdeck.sent.${name()}`;
    outbox.send(name(), "same", null);
    await tick();
    const [mine]: Sent[] = JSON.parse(localStorage.getItem(key)!);
    expect(mine.dispatched).toBe(true);
    expect(mine.tab).toBeTruthy();
    posts[0].done(true);
    await tick(); // The queue and its cached snapshot have been released.
    const other = { ...mine, id: "other", tab: "another-tab" };
    const legacy = sent("legacy", "earlier");
    localStorage.setItem(key, JSON.stringify([other, mine, legacy]));
    const close = outbox.onBack(name(), vi.fn());
    const loaded = outbox.list(name());
    expect(loaded).toEqual([mine, legacy]);
    const { claimed } = match(loaded, [user("u0", "earlier"), user("u1", "same")]);
    expect(claimed.get("u0")).toBe(legacy.id);
    expect(claimed.get("u1")).toBe(mine.id);
    outbox.taken(name(), claimed);
    outbox.dropCommands(name());
    close();
    expect(outbox.list(name())).toEqual([]);
    outbox.expire(name());
    expect(draftText(name())).toBe("");
    expect(JSON.parse(localStorage.getItem(key)!)).toEqual([other]);
    expect(posts).toHaveLength(1);
  });

  it("cannot start a pending send with a recovery copy visible to other tabs", async () => {
    const target = { kind: "codex" as const, session_id: "pending-80" };
    const box = mailbox(name(), target);
    vi.stubGlobal("sessionStorage", { getItem() { throw new Error("blocked"); } });
    expect(outbox.send(box, "first", null, { pane: name(), target })).toBe(false);
    await tick();
    expect(fetch).not.toHaveBeenCalled();
    expect(localStorage.getItem(`labdeck.draft.${box}.unconfirmed`)).toBeNull();
    expect(outbox.list(box)).toEqual([]);
  });

  it("does not offer the unconfirmed text of a pending POST from a different tab", async () => {
    const target = { kind: "codex" as const, session_id: "pending-80" };
    const box = mailbox(name(), target);
    outbox.send(box, "first", null, { pane: name(), target });
    await tick();
    const unconfirmed = `${box}.unconfirmed`;
    expect(draftText(unconfirmed)).toBe("first");
    const original = window.sessionStorage;
    vi.stubGlobal("sessionStorage", { getItem: () => "another-tab" });
    expect(previousDrafts(name(), "80", "current")).not.toContain(unconfirmed);
    vi.stubGlobal("sessionStorage", original);
    expect(draftText(unconfirmed)).toBe("first");
    posts[0].done(true);
    await tick();
  });

  it("another session drops the slash commands sent before it", () => {
    localStorage.setItem(`labdeck.sent.${name()}`, JSON.stringify([sent("c", "/clear"), sent("m", "hello"), sent("p", "/uploads/file.png")]));
    outbox.dropCommands(name());
    expect(outbox.list(name()).map((e) => e.text)).toEqual(["hello", "/uploads/file.png"]);
  });
});
