// Persisted user preferences for the file browser: bookmarks, recent folders, columns, sort, view.

import { readPref, writePref } from "../prefs";
import { baseName } from "./format";
import type { Bookmark, ColumnWidths, SortDir, SortField, ViewMode } from "./types";

const MAX_RECENT = 8;

export const DEFAULT_COLUMNS: ColumnWidths = {
  size: 92,
  modified: 138,
  kind: 112,
  permissions: 100,
};

export function readBookmarks(): Bookmark[] {
  const saved = readPref<Bookmark[]>("files.bookmarks", []);
  return Array.isArray(saved) ? saved.filter((b) => b && typeof b.path === "string") : [];
}

export function addBookmark(path: string, label?: string): Bookmark[] {
  const list = readBookmarks();
  if (list.some((b) => b.path === path)) return list;
  const next = [...list, { path, label: label || baseName(path) || "/" }];
  writePref("files.bookmarks", next);
  return next;
}

export function removeBookmark(path: string): Bookmark[] {
  const next = readBookmarks().filter((b) => b.path !== path);
  writePref("files.bookmarks", next);
  return next;
}

export function readRecent(): string[] {
  const saved = readPref<string[]>("files.recent", []);
  return Array.isArray(saved) ? saved.filter((p) => typeof p === "string") : [];
}

export function recordRecent(path: string): string[] {
  const next = [path, ...readRecent().filter((p) => p !== path)].slice(0, MAX_RECENT);
  writePref("files.recent", next);
  return next;
}

export function readViewMode(): ViewMode {
  return readPref<string>("files.view", "list") === "grid" ? "grid" : "list";
}

export function writeViewMode(mode: ViewMode) {
  writePref("files.view", mode);
}

export function readSort(): { field: SortField; dir: SortDir } {
  const saved = readPref<{ field?: SortField; dir?: SortDir }>("files.sort", {});
  const validFields: SortField[] = ["name", "size", "modified", "kind", "permissions"];
  const field = saved.field && validFields.includes(saved.field) ? saved.field : "name";
  const dir: SortDir = saved.dir === "desc" ? "desc" : "asc";
  return { field, dir };
}

export function writeSort(field: SortField, dir: SortDir) {
  writePref("files.sort", { field, dir });
}

export function readColumns(): ColumnWidths {
  const saved = readPref<Partial<ColumnWidths>>("files.columns", {});
  const clamp = (v: unknown, fallback: number) =>
    typeof v === "number" && Number.isFinite(v) ? Math.max(64, Math.min(260, Math.round(v))) : fallback;
  return {
    size: clamp(saved.size, DEFAULT_COLUMNS.size),
    modified: clamp(saved.modified, DEFAULT_COLUMNS.modified),
    kind: clamp(saved.kind, DEFAULT_COLUMNS.kind),
    permissions: clamp(saved.permissions, DEFAULT_COLUMNS.permissions),
  };
}

export function writeColumns(cols: ColumnWidths) {
  writePref("files.columns", cols);
}
