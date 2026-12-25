import { act, cleanup, renderHook, waitFor } from "@testing-library/react";
import { useMemo } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { api, ApiError } from "../api";
import type { ProgramsOverview } from "./types";
import { usePrograms } from "./usePrograms";
import { useLately, useStop } from "./useStop";
import { useViewer } from "./useViewer";

let tell: () => void = () => undefined;
vi.mock("../events-context", () => {
  const client = { onPrograms: (listener: () => void) => ((tell = listener), () => undefined) };
  return { useEvents: () => ({ snapshot: null, connected: true }), useEventsClient: () => client };
});

const workspace = (paused: boolean) => ({ id: "w", control: { paused, state: "idle", what: null, at: null, used: null } });
const overview = (paused: boolean) => ({ workspaces: [workspace(paused)] }) as unknown as ProgramsOverview;
/** An answer that comes when it is told to. */
function later<T>() {
  let give!: (value: T) => void;
  let refuse!: (error: unknown) => void;
  const promise = new Promise<T>((yes, no) => ([give, refuse] = [yes, no]));
  return { promise, give, refuse };
}

beforeEach(() => vi.restoreAllMocks());
afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

describe("the workspaces as the page has them", () => {
  it("does not go back to an answer that was asked for before a change", async () => {
    const get = vi.spyOn(api, "get").mockResolvedValue(overview(false));
    const { result } = renderHook(() => usePrograms());
    await waitFor(() => expect(result.current.data).not.toBeNull());

    const [old, fresh] = [later<ProgramsOverview>(), later<ProgramsOverview>()];
    get.mockReturnValueOnce(old.promise).mockReturnValueOnce(fresh.promise);
    act(() => tell());
    await act(async () => void (await result.current.change(async () => workspace(true))));
    expect(result.current.data!.workspaces[0].control.paused).toBe(true);
    await act(async () => old.give(overview(false)));
    expect(result.current.data!.workspaces[0].control.paused).toBe(true);
    await act(async () => fresh.give(overview(true)));
    expect(result.current.data!.workspaces[0].control.paused).toBe(true);
  });
});

describe("the agent's tools", () => {
  it("count as used for five minutes after the last use, also by an agent that has no window", () => {
    vi.useFakeTimers();
    const control = { paused: false, state: "idle" as const, what: null, at: null };
    const { result, rerender } = renderHook(({ used }) => useLately(useMemo(() => ({ ...control, used }), [used])), { initialProps: { used: null as number | null } });
    expect(result.current).toBe(false);
    rerender({ used: 10 });
    expect(result.current).toBe(true);
    act(() => void vi.advanceTimersByTime(280_000));
    expect(result.current).toBe(true);
    act(() => void vi.advanceTimersByTime(20_000));
    expect(result.current).toBe(false);
  });
});

describe("멈춤", () => {
  const change = <T,>(work: () => Promise<T>) => work();

  it("is sent at once while 계속 is on its way, and again when that was answered later", async () => {
    const goOn = later<unknown>();
    const post = vi.spyOn(api, "post").mockReturnValueOnce(goOn.promise).mockResolvedValue(undefined);
    const { result } = renderHook(() => useStop("w", change));
    act(() => void result.current.pause(false));
    await act(async () => void result.current.pause(true));
    expect(post.mock.calls.map(([, body]) => body)).toEqual([{ paused: false }, { paused: true }]);
    await act(async () => goOn.give(undefined));
    expect(post).toHaveBeenLastCalledWith("/api/programs/workspaces/w/control", { paused: true });
    expect(post).toHaveBeenCalledTimes(3);
  });

  it("says that the agent may still move when the server is slow, and why it failed", async () => {
    vi.useFakeTimers();
    const slow = later<unknown>();
    vi.spyOn(api, "post").mockReturnValueOnce(slow.promise);
    const { result } = renderHook(() => useStop("w", change));
    act(() => void result.current.pause(true));
    expect(result.current.asked).toBe(true);
    act(() => void vi.advanceTimersByTime(3000));
    expect(result.current.slow).toBe(true);
    await act(async () => slow.refuse(new ApiError(0, "offline", "서버에 닿지 않습니다.")));
    expect(result.current).toMatchObject({ asked: null, slow: false, error: "멈추지 못했습니다. 서버에 닿지 않습니다." });
  });
});

describe("the connection to a display", () => {
  const taken = new ApiError(409, "taken", "");
  const view = (active = true) => renderHook(({ active }) => useViewer("w", true, active, (base, attempt) => `${base}?${attempt}`), { initialProps: { active } });

  it("connects only when it is seen, and again by itself without taking the display", async () => {
    vi.useFakeTimers();
    const post = vi.spyOn(api, "post").mockResolvedValue({ name: "xpra-1" });
    const { result, rerender } = view(false);
    expect(post).not.toHaveBeenCalled();
    await act(async () => rerender({ active: true }));
    expect(post).toHaveBeenLastCalledWith("/api/programs/workspaces/w/open", { viewer: expect.any(String), take: true });
    act(() => result.current.told("1", true));
    expect(result.current.reach).toBe("on");

    // Out of sight it keeps the connection; one lost there waits until it is seen.
    rerender({ active: false });
    expect(result.current.reach).toBe("on");
    act(() => result.current.told("1", false));
    await act(async () => vi.advanceTimersByTime(60_000));
    expect(post).toHaveBeenCalledTimes(1);
    rerender({ active: true });
    await act(async () => vi.advanceTimersByTime(0));
    expect(post).toHaveBeenLastCalledWith("/api/programs/workspaces/w/open", { viewer: expect.any(String), take: false });
    // What an earlier page in the frame says is not about this one.
    act(() => result.current.told("1", false));
    expect(result.current.reach).toBe("loading");
  });

  it("leaves the display to another device that took it, until it is taken back here", async () => {
    vi.useFakeTimers();
    const post = vi.spyOn(api, "post").mockResolvedValueOnce({ name: "xpra-1" }).mockRejectedValueOnce(taken).mockResolvedValue({ name: "xpra-1" });
    const { result } = view();
    await act(async () => undefined);
    act(() => result.current.told("1", true));
    act(() => result.current.told("1", false));
    await act(async () => vi.advanceTimersByTime(1000));
    expect(result.current.reach).toBe("taken");
    await act(async () => vi.advanceTimersByTime(120_000));
    expect(post).toHaveBeenCalledTimes(2);
    await act(async () => result.current.take());
    expect(post).toHaveBeenLastCalledWith("/api/programs/workspaces/w/open", { viewer: expect.any(String), take: true });
  });

  it("tries again while the server is away, and says why it was refused", async () => {
    vi.useFakeTimers();
    const post = vi.spyOn(api, "post").mockRejectedValueOnce(new ApiError(0, "offline", "")).mockRejectedValueOnce(new ApiError(502, "error", "")).mockRejectedValueOnce(new ApiError(400, "error", "안 됩니다"));
    const { result } = view();
    await act(async () => undefined);
    expect(result.current.reach).toBe("lost");
    await act(async () => vi.advanceTimersByTime(500));
    await act(async () => vi.advanceTimersByTime(1000));
    expect(post).toHaveBeenCalledTimes(3);
    expect(result.current).toMatchObject({ reach: "failed", why: "안 됩니다" });
  });
});
