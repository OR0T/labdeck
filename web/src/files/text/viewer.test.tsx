import { act, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { strings } from "../../strings";
import type { Line, Opened } from "./api";
import { Records } from "./JsonView";
import { LineViewer } from "./LineViewer";

const t = strings.textFile;
const opened = (kind: Opened["kind"] = "text", size = 40): Opened => ({ kind, dialect: null, table: null, size, id: "1-1", gz: false, cut: false, symlink: false });
const line = (o: number, text: string, n?: number): Line => ({ o, e: o + 10, t: text, nl: true, n });
const json = (body: unknown) => new Response(JSON.stringify(body));

/** Answers the text routes; `lines` says what each request for lines gets. */
function server(lines: (query: URLSearchParams, signal?: AbortSignal | null) => unknown) {
  const asked: { query: URLSearchParams; signal?: AbortSignal | null }[] = [];
  vi.stubGlobal(
    "fetch",
    vi.fn(async (url: string, init?: RequestInit) => {
      const at = new URL(url, "http://x");
      if (at.pathname.endsWith("/index")) return json({ total: 4, scanned: 40, size: 40, offset: null, number: null });
      if (at.pathname.endsWith("/count")) return json({ errors: 0, warnings: 0, matches: 0, open_errors: 0, open_warnings: 0, open_matches: 0, next: 40, done: true });
      asked.push({ query: at.searchParams, signal: init?.signal });
      return json(await lines(at.searchParams, init?.signal));
    }),
  );
  return asked;
}

/** jsdom lays nothing out: this is a viewer that is on the screen. */
function laidOut() {
  vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockReturnValue(400);
}

beforeEach(() => localStorage.clear());
afterEach(() => {
  vi.useRealTimers();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

const tick = (ms = 0) => act(() => new Promise<void>((done) => setTimeout(done, ms)));

describe("the line viewer", () => {
  it("does not splice the lines of a file written anew onto the old ones", async () => {
    laidOut();
    let made = false;
    server((query) => {
      if (!made && query.get("at") === "0") return { id: "1-1", size: 40, lines: [line(0, "old one"), line(10, "old two")], next: 20, done: true };
      made = true;
      const all = [line(0, "new one"), line(10, "new two"), line(20, "new three"), line(30, "new four")];
      return { id: "1-2", size: 40, lines: all.filter((l) => l.o >= Number(query.get("at"))), next: 40, done: true };
    });
    render(<LineViewer path="/a.txt" opened={opened()} start="start" />);
    await tick(20);
    const text = screen.getByTestId("file-text").textContent;
    expect(text).toContain("new one");
    expect(text).not.toContain("old");
    expect(screen.getByRole("status").textContent).toBe(t.anew);
  });

  it("does not follow while its window is not shown", async () => {
    laidOut();
    const shown = vi.spyOn(HTMLElement.prototype, "offsetParent" as "offsetTop", "get");
    shown.mockReturnValue(null as unknown as number);
    vi.useFakeTimers();
    const asked = server((query) => ({ id: "1-1", size: 10, lines: [line(0, "one")], next: query.has("back") ? 0 : 10, done: true }));
    render(<LineViewer path="/a.log" opened={opened("log", 10)} start="end" />);
    await act(() => vi.advanceTimersByTimeAsync(100));
    const loaded = asked.length;
    await act(() => vi.advanceTimersByTimeAsync(3000));
    expect(asked.length).toBe(loaded);
    shown.mockReturnValue(document.body as unknown as number);
    await act(() => vi.advanceTimersByTimeAsync(1100));
    expect(asked.length).toBeGreaterThan(loaded);
  });

  it("takes the word of a lost connection away once it follows again", async () => {
    laidOut();
    vi.spyOn(HTMLElement.prototype, "offsetParent" as "offsetTop", "get").mockReturnValue(document.body as unknown as number);
    vi.useFakeTimers();
    let away = false;
    server((query) => {
      if (away) throw new TypeError("no connection");
      return { id: "1-1", size: 10, lines: [line(0, "one")], next: query.has("back") ? 0 : 10, done: true };
    });
    render(<LineViewer path="/a.log" opened={opened("log", 10)} start="end" />);
    await act(() => vi.advanceTimersByTimeAsync(100));
    expect(screen.queryByRole("alert")).toBeNull();
    away = true;
    await act(() => vi.advanceTimersByTimeAsync(1100));
    expect(screen.queryByRole("alert")).not.toBeNull();
    away = false;
    await act(() => vi.advanceTimersByTimeAsync(2100));
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("reads once for a drag of the position slider, and gives up the read before", async () => {
    vi.useFakeTimers();
    const asked = server((query, signal) => {
      const page = { id: "1-1", size: 1000, lines: [line(Number(query.get("at")), "x")], next: 1000, done: true };
      if (query.get("at") === "0") return page;
      // Slow, so that a later drag finds it still on its way.
      return new Promise((done, fail) => {
        setTimeout(() => done(page), 1000);
        signal?.addEventListener("abort", () => fail(new DOMException("", "AbortError")));
      });
    });
    render(<LineViewer path="/a.txt" opened={opened("text", 1000)} start="start" />);
    await act(() => vi.advanceTimersByTimeAsync(100));
    const slider = screen.getByRole("slider", { name: t.position });
    const places = () => asked.filter((a) => a.query.has("snap"));
    for (const value of ["100", "200", "300"]) {
      fireEvent.change(slider, { target: { value } });
      await act(() => vi.advanceTimersByTimeAsync(20));
    }
    await act(() => vi.advanceTimersByTimeAsync(300));
    expect(places().map((a) => a.query.get("at"))).toEqual(["300"]);
    fireEvent.change(slider, { target: { value: "500" } });
    expect(places()[0].signal?.aborted).toBe(true);
    await act(() => vi.advanceTimersByTimeAsync(2000));
    expect(screen.queryByRole("alert")).toBeNull();
  });
});

describe("the records of a JSON Lines file", () => {
  it("shows the record last picked, whichever answer comes last", async () => {
    let late = () => {};
    server((query) => {
      const rows = [line(0, '{"a":1}', 1), line(10, '{"b":2}', 2)];
      if (!query.has("whole")) return { id: "1-1", size: 20, lines: rows, next: 20, done: true };
      const page = { id: "1-1", size: 20, lines: [rows[Number(query.get("at")) / 10]], next: 20, done: true };
      if (query.get("at") !== "0") return page;
      return new Promise((done) => (late = () => done(page)));
    });
    render(<Records path="/a.jsonl" opened={opened("jsonl", 20)} />);
    await tick(20);
    const rows = screen.getByTestId("file-text").querySelectorAll(".tx-row");
    fireEvent.click(rows[0]);
    fireEvent.click(rows[1]);
    await tick(20);
    expect(screen.getByRole("region", { name: t.record(2) })).toBeTruthy();
    late();
    await tick(20);
    expect(screen.getByRole("region").getAttribute("aria-label")).toBe(t.record(2));
    // Nor does a late answer open the panel that was closed.
    fireEvent.click(rows[0]);
    fireEvent.click(screen.getByRole("button", { name: t.close }));
    late();
    await tick(20);
    expect(screen.queryByRole("region")).toBeNull();
  });
});
