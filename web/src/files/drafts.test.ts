import { beforeEach, expect, it, vi } from "vitest";

const data = { start: 0, total: 3, text: "old", etag: "1", encoding: "utf-8", bom: false, eol: "lf", symlink: false } as never;
/** The module as a page that was just loaded has it: what the last one held in memory is gone. */
const page = () => {
  vi.resetModules();
  return import("./drafts");
};

beforeEach(() => {
  localStorage.clear();
  vi.useFakeTimers();
  return () => void vi.useRealTimers();
});

it("a text not saved is there in the next page, until it is saved or let go", async () => {
  const first = await page();
  first.keepDraft("/w/a.txt", { draft: "new", data });
  vi.advanceTimersByTime(500);
  const next = await page();
  expect(next.takeDraft("/w/a.txt")).toEqual({ draft: "new", data });
  expect(next.draftOf("/w/b.txt")).toBeUndefined();
  next.forgetDraft("/w/a.txt");
  expect((await page()).draftOf("/w/a.txt")).toBeUndefined();
});

it("one let go right after it was typed does not come back", async () => {
  const first = await page();
  first.keepDraft("/w/a.txt", { draft: "new", data });
  first.forgetDraft("/w/a.txt");
  vi.advanceTimersByTime(500);
  expect((await page()).draftOf("/w/a.txt")).toBeUndefined();
});

it("one nobody came back to is thrown away, and a very long one is not stored", async () => {
  const first = await page();
  first.keepDraft("/w/a.txt", { draft: "new", data });
  first.keepDraft("/w/long.txt", { draft: "x".repeat(1_100_000), data });
  vi.advanceTimersByTime(500);
  expect(localStorage.length).toBe(1);
  vi.setSystemTime(Date.now() + 15 * 24 * 60 * 60 * 1000);
  expect((await page()).draftOf("/w/a.txt")).toBeUndefined();
  expect(localStorage.length).toBe(0);
});

it("a window that only shows the file leaves the text another one is editing", async () => {
  const shows = await page();
  expect(shows.draftOf("/w/a.txt")).toBeUndefined();
  const edits = await page();
  edits.keepDraft("/w/a.txt", { draft: "new", data });
  vi.advanceTimersByTime(500);
  // Drawn again meanwhile, it looks once more.
  expect(shows.draftOf("/w/a.txt")).toBeDefined();
  shows.forgetDraft("/w/a.txt");
  expect((await page()).draftOf("/w/a.txt")).toEqual({ draft: "new", data });
});
