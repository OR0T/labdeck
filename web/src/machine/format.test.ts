import { describe, expect, it } from "vitest";
import { cores, lasted, percent, used, points, ranked } from "./format";

describe("machine numbers", () => {
  it("writes a share as a whole percent, and a dash when it is not known", () => {
    expect(percent(0.666)).toBe("67%");
    expect(percent(0)).toBe("0%");
    expect(percent(null)).toBe("–");
  });
  it("writes cores with one decimal below ten", () => {
    expect(cores(0.5)).toBe("0.5");
    expect(cores(1)).toBe("1.0");
    expect(cores(31.6)).toBe("32");
  });
  it("writes how long something has run", () => {
    expect(lasted(42)).toBe("42초");
    expect(lasted(60 * 7 + 5)).toBe("7분");
    expect(lasted(3600 * 2 + 60 * 5)).toBe("2시간 5분");
    expect(lasted(86400 * 3 + 3600 * 4)).toBe("3일 4시간");
    expect(lasted(-5)).toBe("0초");
  });
  it("tells the used share from a total and what is left", () => {
    expect(used(1000, 250)).toBe(0.75);
    expect(used(0, 0)).toBe(null);
  });
});

describe("points", () => {
  it("spreads the values over the width, higher values higher up", () => {
    expect(points([0, 0.5, 1], 20, 10)).toBe("0,10 10,5 20,0");
  });
  it("draws values that are not known yet at the bottom and clamps the rest", () => {
    expect(points([null, 2], 10, 10)).toBe("0,10 10,0");
  });
  it("has nothing to draw for fewer than two values", () => {
    expect(points([0.3], 20, 10)).toBe("");
  });
});

describe("ranked", () => {
  it("keeps the rows where they were between rankings", () => {
    expect(ranked(["a", "b", "c"], ["c", "a", "d"], false)).toEqual(["a", "c", "d"]);
  });
  it("takes the new ranking when it is time", () => {
    expect(ranked(["a", "b", "c"], ["c", "a", "d"], true)).toEqual(["c", "a", "d"]);
  });
});
