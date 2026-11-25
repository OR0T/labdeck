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

it("takes the other device's notes when they changed first, and says so", async () => {
  stored = { version: 1, rev: 9, pages: { "1": [stroke(0.5), stroke(0.6)] } };
  book.add("1", stroke(0.2));
  await vi.advanceTimersByTimeAsync(1000);
  expect(book.page("1")).toHaveLength(2);
  expect(book.replaced).toBe(true);
  expect([book.status, book.canUndo]).toEqual(["saved", false]);
  // What is written from here on is saved on top of theirs.
  book.add("1", stroke(0.7));
  expect(book.replaced).toBe(false);
  await vi.advanceTimersByTimeAsync(1000);
  expect(saves.at(-1)?.rev).toBe(9);
  expect(saves.at(-1)?.pages["1"]).toHaveLength(3);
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
