import { describe, expect, it } from "vitest";
import { extractDroppedFiles, keepBothPath } from "./transfers";

describe("transfers helpers", () => {
  it("generates keep-both filenames preserving extensions", () => {
    expect(keepBothPath("/work/report.pdf", 1)).toBe("/work/report (1).pdf");
    expect(keepBothPath("/work/report.pdf", 3)).toBe("/work/report (3).pdf");
    expect(keepBothPath("/work/Makefile", 1)).toBe("/work/Makefile (1)");
    expect(keepBothPath("/work/.env", 2)).toBe("/work/.env (2)");
  });

  it("takes a dropped folder without what cannot be read in it, and names that", async () => {
    const file = (name: string, fails = false) => ({ isFile: true, isDirectory: false, name, file: (ok: (f: File) => void, no: (e: unknown) => void) => (fails ? no(new Error("gone")) : ok(new File(["x"], name))) });
    const folder = (name: string, inside: object[]) => ({
      isFile: false, isDirectory: true, name,
      createReader: () => ({ readEntries: (ok: (all: object[]) => void) => ok(inside.splice(0)) }),
    });
    const entries = [folder("run", [file("a.txt"), file("socket", true), folder("deep", [file("b.txt")])]), file("c.txt")];
    const missed: string[] = [];
    const taken = await extractDroppedFiles({ items: entries.map((entry) => ({ webkitGetAsEntry: () => entry })) } as unknown as DataTransfer, (name) => missed.push(name));
    expect(taken.map((one) => one.relPath)).toEqual(["run/a.txt", "run/deep/b.txt", "c.txt"]);
    expect(missed).toEqual(["socket"]);
  });
});
