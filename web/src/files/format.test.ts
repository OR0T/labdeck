import { describe, expect, it } from "vitest";
import { crumbs, fileSize, join, viewAs } from "./format";

describe("fileSize", () => {
  it("uses the unit that keeps the number short", () => {
    expect(fileSize(0)).toBe("0 B");
    expect(fileSize(999)).toBe("999 B");
    expect(fileSize(1024)).toBe("1.0 KB");
    expect(fileSize(1536)).toBe("1.5 KB");
    expect(fileSize(20 * 1024 * 1024)).toBe("20 MB");
    expect(fileSize(400 * 1024 * 1024)).toBe("400 MB");
    expect(fileSize(1.5 * 1024 ** 3)).toBe("1.5 GB");
  });
});

describe("crumbs", () => {
  it("gives every folder on the way with its own path", () => {
    expect(crumbs("/home/me/runs")).toEqual([
      { name: "/", path: "/" },
      { name: "home", path: "/home" },
      { name: "me", path: "/home/me" },
      { name: "runs", path: "/home/me/runs" },
    ]);
    expect(crumbs("/")).toEqual([{ name: "/", path: "/" }]);
  });
});

describe("join", () => {
  it("adds a name to a folder", () => {
    expect(join("/home/me", "a b.txt")).toBe("/home/me/a b.txt");
    expect(join("/", "etc")).toBe("/etc");
  });
});

describe("viewAs", () => {
  it("picks the viewer from the extension", () => {
    expect(viewAs("plot.PNG")).toBe("image");
    expect(viewAs("fig.svg")).toBe("image");
    expect(viewAs("paper.pdf")).toBe("pdf");
    expect(viewAs("README.md")).toBe("markdown");
    expect(viewAs("clip.mp4")).toBe("video");
    expect(viewAs("note.m4a")).toBe("audio");
    expect(viewAs("train.log")).toBe("text");
    expect(viewAs("Makefile")).toBe("text");
  });
});
