import { describe, expect, it } from "vitest";
import {
  addBookmark,
  readBookmarks,
  readColumns,
  readRecent,
  readSort,
  readViewMode,
  recordRecent,
  removeBookmark,
  writeColumns,
  writeSort,
  writeViewMode,
} from "./places";

describe("places preferences", () => {
  it("adds and removes bookmarks without duplicates", () => {
    localStorage.clear();
    addBookmark("/home/me/runs");
    addBookmark("/home/me/runs");
    addBookmark("/data", "Datasets");
    expect(readBookmarks()).toEqual([
      { path: "/home/me/runs", label: "runs" },
      { path: "/data", label: "Datasets" },
    ]);
    removeBookmark("/home/me/runs");
    expect(readBookmarks()).toEqual([{ path: "/data", label: "Datasets" }]);
  });

  it("records recent folders deduplicated and capped at 8", () => {
    localStorage.clear();
    for (let i = 0; i < 12; i++) recordRecent(`/dir/${i}`);
    recordRecent("/dir/5");
    const rec = readRecent();
    expect(rec.length).toBe(8);
    expect(rec[0]).toBe("/dir/5");
  });

  it("persists view mode, sort, and clamped column widths", () => {
    localStorage.clear();
    writeViewMode("grid");
    expect(readViewMode()).toBe("grid");
    writeSort("size", "desc");
    expect(readSort()).toEqual({ field: "size", dir: "desc" });
    writeColumns({ size: 20, modified: 500, kind: 120, permissions: 110 });
    expect(readColumns()).toEqual({ size: 64, modified: 260, kind: 120, permissions: 110 });
  });
});
