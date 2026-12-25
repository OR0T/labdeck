import { act, renderHook } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { useMountedWindows } from "./spacePreview";
import type { Win } from "./windows";

afterEach(() => vi.useRealTimers());

const at = (id: number, space: number, min = false): Win => ({ id, path: "/files", x: 0, y: 0, w: 500, h: 400, min, full: false, space });

it("keeps a window's content from when it is first seen until it is closed, however long it is away", () => {
  vi.useFakeTimers();
  let windows = [at(1, 0), at(2, 1)];
  const { result, rerender } = renderHook(({ windows, current }) => useMountedWindows(windows, current, false), { initialProps: { windows, current: 0 } });
  // Not yet visited, it has none.
  expect([...result.current]).toEqual([1]);
  rerender({ windows, current: 1 });
  expect([...result.current].sort()).toEqual([1, 2]);
  act(() => void vi.advanceTimersByTime(3_600_000));
  expect([...result.current].sort()).toEqual([1, 2]);
  windows = [at(1, 0, true), at(2, 1)];
  rerender({ windows, current: 1 });
  act(() => void vi.advanceTimersByTime(3_600_000));
  expect([...result.current].sort()).toEqual([1, 2]);
  rerender({ windows: [at(2, 1)], current: 1 });
  expect([...result.current]).toEqual([2]);
});
