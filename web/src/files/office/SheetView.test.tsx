import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import SheetView from "./SheetView";
import type { BookModel, SheetCell } from "./types";

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

const book = (stamp: string, name: string): BookModel => ({ type: "book", stamp, sheets: [{ name, rows: 40, cols: 2 }], styles: [], date1904: false, truncated: false });
const row = (at: number, text: string): [number, SheetCell[]] => [at, [[0, 0, "s", text]]];

/** A server that answers with what `answer` makes of each address. */
function server(answer: (url: URL) => { status?: number; body: unknown }) {
  const asked: URL[] = [];
  vi.stubGlobal(
    "fetch",
    vi.fn(async (input: RequestInfo | URL) => {
      const url = new URL(String(input), "http://lab");
      asked.push(url);
      const { status = 200, body } = answer(url);
      return new Response(JSON.stringify(body), { status });
    }),
  );
  return asked;
}

it("asks on for the rows that did not fit in the first answer", async () => {
  const asked = server((url) => {
    const from = Number(url.searchParams.get("from"));
    return { body: from === 0 ? { stamp: "s", rows: [row(0, "first")], next: 20, cut: false } : { stamp: "s", rows: [row(20, "after")], next: null, cut: true } };
  });
  render(<SheetView path="/tmp/a.xlsx" book={book("s", "One")} />);
  expect(await screen.findByText("after")).toBeTruthy();
  expect(screen.getByText("first")).toBeTruthy();
  expect(asked.map((u) => [u.searchParams.get("from"), u.searchParams.get("count")])).toEqual([["0", "200"], ["20", "180"]]);
  expect(screen.getByText("문서가 길어 앞부분만 보여 줍니다.")).toBeTruthy();
});

it("reads the sheets again when the file was saved in the meantime", async () => {
  const asked = server((url) => {
    if (!url.pathname.endsWith("/rows")) return { body: book("new", "Renamed") };
    return url.searchParams.get("v") === "new" ? { body: { stamp: "new", rows: [row(0, "new value")], next: null, cut: false } } : { status: 409, body: { error: "changed", message: "x" } };
  });
  render(<SheetView path="/tmp/a.xlsx" book={book("old", "One")} />);
  expect(await screen.findByText("new value")).toBeTruthy();
  expect(screen.getByRole("tab", { name: "Renamed" })).toBeTruthy();
  expect(screen.queryByRole("alert")).toBeNull();
  expect(asked.length).toBe(3);
});
