// Texts edited here and not saved yet, by file. A window may close and open again over them, and the
// browser may end the page: a system short of memory does, without asking.

import type { TextData } from "./FilePreviewBody";

export interface Draft {
  draft: string;
  /** The file as it was read, which says whether it was changed since. */
  data: TextData;
}

const PREFIX = "labdeck.text-draft:";
const WRITE_MS = 400;
/** Of the browser's store, which is small and shared, no more than this for one file. */
const LARGEST = 1_000_000;
const KEPT_MS = 14 * 24 * 60 * 60 * 1000;

const drafts = new Map<string, Draft>();
/** The stored ones that are this page's to throw away: it wrote them, or gave them back. */
const own = new Set<string>();
const timers = new Map<string, ReturnType<typeof setTimeout>>();

function stored(path: string): Draft | undefined {
  try {
    const kept = JSON.parse(localStorage.getItem(PREFIX + path) ?? "null") as (Draft & { at: number }) | null;
    return kept && Date.now() - kept.at < KEPT_MS ? { draft: kept.draft, data: kept.data } : undefined;
  } catch {
    return undefined;
  }
}

/** Only looks: another window may be writing it. */
export function draftOf(path: string): Draft | undefined {
  return drafts.get(path) ?? stored(path);
}

/** For an editor that goes on with it, and may then throw it away. */
export function takeDraft(path: string): Draft | undefined {
  const draft = draftOf(path);
  if (draft) own.add(path);
  return draft;
}

export function keepDraft(path: string, draft: Draft) {
  drafts.set(path, draft);
  clearTimeout(timers.get(path));
  timers.set(path, setTimeout(() => write(path, draft), WRITE_MS));
}

function write(path: string, draft: Draft) {
  timers.delete(path);
  own.add(path);
  try {
    if (draft.draft.length + draft.data.text.length > LARGEST) localStorage.removeItem(PREFIX + path);
    else localStorage.setItem(PREFIX + path, JSON.stringify({ ...draft, at: Date.now() }));
  } catch {
    // No room: it lasts as long as the page.
  }
}

export function forgetDraft(path: string) {
  drafts.delete(path);
  clearTimeout(timers.get(path));
  timers.delete(path);
  // Another window may be writing in the same file.
  if (!own.delete(path)) return;
  try {
    localStorage.removeItem(PREFIX + path);
  } catch {
    // There was none.
  }
}

// Those nobody came back to give their room back.
try {
  for (const key of Object.keys(localStorage)) if (key.startsWith(PREFIX) && !stored(key.slice(PREFIX.length))) localStorage.removeItem(key);
} catch {
  // The store cannot be read.
}
