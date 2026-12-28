import { act, cleanup, renderHook } from "@testing-library/react";
import { StrictMode } from "react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { UNAUTHORIZED } from "../api";
import * as prefs from "../prefs";
import { useUsage, type Tool } from "./usage";

const tool = (at: number): Tool => ({ name: "Test", plan: "", at, failed: false, windows: [] });
const reply = (at: number) => Response.json({ tools: [tool(at)] });
const tick = (ms = 0) => act(() => vi.advanceTimersByTimeAsync(ms));
const get = vi.fn<typeof fetch>();
const signal = (index: number) => get.mock.calls[index][1]!.signal!;

// Deliberately answer even after abort, as if the response was already on its way.
function delayNext() {
  let finish!: (response: Response) => void;
  get.mockReturnValueOnce(new Promise((resolve) => (finish = resolve)));
  return (response: Response) => act(async () => finish(response));
}

beforeEach(() => {
  vi.useFakeTimers();
  vi.stubGlobal("fetch", get.mockReset().mockImplementation(async () => reply(get.mock.calls.length)));
});

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

it("does not send a second request on the Strict Mode remount", async () => {
  const { result } = renderHook(useUsage, { wrapper: StrictMode });
  await tick();
  expect(get).toHaveBeenCalledTimes(1);
  expect(result.current).toEqual([tool(1)]);
});

it("shares each 30-second poll between the desktop and two machine windows", async () => {
  const desktop = renderHook(useUsage);
  const first = renderHook(useUsage);
  const second = renderHook(useUsage);
  const counts = [];
  for (const ms of [0, 30_000, 30_000]) {
    await tick(ms);
    counts.push(get.mock.calls.length);
  }
  expect(counts).toEqual([1, 2, 3]);
  expect(get.mock.calls.map(([path]) => path)).toEqual(Array(3).fill("/api/usage"));
  expect(desktop.result.current).toEqual([tool(3)]);
  expect(first.result.current).toBe(desktop.result.current);
  expect(second.result.current).toBe(desktop.result.current);
});

it("shares the current reading and schedule with late readers and stops at the last unmount", async () => {
  const added = vi.spyOn(document, "addEventListener");
  const removed = vi.spyOn(document, "removeEventListener");
  const desktop = renderHook(useUsage);
  await tick(12_000);
  const machine = renderHook(useUsage);
  expect(machine.result.current).toEqual([tool(1)]);
  expect(added.mock.calls.filter(([name]) => name === "visibilitychange")).toHaveLength(1);
  expect(vi.getTimerCount()).toBe(1);
  desktop.unmount();
  await tick(17_999);
  expect(get).toHaveBeenCalledTimes(1);
  await tick(1);
  expect(machine.result.current).toEqual([tool(2)]);
  machine.unmount();
  expect(removed.mock.calls.filter(([name]) => name === "visibilitychange")).toHaveLength(1);
  expect(vi.getTimerCount()).toBe(0);
  document.dispatchEvent(new Event("visibilitychange"));
  await tick(60_000);
  expect(get).toHaveBeenCalledTimes(2);
  expect(renderHook(useUsage).result.current).toEqual([]);
});

it("pauses while hidden and refreshes once on return, even with a late answer", async () => {
  const seen = vi.spyOn(document, "visibilityState", "get").mockReturnValue("hidden");
  const change = (state: DocumentVisibilityState) => {
    seen.mockReturnValue(state);
    document.dispatchEvent(new Event("visibilitychange"));
  };
  const { result } = renderHook(useUsage);
  renderHook(useUsage);
  await tick(60_000);
  expect(get).not.toHaveBeenCalled();
  change("visible");
  await tick();
  const late = delayNext();
  await tick(30_000);
  change("hidden");
  expect(signal(1).aborted).toBe(true);
  expect(vi.getTimerCount()).toBe(0);
  await tick(90_000);
  expect(get).toHaveBeenCalledTimes(2);
  expect(result.current).toEqual([tool(1)]);
  change("visible");
  change("visible");
  await tick();
  await late(reply(2));
  expect(result.current).toEqual([tool(3)]);
  expect(get).toHaveBeenCalledTimes(3);
});

it("cancels a stalled fetch before replacing it and ignores its late reply", async () => {
  const late = delayNext();
  const { result } = renderHook(useUsage, { reactStrictMode: true });
  await tick(29_999);
  expect(get).toHaveBeenCalledTimes(1);
  expect(signal(0).aborted).toBe(false);
  const retry = vi.fn(async () => reply(2));
  const aborted = vi.fn();
  signal(0).addEventListener("abort", aborted);
  get.mockImplementationOnce(retry);
  await tick(1);
  expect(aborted).toHaveBeenCalledBefore(retry);
  await late(reply(1));
  expect(result.current).toEqual([tool(2)]);
  await tick(30_000);
  expect(result.current).toEqual([tool(3)]);
});

it("keeps the last good reading through network, HTTP and JSON failures", async () => {
  const { result } = renderHook(useUsage);
  await tick();
  const last = result.current;
  expect(last).toEqual([tool(1)]);
  get.mockRejectedValueOnce(new TypeError("offline"))
    .mockResolvedValueOnce(new Response(null, { status: 503 }))
    .mockResolvedValueOnce(new Response("invalid"));
  await tick(90_000);
  expect(result.current).toBe(last);
  get.mockResolvedValueOnce(Response.json({ tools: [] }));
  await tick(30_000);
  expect(result.current).toEqual([]);
});

it("drops pending work and the cache on sign-out, including a late 401 from the old session", async () => {
  const signedOut = vi.fn();
  window.addEventListener(UNAUTHORIZED, signedOut);
  try {
    const old = renderHook(useUsage);
    await tick();
    const late = delayNext();
    await tick(30_000);
    act(() => window.dispatchEvent(new Event(UNAUTHORIZED)));
    expect(old.result.current).toEqual([]);
    expect(signal(1).aborted).toBe(true);
    expect(vi.getTimerCount()).toBe(0);
    old.unmount();
    const next = renderHook(useUsage);
    await tick();
    await late(new Response(null, { status: 401 }));
    expect(signedOut).toHaveBeenCalledTimes(1);
    expect(next.result.current).toEqual([tool(3)]);
    get.mockResolvedValueOnce(new Response(null, { status: 401 }));
    await tick(30_000);
    expect(signedOut).toHaveBeenCalledTimes(2);
    expect(next.result.current).toEqual([]);
  } finally {
    window.removeEventListener(UNAUTHORIZED, signedOut);
  }
});

it("does not let a late reading touch the next mount or its pending request", async () => {
  const oldAnswer = delayNext();
  const old = renderHook(useUsage);
  await tick();
  old.unmount();
  expect(signal(0).aborted).toBe(true);
  const nextAnswer = delayNext();
  const next = renderHook(useUsage);
  await tick();
  await oldAnswer(reply(1));
  expect(next.result.current).toEqual([]);
  next.unmount();
  expect(signal(1).aborted).toBe(true);
  await nextAnswer(reply(2));
});

it("discards the old reading and body if the device preference changes during decoding", async () => {
  const pref = vi.spyOn(prefs, "readPref").mockReturnValue("first");
  const { result } = renderHook(useUsage);
  await tick();
  expect(result.current).toEqual([tool(1)]);
  const slow = reply(2);
  let finish!: () => void;
  vi.spyOn(slow, "json").mockReturnValue(new Promise((resolve) => (finish = () => resolve({ tools: [tool(2)] }))));
  get.mockResolvedValueOnce(slow);
  await tick(30_000);
  expect(slow.json).toHaveBeenCalled();
  pref.mockReturnValue("second");
  await act(async () => finish());
  expect(result.current).toEqual([]);
  await tick(30_000);
  expect(get.mock.calls[2][1]).toMatchObject({ credentials: "same-origin", headers: { "x-labdeck-key": "second" } });
  expect(result.current).toEqual([tool(3)]);
});
