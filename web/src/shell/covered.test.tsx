import { act, renderHook } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { useCovered } from "./Desktop";
import type { Desk, Win } from "./windows";

afterEach(() => vi.useRealTimers());

const at = (id: number, w: number): Win => ({ id, path: "/files", x: 0, y: 0, w, h: w, min: false, full: false, space: 0 });
const area = { w: 1000, h: 800 };

it("waits again before a window uncovered for a moment counts as covered", () => {
  vi.useFakeTimers();
  const under = { windows: [at(1, 300), at(2, 500)] } as Desk;
  const over = { windows: [at(2, 500), at(1, 300)] } as Desk;
  const { result, rerender } = renderHook(({ state, overview }) => useCovered(state, area, overview, undefined), { initialProps: { state: under, overview: false } });
  act(() => void vi.advanceTimersByTime(1000));
  expect(result.current(1)).toBe(true);
  // All windows at once, shown and put back before the wait is over.
  rerender({ state: under, overview: true });
  expect(result.current(1)).toBe(false);
  act(() => void vi.advanceTimersByTime(100));
  rerender({ state: under, overview: false });
  expect(result.current(1)).toBe(false);
  act(() => void vi.advanceTimersByTime(1000));
  expect(result.current(1)).toBe(true);
  // And in front, then under again at once.
  rerender({ state: over, overview: false });
  act(() => void vi.advanceTimersByTime(100));
  rerender({ state: under, overview: false });
  expect(result.current(1)).toBe(false);
});
