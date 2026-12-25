import { describe, expect, it } from "vitest";
import type { Line, Page } from "./api";
import { append, atEnd, atStart, KEPT, prepend, rewritten } from "./window";

const line = (o: number, t = `l${o}`, nl = true): Line => ({ o, e: o + 10, t, nl });
const page = (lines: Line[], next: number): Page => ({ id: "1", size: 1000, lines, next, done: false });

describe("the window on a file", () => {
  it("reads an unfinished last line again and replaces it", () => {
    let window = atEnd(page([line(0), line(10, "half", false)], 0), 20);
    expect(window.to).toBe(10);
    window = append(window, page([line(10, "half done"), line(20)], 30));
    expect(window.lines.map((l) => l.t)).toEqual(["l0", "half done", "l20"]);
    expect(window.to).toBe(30);
  });

  it("keeps a bounded number of lines, dropping the far end", () => {
    const many = (from: number, count: number) => Array.from({ length: count }, (_, i) => line(from + i * 10));
    let window = atStart(page(many(0, KEPT), KEPT * 10));
    window = append(window, page(many(KEPT * 10, 100), (KEPT + 100) * 10));
    expect(window.lines.length).toBe(KEPT);
    expect(window.from).toBe(1000);
    window = prepend(window, page(many(0, 100), 0));
    expect(window.lines.length).toBe(KEPT);
    expect([window.from, window.to]).toEqual([0, KEPT * 10]);
  });

  it("sees that a file was written anew", () => {
    expect(rewritten(line(10, "ab"), page([line(10, "abc")], 20))).toBe(false);
    expect(rewritten(line(10, "ab"), page([line(10, "zz")], 20))).toBe(true);
    expect(rewritten(line(10, "ab"), page([], 10))).toBe(true);
  });
});
