import { describe, expect, it } from "vitest";
import { handedOver, handedPath } from "./handed";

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

it("puts a line together that is broken over rows, with and without a space at the break", () => {
  const whole = handedOver(["  › [image] /made/up/plot.png (1.6MB)", "", ""]);
  expect(whole).toEqual({ paths: ["/made/up/plot.png"], rows: 1 });
  const inName = handedOver(["     › [image] /made/up/run", "     7/plot.png (1.6MB)", "● next"])!;
  expect(inName.rows).toBe(2);
  expect(inName.paths).toEqual(["/made/up/run7/plot.png", "/made/up/run 7/plot.png"]);
  expect(handedOver(["› [image] /made/up/plot.png", " (45.2KB)"])).toEqual({ paths: ["/made/up/plot.png"], rows: 2 });
  expect(handedOver(["› [image]", "  /made/up/plot.png (45.2KB)"])).toEqual({ paths: ["/made/up/plot.png"], rows: 2 });
  expect(handedOver(["› [image] /made/up/pl", "ot.png (45.2", "KB)"])?.paths).toContain("/made/up/plot.png");
});

it("does not run on into what is no part of the line", () => {
  expect(handedOver(["› [image] /made/up/plot.png", "", "(1KB)"])).toBeNull();
  expect(handedOver(["› [image] /made/up/a.png", "› [image] /made/up/b.png (1KB)"])).toBeNull();
  expect(handedOver(["/made/up/a.png (1KB)"])).toBeNull();
});
