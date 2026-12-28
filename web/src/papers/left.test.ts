import { beforeEach, expect, it, vi } from "vitest";
import type { Change } from "../ink/notebook";
import { leftOf } from "./left";

const change = (x: number): Change => ({ base: {}, pages: { "1": [{ tool: "pen", colour: "#111", width: 0.002, points: [x, 0.1] }] } });

beforeEach(() => {
  localStorage.clear();
  vi.useFakeTimers();
  return () => void vi.useRealTimers();
});

it("gives a paper what its windows left, and only its own", () => {
  leftOf("/p/a.pdf").keep(change(1));
  leftOf("/p/a.pdf").keep(change(2));
  leftOf("/p/b.pdf").keep(change(3));
  const next = leftOf("/p/a.pdf");
  expect(next.kept().map((one) => one.pages["1"][0].points[0]).sort()).toEqual([1, 2]);
  // Taken over into one, and gone once that is saved.
  next.keep(change(4));
  expect(localStorage.length).toBe(2);
  next.keep(null);
  expect(leftOf("/p/a.pdf").kept()).toEqual([]);
  expect(leftOf("/p/b.pdf").kept()).toHaveLength(1);
});

it("does not keep what nobody came back to for ever", () => {
  leftOf("/p/a.pdf").keep(change(1));
  vi.setSystemTime(Date.now() + 61 * 24 * 60 * 60 * 1000);
  expect(leftOf("/p/b.pdf").kept()).toEqual([]);
  expect(localStorage.length).toBe(0);
});
