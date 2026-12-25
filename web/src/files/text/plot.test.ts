import { describe, expect, it } from "vitest";
import type { Point } from "./api";
import { axisOf, merge, place, points, tickLabel, ticks, type Buckets } from "./plot";
import { cells, widths } from "./table";

const p = (lo: [number, number], hi: [number, number], pos: [number, number] | null = null): Point => ({ lo, hi, pos });
const page = (b: number, y: (Point | null)[]) => ({ buckets: [{ b, y }], rows: 1, next: 0, done: true });

describe("a plot of a long table", () => {
  it("merges a part read in two steps", () => {
    const buckets: Buckets = new Map();
    merge(buckets, page(1, [p([1, 5], [2, 9], [1, 5])]));
    merge(buckets, page(1, [p([3, -1], [4, 7], [4, 2])]));
    expect(buckets.get(1)![0]).toEqual(p([3, -1], [2, 9], [4, 2]));
    expect(points(buckets, 0, false)).toEqual([[2, 9], [3, -1]]);
    expect(points(buckets, 0, true)).toEqual([[2, 9], [4, 2]]);
  });

  it("has linear and logarithmic axes", () => {
    const linear = axisOf([0, 10], false);
    expect(ticks(linear)).toEqual([0, 2, 4, 6, 8, 10]);
    const log = axisOf([1e-12, -5, 1e-6], true);
    expect([log.min, log.max]).toEqual([1e-12, 1e-6]);
    expect(place(log, 1e-9)).toBeCloseTo(0.5);
    expect(ticks(log).length).toBeGreaterThan(1);
    expect(tickLabel(1e-12)).toBe("1e-12");
    expect(axisOf([3, 3], false).max).toBeGreaterThan(3);
  });
});

describe("table cells", () => {
  it("split as the server does", () => {
    expect(cells("  1.0   2.0D-3 ", " ")).toEqual(["1.0", "2.0D-3"]);
    expect(cells('"a",2,', ",")).toEqual(["a", "2", ""]);
    expect(widths(["x", "y"], ["# a very long comment line here", "123456789 2"], " ")).toEqual([9, 6]);
  });
});
