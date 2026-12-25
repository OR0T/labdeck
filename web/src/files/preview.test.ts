import { describe, expect, it } from "vitest";
import { isHighlightable, parseCsv, tokenizeCode } from "./preview";

describe("parseCsv", () => {
  it("parses quoted fields, escaped quotes, and embedded commas/newlines", () => {
    const csv = 'name,note,score\n"Kim, A","hello ""world""",95\n"multi\nline",plain,100\n';
    const res = parseCsv(csv, ",");
    expect(res.truncated).toBe(false);
    expect(res.rows).toEqual([
      ["name", "note", "score"],
      ["Kim, A", 'hello "world"', "95"],
      ["multi\nline", "plain", "100"],
    ]);
  });

  it("parses tab-separated values", () => {
    const res = parseCsv("a\tb\n1\t2\n", "\t");
    expect(res.rows).toEqual([
      ["a", "b"],
      ["1", "2"],
    ]);
  });
});

describe("tokenizeCode", () => {
  it("highlights keywords, strings, numbers, and comments across languages", () => {
    expect(isHighlightable("train.py")).toBe(true);
    expect(isHighlightable("core.sv")).toBe(true);
    expect(isHighlightable("notes.txt")).toBe(false);

    const py = tokenizeCode('def run(x=42):\n  # hi\n  return "ok"\n', "train.py");
    expect(py.some((t) => t.kind === "kw" && t.text === "def")).toBe(true);
    expect(py.some((t) => t.kind === "num" && t.text === "42")).toBe(true);
    expect(py.some((t) => t.kind === "cmt" && t.text === "# hi")).toBe(true);
    expect(py.some((t) => t.kind === "str" && t.text === '"ok"')).toBe(true);
  });
});
