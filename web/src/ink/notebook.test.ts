import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Notes, Stroke } from "./model";
import { Notebook, type NotesIo } from "./notebook";

const stroke = (x: number): Stroke => ({ tool: "pen", colour: "#111", width: 0.002, points: [x, 0.1, x, 0.2] });
class Stale extends Error {}

let stored: Notes;
let saves: Notes[];
let fail: Error | null;
let io: NotesIo;
let book: Notebook;
/** What the device holds, by notebook, as papers/left.ts does it. */
let left: Record<string, string>;
let made = 0;

/** `io` with a place of its own on this device. */
function device(): NotesIo {
  const own = `n${++made}`;
  let taken: string[] = [];
  return {
    ...io,
    keep: (change) => {
      for (const key of change ? taken : [own, ...taken]) delete left[key];
      taken = [];
      if (change) left[own] = JSON.stringify(change);
    },
    kept: () => (taken = Object.keys(left)).map((key) => JSON.parse(left[key])),
  };
}

async function open(over: Partial<NotesIo> = {}): Promise<Notebook> {
  const next = new Notebook({ ...device(), ...over });
  await next.load();
  return next;
}

beforeEach(async () => {
  vi.useFakeTimers();
  stored = { version: 1, rev: 3, pages: { "1": [stroke(0.1)] } };
  saves = [];
  left = {};
  fail = null;
  io = {
    load: async () => structuredClone(stored),
    save: async (notes) => {
      if (fail) throw fail;
      if (notes.rev !== stored.rev) throw new Stale();
      saves.push(structuredClone(notes));
      // As the server does, which keeps the parts of a stroke in the order of their names.
      const kept = Object.entries(notes.pages).map(([page, strokes]) => [page, strokes.map((one) => Object.fromEntries(Object.entries(one).sort(([a], [b]) => (a < b ? -1 : 1))))]);
      stored = { version: 1, pages: structuredClone(Object.fromEntries(kept)), rev: notes.rev + 1, saves: [...(stored.saves ?? []), notes.save!] };
      return { rev: stored.rev };
    },
    stale: (error) => error instanceof Stale,
  };
  book = new Notebook(io);
  await book.load();
});
afterEach(() => {
  book.dispose();
  vi.useRealTimers();
});

it("keeps strokes by page and saves a moment after the last one", async () => {
  expect(book.page("1")).toHaveLength(1);
  expect(book.status).toBe("saved");
  book.add("1", stroke(0.2));
  book.add("2", stroke(0.3));
  expect(book.status).toBe("saving");
  expect(saves).toHaveLength(0);
  await vi.advanceTimersByTimeAsync(1000);
  expect(saves).toHaveLength(1);
  expect(saves[0].rev).toBe(3);
  expect(Object.keys(saves[0].pages)).toEqual(["1", "2"]);
  expect(book.status).toBe("saved");
});

it("undoes and redoes, and a new stroke ends what could be redone", () => {
  book.add("1", stroke(0.2));
  book.replace("1", []);
  expect(book.page("1")).toEqual([]);
  expect([book.canUndo, book.canRedo]).toEqual([true, false]);
  book.undo();
  expect(book.page("1")).toHaveLength(2);
  book.undo();
  expect(book.page("1")).toHaveLength(1);
  expect([book.canUndo, book.canRedo]).toEqual([false, true]);
  book.redo();
  expect(book.page("1")).toHaveLength(2);
  book.add("1", stroke(0.4));
  expect(book.canRedo).toBe(false);
});

it("tells its listeners of every change", () => {
  const heard = vi.fn();
  const stop = book.subscribe(heard);
  book.add("1", stroke(0.2));
  expect(heard).toHaveBeenCalled();
  stop();
  heard.mockClear();
  book.undo();
  expect(heard).not.toHaveBeenCalled();
});

it("puts what was written here on top of the other device's notes when they changed first", async () => {
  const mine = stroke(0.1);
  stored = { version: 1, rev: 9, pages: { "1": [mine, stroke(0.5), stroke(0.6)], "3": [stroke(0.9)] } };
  // Here, meanwhile: one stroke more on page 1, and the stroke both had is rubbed out.
  book.add("1", stroke(0.2));
  book.replace("1", [book.page("1")[1]]);
  book.add("2", stroke(0.3));
  await vi.advanceTimersByTimeAsync(1000);
  await vi.advanceTimersByTimeAsync(0);
  expect(book.replaced).toBe(true);
  expect(book.page("1").map((one) => one.points[0])).toEqual([0.5, 0.6, 0.2]);
  expect(book.page("2")).toHaveLength(1);
  expect(book.page("3")).toHaveLength(1);
  // And it is saved as the revision after theirs, with nothing left to undo into the old pages.
  expect(saves.at(-1)?.rev).toBe(9);
  expect(saves.at(-1)?.pages["1"]).toHaveLength(3);
  expect([book.status, book.canUndo]).toEqual(["saved", false]);
});

it("does not wait for a pause in the writing for longer than three seconds", async () => {
  for (let n = 0; n < 8; n++) {
    book.add("1", stroke(0.2 + n / 100));
    await vi.advanceTimersByTimeAsync(500);
  }
  expect(saves.length).toBeGreaterThanOrEqual(1);
  expect(saves[0].pages["1"].length).toBeLessThan(9);
});

it("saves what was written during a save even when it is closed meanwhile", async () => {
  let release = () => {};
  const save = io.save;
  io.save = async (notes, leaving) => {
    await new Promise<void>((done) => (release = done));
    return save(notes, leaving);
  };
  book.add("1", stroke(0.2));
  const first = book.flush();
  book.add("1", stroke(0.3));
  void book.flush(true);
  book.dispose();
  release();
  await first;
  await vi.advanceTimersByTimeAsync(0);
  release();
  await vi.advanceTimersByTimeAsync(0);
  expect(saves.at(-1)?.pages["1"]).toHaveLength(3);
});

it("forgets what could be undone when the notes are loaded", async () => {
  const early = new Notebook(io);
  early.add("1", stroke(0.2));
  await early.load();
  expect(early.canUndo).toBe(false);
  expect(early.page("1")).toHaveLength(1);
  early.dispose();
});

it("takes one drag of the eraser as one step", () => {
  book.add("1", stroke(0.2));
  book.add("1", stroke(0.3));
  const [a, b, c] = book.page("1");
  book.replace("1", [a, c]);
  book.replace("1", [c], true);
  book.replace("1", [], true);
  book.undo();
  expect(book.page("1")).toEqual([a, b, c]);
  book.redo();
  expect(book.page("1")).toEqual([]);
});

it("looks for another device's notes when the page is seen again", async () => {
  stored = { version: 1, rev: 9, pages: { "1": [stroke(0.5), stroke(0.6)] } };
  await book.back();
  expect(book.page("1")).toHaveLength(2);
  // Not while something here is still to be saved: that is settled by the save.
  book.add("1", stroke(0.7));
  stored = { version: 1, rev: 12, pages: {} };
  await book.back();
  expect(book.page("1")).toHaveLength(3);
});

it("says when a save failed and saves again when asked", async () => {
  fail = new Error("offline");
  book.add("1", stroke(0.2));
  await vi.advanceTimersByTimeAsync(1000);
  expect(book.status).toBe("failed");
  fail = null;
  await book.flush();
  expect(book.status).toBe("saved");
  expect(saves).toHaveLength(1);
});

it("saves at once when the page is being left", async () => {
  const kept: boolean[] = [];
  const save = io.save;
  io.save = (notes, leaving) => {
    kept.push(leaving);
    return save(notes, leaving);
  };
  book.add("1", stroke(0.2));
  await book.flush(true);
  expect(saves).toHaveLength(1);
  expect(kept).toEqual([true]);
});

it("brings what could not be saved back in the next notebook, once, with what others wrote meanwhile", async () => {
  book = await open();
  fail = new Error("away");
  book.add("1", stroke(0.5));
  book.replace("1", book.page("1").slice(1));
  await vi.advanceTimersByTimeAsync(1100);
  expect(book.status).toBe("failed");
  // The page is gone with its notebook; another device writes.
  fail = null;
  stored = { ...stored, rev: 4, pages: { "1": [stroke(0.1), stroke(0.9)] } };
  const next = await open();
  expect(next.page("1")).toEqual([stroke(0.9), stroke(0.5)]);
  await vi.advanceTimersByTimeAsync(10);
  expect(stored.pages["1"]).toEqual([stroke(0.9), stroke(0.5)]);
  expect(left).toEqual({});
});

it("knows a save that arrived though the page ended before it heard so: what was rubbed out since stays gone", async () => {
  book = await open();
  book.add("1", stroke(0.5));
  void book.flush(true);
  const held = { ...left };
  await vi.advanceTimersByTimeAsync(10);
  expect(left).toEqual({});
  expect(stored.pages["1"]).toEqual([stroke(0.1), stroke(0.5)]);
  // As the page that ended left it, while another device rubs the stroke out.
  left = held;
  stored = { ...stored, rev: stored.rev + 1, pages: { "1": [stroke(0.1)] } };
  const saved = saves.length;
  const next = await open();
  await vi.advanceTimersByTimeAsync(10);
  expect(next.page("1")).toEqual([stroke(0.1)]);
  expect(saves.length).toBe(saved);
  expect(left).toEqual({});
});

it("holds what was written during a save until that is saved as well", async () => {
  const answers: (() => void)[] = [];
  book = await open({ save: (notes) => new Promise((resolve, reject) => answers.push(() => io.save(notes, false).then(resolve, reject))) });
  book.add("1", stroke(0.5));
  void book.flush();
  book.add("1", stroke(0.6));
  void book.flush(true);
  answers[0]();
  await vi.advanceTimersByTimeAsync(10);
  // The second is on its way, and the page ends.
  expect(answers).toHaveLength(2);
  expect(stored.pages["1"]).toEqual([stroke(0.1), stroke(0.5)]);
  const next = await open();
  expect(next.page("1")).toEqual([stroke(0.1), stroke(0.5), stroke(0.6)]);
  await vi.advanceTimersByTimeAsync(10);
  expect(left).toEqual({});
});

it("leaves what another window of the paper could not save", async () => {
  book = await open();
  const other = await open();
  fail = new Error("away");
  book.add("1", stroke(0.5));
  await vi.advanceTimersByTimeAsync(1100);
  fail = null;
  other.add("1", stroke(0.7));
  await vi.advanceTimersByTimeAsync(1100);
  expect(stored.pages["1"]).toEqual([stroke(0.1), stroke(0.7)]);
  const next = await open();
  expect(next.page("1")).toEqual([stroke(0.1), stroke(0.7), stroke(0.5)]);
});

it("rubs out a stroke of its own also when another device wrote since", async () => {
  book.add("1", stroke(0.5));
  await book.flush();
  stored = { ...stored, rev: stored.rev + 1, pages: { "1": [...stored.pages["1"], stroke(0.9)] } };
  book.replace("1", [stroke(0.1)]);
  await book.flush();
  await vi.advanceTimersByTimeAsync(1100);
  expect(stored.pages["1"]).toEqual([stroke(0.1), stroke(0.9)]);
});

it("goes on trying to save after it was closed while the server was away", async () => {
  book.add("1", stroke(0.2));
  fail = new Error("offline");
  void book.flush(true);
  book.dispose();
  await vi.advanceTimersByTimeAsync(20_000);
  expect(saves).toHaveLength(0);
  fail = null;
  await vi.advanceTimersByTimeAsync(5000);
  expect(saves).toHaveLength(1);
  expect(saves[0].pages["1"]).toHaveLength(2);
  await vi.advanceTimersByTimeAsync(60_000);
  expect(saves).toHaveLength(1);
});
