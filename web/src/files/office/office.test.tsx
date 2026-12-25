import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { strings } from "../../strings";
import { axis } from "./axis";
import DocView, { pages } from "./DocView";
import OfficeView from "./OfficeView";
import type { DocModel } from "./types";

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

const model = (blocks: DocModel["sections"][0]["blocks"]): DocModel => ({
  type: "doc",
  stamp: "s",
  size: 10,
  sections: [{ page: { width: 794, height: 1123, left: 96, right: 96, top: 96, bottom: 96 }, header: null, footer: null, blocks }],
  notes: [],
  truncated: false,
});

describe("office files", () => {
  it("has its strings in English too", () => {
    expect(Object.keys(strings.officeEn).sort()).toEqual(Object.keys(strings.office).sort());
    expect(Object.keys(strings.officeEn.marks).sort()).toEqual(Object.keys(strings.office.marks).sort());
  });

  it("offers only the download for the old formats, without reading them", () => {
    const fetch = vi.fn();
    vi.stubGlobal("fetch", fetch);
    render(<OfficeView path="/tmp/a.hwp" old />);
    expect(screen.getByRole("alert").textContent).toContain("내려받아서");
    expect(screen.getByRole("button", { name: "내려받기" })).toBeTruthy();
    expect(fetch).not.toHaveBeenCalled();
  });

  it("says a password-protected file is one", async () => {
    vi.stubGlobal("fetch", vi.fn(async () => new Response(JSON.stringify({ error: "encrypted", message: "x" }), { status: 422 })));
    render(<OfficeView path="/tmp/a.docx" />);
    expect((await screen.findByRole("alert")).textContent).toContain("암호");
  });

  it("shows markup in a document's text as text", () => {
    const { container } = render(<DocView model={model([{ t: "p", level: 2, runs: [{ k: "text", text: "<img src=x onerror=alert(1)>" }] }])} />);
    expect(screen.getByRole("heading", { level: 2 }).textContent).toBe("<img src=x onerror=alert(1)>");
    expect(container.querySelector("img")).toBeNull();
  });

  it("starts a page where the file does, and keeps the running head of the one before", () => {
    const doc = model([{ t: "p", runs: [] }, { t: "break" }, { t: "p", runs: [] }]);
    doc.sections[0].header = [{ t: "p", runs: [] }];
    const got = pages([...doc.sections, { ...doc.sections[0], header: null, blocks: [{ t: "p", runs: [] }] }]);
    expect(got.map((p) => p.header.length)).toEqual([1, 1, 1]);
  });

  it("places rows of different heights without counting each", () => {
    const rows = axis(1_000_000, 20, [[2, 2, 40], [5, 6, 0]]);
    expect([rows.start(2), rows.start(3), rows.start(7), rows.total]).toEqual([40, 80, 120, 999_998 * 20 + 40 - 20]);
    expect([rows.at(0), rows.at(79), rows.at(80), rows.at(rows.total + 50)]).toEqual([0, 2, 3, 999_999]);
    expect(rows.size(5)).toBe(0);
  });
});
