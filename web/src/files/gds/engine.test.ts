import { afterEach, describe, expect, it, vi } from "vitest";
import { getFrame, type Info, type Wanted } from "./api";
import { Engine } from "./engine";

vi.mock("./api", () => ({ getFrame: vi.fn(), Changed: class extends Error {} }));
vi.mock("./scene", () => ({ Scene: { create: () => ({ origin: [0, 0], load: () => {}, busy: () => false, draw: () => {}, dispose: () => {} }) } }));

const cell = { name: "a", top: true, missing: false, bbox: [0, 0, 100, 100] as [number, number, number, number], height: 0, shapes: 1 };
const info = { stamp: "s", metres_per_dbu: 1e-9, main: 0, cells: [cell, { ...cell, name: "b" }], layers: [], lyp: false } as Info;

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

describe("the layout engine", () => {
  it("gives up the request of a cell left before it answered", async () => {
    vi.useFakeTimers();
    vi.stubGlobal("ResizeObserver", class { observe() {} disconnect() {} });
    vi.stubGlobal("requestAnimationFrame", () => 0);
    const asked: { wanted: Wanted; signal: AbortSignal }[] = [];
    vi.mocked(getFrame).mockImplementation((_path, _stamp, wanted, signal) => {
      asked.push({ wanted, signal });
      const frame = { origin: [0, 0] as [number, number], min_px: 1, truncated: false, groups: [], outlines: [], labels: [] };
      return asked.length === 1 ? Promise.resolve(frame) : new Promise(() => {});
    });
    const stage = document.createElement("div");
    Object.defineProperties(stage, { clientWidth: { value: 800 }, clientHeight: { value: 600 } });
    const over = document.createElement("canvas");
    over.getContext = (() => ({})) as unknown as typeof over.getContext;
    const settings = { cell: 0, depth: 0, hidden: new Set<number>(), tool: "pan" as const };
    const events = { partial: () => {}, drawn: () => {}, failed: () => {}, changed: () => {}, rulers: () => {} };
    const engine = Engine.create({ stage, shapes: document.createElement("canvas"), over, readout: document.createElement("div") }, "/a.gds", info, settings, events)!;
    await vi.advanceTimersByTimeAsync(200);
    engine.set({ ...settings, cell: 1 });
    engine.set(settings);
    await vi.advanceTimersByTimeAsync(200);
    expect(asked.map((a) => a.wanted.cell)).toEqual([0, 1, 0]);
    expect(asked[1].signal.aborted).toBe(true);
    engine.dispose();
  });
});
