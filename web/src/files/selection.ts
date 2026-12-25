// Pure selection, keyboard navigation, and type-to-find helpers.

import { entryKey, type FileEntry } from "./types";

export interface ClickMods {
  shift: boolean;
  meta: boolean;
  ctrl: boolean;
}

export function applyClickSelection(
  keys: string[],
  current: Set<string>,
  anchorIndex: number | null,
  clickedIndex: number,
  mods: ClickMods,
): { selected: Set<string>; anchor: number; focused: string } {
  const key = keys[clickedIndex];
  const toggle = mods.meta || mods.ctrl;

  if (mods.shift) {
    const start = anchorIndex !== null && anchorIndex >= 0 && anchorIndex < keys.length ? anchorIndex : 0;
    const lo = Math.min(start, clickedIndex);
    const hi = Math.max(start, clickedIndex);
    const next = toggle ? new Set(current) : new Set<string>();
    for (let i = lo; i <= hi; i++) next.add(keys[i]);
    return { selected: next, anchor: start, focused: key };
  }

  if (toggle) {
    const next = new Set(current);
    if (next.has(key)) next.delete(key);
    else next.add(key);
    return { selected: next, anchor: clickedIndex, focused: key };
  }

  return { selected: new Set([key]), anchor: clickedIndex, focused: key };
}

export function moveSelectionFocus(
  keys: string[],
  currentIndex: number,
  delta: number,
  extend: boolean,
  currentSelected: Set<string>,
  anchorIndex: number | null,
): { selected: Set<string>; anchor: number; focused: string; index: number } | null {
  if (keys.length === 0) return null;
  const base = currentIndex < 0 ? (delta > 0 ? 0 : keys.length - 1) : Math.max(0, Math.min(keys.length - 1, currentIndex + delta));
  const key = keys[base];

  if (extend) {
    const anchor = anchorIndex !== null && anchorIndex >= 0 && anchorIndex < keys.length ? anchorIndex : Math.max(0, currentIndex);
    const lo = Math.min(anchor, base);
    const hi = Math.max(anchor, base);
    const next = new Set<string>();
    for (let i = lo; i <= hi; i++) next.add(keys[i]);
    return { selected: next, anchor, focused: key, index: base };
  }

  // Keep currentSelected unused lint clean
  void currentSelected;
  return { selected: new Set([key]), anchor: base, focused: key, index: base };
}

/** Finds the first entry whose NFC-lowercased name starts with `prefix`, wrapping from `startIndex`. */
export function findByPrefix(entries: FileEntry[], prefix: string, startIndex: number): number {
  const needle = prefix.normalize("NFC").toLowerCase();
  if (!needle || entries.length === 0) return -1;
  const n = entries.length;
  const from = startIndex >= 0 && startIndex < n ? startIndex : 0;
  for (let step = 0; step < n; step++) {
    const idx = (from + step) % n;
    if (entries[idx].name.normalize("NFC").toLowerCase().startsWith(needle)) {
      return idx;
    }
  }
  return -1;
}

export function keysOf(entries: FileEntry[]): string[] {
  return entries.map(entryKey);
}
