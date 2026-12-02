import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { UNAUTHORIZED } from "./api";
import { ANSWER_MS, askIfSignedOut, SILENT_MS, silenceWatch } from "./live";

beforeEach(() => vi.useFakeTimers());
afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

describe("silenceWatch", () => {
  it("reports a connection that has said nothing for too long", () => {
    const dead = vi.fn();
    const watch = silenceWatch(dead);
    watch.heard();
    vi.advanceTimersByTime(SILENT_MS - 6000);
    expect(dead).not.toHaveBeenCalled();
    expect(watch.silent()).toBe(false);
    vi.advanceTimersByTime(12_000);
    expect(dead).toHaveBeenCalledTimes(1);
    watch.stop();
  });

  it("stays quiet while frames keep arriving, and after stop", () => {
    const dead = vi.fn();
    const watch = silenceWatch(dead);
    for (let n = 0; n < 10; n++) {
      vi.advanceTimersByTime(15_000);
      watch.heard();
    }
    expect(dead).not.toHaveBeenCalled();
    watch.stop();
    vi.advanceTimersByTime(SILENT_MS * 3);
    expect(dead).not.toHaveBeenCalled();
  });

  it("knows at once when asked, without waiting for its timer", () => {
    const watch = silenceWatch(() => {});
    watch.heard();
    vi.setSystemTime(Date.now() + SILENT_MS + 1);
    expect(watch.silent()).toBe(true);
    watch.stop();
  });

  it("reports a connection that does not answer a ping in time, and not one that does", () => {
    const dead = vi.fn();
    const watch = silenceWatch(dead);
    const sent: string[] = [];
    watch.ask((text) => sent.push(text));
    expect(sent.map((text) => JSON.parse(text))).toEqual([{ type: "ping" }]);
    vi.advanceTimersByTime(ANSWER_MS - 1);
    watch.heard();
    vi.advanceTimersByTime(ANSWER_MS);
    expect(dead).not.toHaveBeenCalled();
    watch.ask(() => {});
    vi.advanceTimersByTime(ANSWER_MS);
    expect(dead).toHaveBeenCalledTimes(1);
    watch.stop();
  });
});

describe("askIfSignedOut", () => {
  const announced = () => {
    const seen = vi.fn();
    window.addEventListener(UNAUTHORIZED, seen, { once: true });
    return seen;
  };

  it("announces it when the server says the session is over", async () => {
    vi.stubGlobal("fetch", vi.fn(async () => new Response(JSON.stringify({ configured: true, authed: false }))));
    const seen = announced();
    await askIfSignedOut();
    expect(seen).toHaveBeenCalledTimes(1);
  });

  it("says nothing while signed in or while the server cannot be reached", async () => {
    const seen = announced();
    vi.stubGlobal("fetch", vi.fn(async () => new Response(JSON.stringify({ configured: true, authed: true }))));
    await askIfSignedOut();
    vi.stubGlobal("fetch", vi.fn(async () => Promise.reject(new TypeError("offline"))));
    await askIfSignedOut();
    vi.stubGlobal("fetch", vi.fn(async () => new Response("bad gateway", { status: 502 })));
    await askIfSignedOut();
    expect(seen).not.toHaveBeenCalled();
  });
});
