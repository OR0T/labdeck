import { describe, expect, it } from "vitest";
import { parseNotebook } from "./notebook";

const v4 = (outputs: unknown[]) =>
  JSON.stringify({ nbformat: 4, cells: [{ cell_type: "code", execution_count: 3, source: ["a = 1\n", "a"], outputs }] });
const outputs = (list: unknown[]) => parseNotebook(v4(list))!.cells[0].outputs;
const data = (d: unknown) => ({ output_type: "display_data", data: d });

describe("a notebook", () => {
  it("is read from format 4 and 3", () => {
    expect(parseNotebook(v4([]))!.cells[0]).toEqual({ type: "code", source: "a = 1\na", count: 3, outputs: [] });
    const old = JSON.stringify({
      nbformat: 3,
      worksheets: [{ cells: [
        { cell_type: "heading", level: 2, source: "Old" },
        { cell_type: "code", prompt_number: 1, input: "1", outputs: [{ output_type: "pyout", text: ["1"] }, { output_type: "stream", stream: "stderr", text: "w" }] },
      ] }],
    });
    const [heading, code] = parseNotebook(old)!.cells;
    expect(heading.source).toBe("## Old");
    expect(code.count).toBe(1);
    expect(code.outputs).toEqual([{ kind: "text", text: "1", error: false, cut: false }, { kind: "text", text: "w", error: true, cut: false }]);
  });

  it("shows the plain text of what has HTML, and frames only what has nothing else", () => {
    expect(outputs([data({ "text/plain": "a table", "text/html": "<table>" })])[0]).toMatchObject({ kind: "text", text: "a table" });
    expect(outputs([data({ "text/html": "<b>x</b>" })])[0]).toEqual({ kind: "frame", html: "<b>x</b>" });
    expect(outputs([data({ "text/plain": "<IPython.core.display.HTML object>", "text/html": "<b>x</b>" })])[0]).toMatchObject({ kind: "frame" });
    expect(outputs([data({ "image/svg+xml": "<svg/>" })])[0]).toMatchObject({ kind: "frame" });
    expect(outputs([data({ "application/javascript": "alert(1)" })])[0]).toEqual({ kind: "other", type: "application/javascript" });
  });

  it("takes only base64 as a picture", () => {
    expect(outputs([data({ "image/png": "aGk=\n" })])[0]).toEqual({ kind: "image", src: "data:image/png;base64,aGk=" });
    expect(outputs([data({ "image/png": '"><script>', "text/plain": "p" })])[0]).toMatchObject({ kind: "text", text: "p" });
  });

  it("cuts a long output and passes over what it does not understand", () => {
    const long = outputs([{ output_type: "stream", text: "x".repeat(100_001) }, null, { output_type: "widget" }, 5]);
    expect(long).toHaveLength(1);
    expect(long[0]).toMatchObject({ cut: true });
    expect(parseNotebook(JSON.stringify({ nbformat: 4, cells: [null, "x"] }))!.cells).toHaveLength(2);
  });

  it("is nothing when the file is broken or of another kind", () => {
    for (const json of ["", "{", "[]", "5", "null", '{"nbformat":4}', '{"nbformat":2,"cells":[]}']) expect(parseNotebook(json), json).toBeNull();
  });
});
