import { describe, expect, it } from "vitest";
import { idOf, reveal, rows, search, STEP } from "./json";

describe("a JSON tree", () => {
  const value = { name: "chip", cells: Array.from({ length: 500 }, (_, i) => ({ id: i })) };

  it("folds, and shows a long list a step at a time", () => {
    expect(rows(value, new Set(), new Map()).length).toBe(1);
    const open = new Set([idOf([]), idOf(["cells"])]);
    const shown = rows(value, open, new Map());
    expect(shown.length).toBe(3 + STEP + 1);
    expect(shown[shown.length - 1].more).toBe(300);
  });

  it("finds a value and opens the way to it", () => {
    const found = search(value, "499");
    expect(found).toEqual([["cells", 499, "id"]]);
    const open = new Set<string>();
    const shown = new Map<string, number>();
    reveal(value, found[0], open, shown);
    expect(rows(value, open, shown).some((row) => row.id === idOf(found[0]))).toBe(true);
  });

  it("takes depth without running out of stack", () => {
    let deep: unknown = 1;
    for (let i = 0; i < 100_000; i++) deep = [deep];
    expect(search(deep, "1")).toHaveLength(1);
  });
});
