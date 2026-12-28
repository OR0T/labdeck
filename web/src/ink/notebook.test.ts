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

beforeEach(async () => {
  vi.useFakeTimers();
  stored = { version: 1, rev: 3, pages: { "1": [stroke(0.1)] } };
  saves = [];
  fail = null;
  io = {
    load: async () => structuredClone(stored),
    save: async (notes) => {
      if (fail) throw fail;
      if (notes.rev !== stored.rev) throw new Stale();
      saves.push(structuredClone(notes));
      stored = { ...structuredClone(notes), rev: notes.rev + 1 };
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
