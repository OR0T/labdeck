import { describe, expect, it } from "vitest";
import { writePref } from "../prefs";
import { strings } from "../strings";
import { contentUrl, crumbs, fileCategory, fileSize, formatMode, formatOctal, join, sortEntries, viewAs } from "./format";
import { safeDisplayName, type FileEntry } from "./types";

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
    expect(viewAs("results.csv")).toBe("csv");
    expect(viewAs("page.html")).toBe("html");
    expect(viewAs("clip.mp4")).toBe("video");
    expect(viewAs("note.m4a")).toBe("audio");
    expect(viewAs("train.log")).toBe("text");
    expect(viewAs("Makefile")).toBe("text");
  });

  it("sends layouts and office files to their viewers", () => {
    for (const name of ["a.gds", "A.GDS2", "b.gdsii", "c.gds.gz", "C.GDS.GZ", "d.oas"]) expect(viewAs(name), name).toBe("gds");
    for (const name of ["a.gz", "a.tar.xz", "x.log.gz", "d.oas.gz", "a.gds.map", "gds", ".gds", ".gds.gz"]) expect(viewAs(name), name).toBe("text");
    for (const name of ["a.zip", "b.JAR", "c.whl", "d.tar", "e.tar.gz", "f.tgz"]) expect(viewAs(name), name).toBe("archive");
    for (const name of ["a.npy", "b.NPZ"]) expect(viewAs(name), name).toBe("numpy");
    expect(viewAs("a.ipynb")).toBe("notebook");
    for (const name of ["a.PPTX", "b.hwpx", "c.xlsm", "d.dotx"]) expect(viewAs(name), name).toBe("office");
    for (const name of ["a.doc", "b.hwp", "c.xls"]) expect(viewAs(name), name).toBe("oldOffice");
  });

  it("takes no extension from the object's own machinery", () => {
    expect(viewAs("a.constructor")).toBe("text");
    expect(viewAs("a.__proto__")).toBe("text");
  });
});

describe("contentUrl", () => {
  it("holds no device key: only what is shown in the page adds it", () => {
    writePref("device-key", "K2");
    expect(contentUrl("/a b")).toBe("/api/files/content?path=%2Fa%20b");
    expect(contentUrl("/a", true)).toBe("/api/files/content?path=%2Fa&download=1");
  });
});

describe("permissions and sorting", () => {
  it("formats POSIX permission bits and octal accurately", () => {
    expect(formatMode(0o755)).toBe("rwxr-xr-x");
    expect(formatMode(0o644)).toBe("rw-r--r--");
    expect(formatMode(0o4755)).toBe("rwsr-xr-x");
    expect(formatMode(0o1777)).toBe("rwxrwxrwt");
    expect(formatOctal(0o644)).toBe("644");
  });

  it("categorizes files consistently", () => {
    expect(fileCategory({ name: "src", kind: "dir" })).toBe("dir");
    expect(fileCategory({ name: "main.rs", kind: "file" })).toBe("code");
    expect(fileCategory({ name: "data.csv", kind: "file" })).toBe("table");
    expect(fileCategory({ name: "archive.tar.gz", kind: "file" })).toBe("archive");
  });

  it("keeps folders first when sorting by any column and handles NFD Korean", () => {
    const mk = (name: string, kind: "dir" | "file", size = 0): FileEntry => ({
      name,
      kind,
      size,
      modified: 1000,
      mode: 0o644,
      symlink: false,
      broken: false,
      hidden: name.startsWith("."),
    });
    const list = [mk("b.txt", "file", 10), mk("z_dir", "dir"), mk("a.txt", "file", 500), mk("\u1100\u1161.txt", "file", 5)];
    const bySizeDesc = sortEntries(list, "size", "desc");
    expect(bySizeDesc[0].name).toBe("z_dir");
    expect(bySizeDesc[1].name).toBe("a.txt");
    expect(bySizeDesc[2].name).toBe("b.txt");
    expect(bySizeDesc[3].name).toBe("\u1100\u1161.txt");
  });

  it("sanitizes newlines and tabs in displayed filenames", () => {
    expect(safeDisplayName("line1\nline2\t.txt")).toBe("line1↵line2␉.txt");
  });

  it("keeps KO and EN file strings in exact key lockstep", () => {
    expect(Object.keys(strings.filesEn).sort()).toEqual(Object.keys(strings.files).sort());
    expect(Object.keys(strings.previewsEn).sort()).toEqual(Object.keys(strings.previews).sort());
    expect(Object.keys(strings.textFileEn).sort()).toEqual(Object.keys(strings.textFile).sort());
  });
});
