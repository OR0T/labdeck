import { describe, expect, it } from "vitest";
import { keepBothPath } from "./transfers";

describe("transfers helpers", () => {
  it("generates keep-both filenames preserving extensions", () => {
    expect(keepBothPath("/work/report.pdf", 1)).toBe("/work/report (1).pdf");
    expect(keepBothPath("/work/report.pdf", 3)).toBe("/work/report (3).pdf");
    expect(keepBothPath("/work/Makefile", 1)).toBe("/work/Makefile (1)");
    expect(keepBothPath("/work/.env", 2)).toBe("/work/.env (2)");
  });
});
