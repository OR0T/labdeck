// Handwriting the server may not have, kept on this device for a page that ended before it was saved.
// Each open paper has an entry of its own, so that two windows on one do not write over each other.

import type { Change, NotesIo } from "../ink/notebook";

const PREFIX = "labdeck.ink-left:";
const ID = 16;
const KEPT_MS = 60 * 24 * 60 * 60 * 1000;

type Entry = Change & { at: number };

function read(key: string): Entry | null {
  try {
    const entry = JSON.parse(localStorage.getItem(key) ?? "null") as Entry | null;
    return entry && Date.now() - entry.at < KEPT_MS ? entry : null;
  } catch {
    return null;
  }
}

function keys(): string[] {
  try {
    return Object.keys(localStorage).filter((key) => key.startsWith(PREFIX));
  } catch {
    return [];
  }
}

function remove(key: string) {
  try {
    localStorage.removeItem(key);
  } catch {
    // There was none.
  }
}

export function leftOf(path: string): Required<Pick<NotesIo, "keep" | "kept">> {
  const id = Array.from(crypto.getRandomValues(new Uint8Array(ID / 2)), (byte) => byte.toString(16).padStart(2, "0")).join("");
  const own = PREFIX + id + path;
  let taken: string[] = [];
  return {
    kept() {
      for (const key of keys()) if (!read(key)) remove(key);
      taken = keys().filter((key) => key.slice(PREFIX.length + ID) === path);
      return taken.map((key) => read(key)!);
    },
    keep(change) {
      if (!change) {
        for (const key of [own, ...taken]) remove(key);
        taken = [];
        return;
      }
      try {
        localStorage.setItem(own, JSON.stringify({ ...change, at: Date.now() }));
        // What was taken over is in this one now.
        for (const key of taken) remove(key);
        taken = [];
      } catch {
        // No room: an older state of it is no better than none, but does no harm either.
      }
    },
  };
}
