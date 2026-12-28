import { describe, expect, it } from "vitest";
import { handedPath } from "./handed";

describe("the line of a file handed over", () => {
  it("holds the file's whole path, spaces and Hangul too", () => {
    expect(handedPath("  › [image] /made/up/plot.png (1.6MB)   ")).toEqual({ path: "/made/up/plot.png", from: 12, to: 29 });
    expect(handedPath("› [file] /made/up/내 보고서 (1).pdf (12KB)")?.path).toBe("/made/up/내 보고서 (1).pdf");
    expect(handedPath("› [file] /made/up/a.txt (512 B)")?.path).toBe("/made/up/a.txt");
  });

  it("is told from other lines with a path", () => {
    for (const line of ["/made/up/plot.png (1.6MB)", "- [image] /made/up/plot.png (1.6MB)", "› [image] plot.png (1.6MB)", "› [image] /made/up/plot.png", "› cat /made/up/plot.png (1.6MB)"]) expect(handedPath(line)).toBeNull();
  });
});
