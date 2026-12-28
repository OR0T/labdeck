import { describe, expect, it } from "vitest";
import type { Item, ItemPatch } from "../api";
import { addNewer, addOlder, emptyThread, renew } from "./thread";

const user = (id: string): Item => ({ id, ts: null, kind: "user", text: id });
const tool = (id: string): Item => ({ id, ts: null, kind: "tool", name: "Bash", summary: "", input: {}, result: null, diff: null });
const question = (id: string): Item => ({ id, ts: null, kind: "question", prompts: [], answered: false });
const patch = (id: string, text = "out"): ItemPatch => ({ id, patch: true, result: { text, truncated: false, error: false }, answered: true });
const ids = (items: Item[]) => items.map((i) => i.id);

describe("thread", () => {
  it("appends newer items and skips ones already shown", () => {
    let thread = addNewer(emptyThread(), [user("a"), user("b")]);
    thread = addNewer(thread, [user("b"), user("c")]);
    expect(ids(thread.items)).toEqual(["a", "b", "c"]);
  });

  it("does not put items from before the shown ones behind them", () => {
    const shown = addOlder(emptyThread(), [user("c"), user("d")]);
    const thread = addNewer(shown, [user("a"), tool("b"), patch("b"), user("c"), user("d"), user("e")]);
    expect(ids(thread.items)).toEqual(["c", "d", "e"]);
    expect(addOlder(thread, [user("a"), tool("b")]).items[1]).toMatchObject({ id: "b", result: { text: "out" } });
  });

  it("puts an older page in front, without repeats", () => {
    let thread = addNewer(emptyThread(), [user("c"), user("d")]);
    thread = addOlder(thread, [user("a"), user("b"), user("c")]);
    expect(ids(thread.items)).toEqual(["a", "b", "c", "d"]);
  });

  it("fills in a tool result that arrives later", () => {
    let thread = addNewer(emptyThread(), [tool("t")]);
    thread = addNewer(thread, [patch("t", "done")]);
    expect(thread.items[0]).toMatchObject({ kind: "tool", result: { text: "done" } });
    expect(thread.waiting.size).toBe(0);
  });

  it("marks a question answered", () => {
    let thread = addNewer(emptyThread(), [question("q")]);
    thread = addNewer(thread, [patch("q")]);
    expect(thread.items[0]).toMatchObject({ kind: "question", answered: true });
  });

  it("keeps a result whose tool is on an older page until that page loads", () => {
    let thread = addOlder(emptyThread(), [patch("t", "late"), user("z")]);
    expect(ids(thread.items)).toEqual(["z"]);
    expect(thread.waiting.has("t")).toBe(true);
    thread = addOlder(thread, [user("y"), tool("t")]);
    expect(ids(thread.items)).toEqual(["y", "t", "z"]);
    expect(thread.items[1]).toMatchObject({ result: { text: "late" } });
    expect(thread.waiting.size).toBe(0);
  });

  it("applies a result that comes in the same batch as its tool", () => {
    const thread = addNewer(emptyThread(), [tool("t"), patch("t")]);
    expect(thread.items[0]).toMatchObject({ result: { text: "out" } });
  });

  it("returns the same thread when nothing came", () => {
    const thread = addNewer(emptyThread(), [user("a")]);
    expect(addNewer(thread, [])).toBe(thread);
    expect(addNewer(thread, [user("a")])).toBe(thread);
  });

  it("caps unmatched patches so waiting does not grow unbounded", () => {
    let thread = emptyThread();
    const patches = Array.from({ length: 300 }, (_, i) => patch(`missing-${i}`));
    thread = addNewer(thread, patches);
    expect(thread.waiting.size).toBeLessThanOrEqual(256);
    expect(thread.waiting.has("missing-299")).toBe(true);
  });
});

describe("a talk read again after a break", () => {
  it("gets what came meanwhile, also the result of a tool that was running", () => {
    const done = { ...tool("t"), result: { text: "out", truncated: false, error: false } } as Item;
    const now = renew({ items: [user("a"), tool("t")], waiting: new Map() }, [done, user("b")]);
    expect(now?.items).toEqual([user("a"), done, user("b")]);
  });

  it("keeps results from before the last overlap but never appends rows from further back", () => {
    const now = renew({ items: [tool("t"), user("a")], waiting: new Map() },
      [user("older"), patch("t"), user("a"), user("b")]);
    expect(ids(now!.items)).toEqual(["t", "a", "b"]);
    expect(now?.items[0]).toMatchObject({ result: { text: "out" } });
  });

  it("is not joined to a page it does not meet", () => {
    expect(renew({ items: [user("a")], waiting: new Map() }, [user("x")])).toBeNull();
  });
});
