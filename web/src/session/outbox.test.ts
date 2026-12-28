import { beforeEach, describe, expect, it, vi } from "vitest";
import type { Item } from "../api";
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

  it("a slash command is read back with its arguments", () => {
    expect(claims([sent("s", "/model  opus ")], [user("u1", "/model opus")])).toEqual([["u1", "s"]]);
  });

  it("an equal message from before the send is not the one sent", () => {
    const items = [user("u1", "계속"), user("u2", "계속해")];
    expect(claims([sent("s", "계속", "u2")], items)).toEqual([]);
    expect(claims([sent("s", "계속", "u2")], [...items, user("u3", "계속")])).toEqual([["u3", "s"]]);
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

  it("sends one after another, in the order sent", async () => {
    outbox.send(name(), "one", null);
    outbox.send(name(), "two", null);
    await tick();
    expect(posts.map((p) => p.text)).toEqual(["one"]);
    expect(outbox.list(name()).map((e) => e.text)).toEqual(["one", "two"]);
    posts[0].done(true);
    await vi.waitFor(() => expect(posts.map((p) => p.text)).toEqual(["one", "two"]));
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
    outbox.taken(name(), match(outbox.list(name()), [user("u1", "one")]).claimed);
    expect(entry.text).toBe("one");
    expect(outbox.list(name())).toEqual([]);
    expect(localStorage.getItem(`labdeck.sent.${name()}`)).toBeNull();
  });

  it("what never shows is dropped if it was taken, and given back if that is unknown", async () => {
    // Left by a page that went away while the message was on its way.
    localStorage.setItem(`labdeck.sent.${name()}`, JSON.stringify([sent("old", "/status"), { ...sent("lost", "half sent"), posted: false }]));
    outbox.send(name(), "on its way", null);
    outbox.expire(name());
    expect(outbox.list(name()).map((e) => e.text)).toEqual(["on its way"]);
    expect(JSON.parse(localStorage.getItem(`labdeck.draft.${name()}`)!)).toBe("half sent");
    expect(outbox.error(name())).not.toBe("");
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

  it("another session drops the slash commands sent before it", () => {
    localStorage.setItem(`labdeck.sent.${name()}`, JSON.stringify([sent("c", "/clear"), sent("m", "hello")]));
    outbox.dropCommands(name());
    expect(outbox.list(name()).map((e) => e.text)).toEqual(["hello"]);
  });
});
