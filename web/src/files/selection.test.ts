import { describe, expect, it } from "vitest";
import { applyClickSelection, findByPrefix, moveSelectionFocus } from "./selection";
import type { FileEntry } from "./types";

const mk = (name: string): FileEntry => ({
  name,
  kind: "file",
  size: 10,
  modified: 0,
  mode: 0o644,
  symlink: false,
  broken: false,
  hidden: false,
});

describe("selection helpers", () => {
  const keys = ["a", "b", "c", "d", "e"];

  it("handles plain, toggle, and shift range clicks", () => {
    const r1 = applyClickSelection(keys, new Set(), null, 1, { shift: false, meta: false, ctrl: false });
    expect([...r1.selected]).toEqual(["b"]);
    expect(r1.anchor).toBe(1);

    const r2 = applyClickSelection(keys, r1.selected, r1.anchor, 3, { shift: true, meta: false, ctrl: false });
    expect([...r2.selected]).toEqual(["b", "c", "d"]);
    expect(r2.anchor).toBe(1);

    const r3 = applyClickSelection(keys, r2.selected, r2.anchor, 2, { shift: false, meta: true, ctrl: false });
    expect([...r3.selected]).toEqual(["b", "d"]);

    const r4 = applyClickSelection(keys, r3.selected, r3.anchor, 4, { shift: false, meta: false, ctrl: true });
    expect([...r4.selected]).toEqual(["b", "d", "e"]);
  });

  it("moves focus with arrows and extends selection with Shift", () => {
    const m1 = moveSelectionFocus(keys, -1, 1, false, new Set(), null)!;
    expect(m1.focused).toBe("a");
    expect([...m1.selected]).toEqual(["a"]);

    const m2 = moveSelectionFocus(keys, 1, 2, true, new Set(["b"]), 1)!;
    expect(m2.focused).toBe("d");
    expect([...m2.selected]).toEqual(["b", "c", "d"]);
  });

  it("finds entries by type-to-find prefix including NFD Korean", () => {
    const list = [mk("alpha.txt"), mk("beta.txt"), mk("\u1100\u1161\u1102\u1161.txt")];
    expect(findByPrefix(list, "be", 0)).toBe(1);
    expect(findByPrefix(list, "가나", 0)).toBe(2);
    expect(findByPrefix(list, "al", 2)).toBe(0);
    expect(findByPrefix(list, "zzz", 0)).toBe(-1);
  });
});
