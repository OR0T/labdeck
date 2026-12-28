// The handwriting of one paper: its strokes by page, what can be undone, and saving.
// Knows nothing of the screen, so the reader here and the layer over another tool's
// pages share it.

import type { Notes, Stroke } from "./model";

export interface NotesIo {
  load(): Promise<Notes>;
  /** `leaving`: the page is going away, so the request has to outlive it. */
  save(notes: Notes, leaving: boolean): Promise<{ rev: number }>;
  /** Whether a failed save means another device wrote first. */
  stale(error: unknown): boolean;
  /** Keeps on this device what the server may not have, or nothing any more, for a page that ends
   *  before it could be saved. */
  keep?(change: Change | null): void;
  kept?(): Change | null;
}

/** The pages changed here, as they were on the server and as they are now. */
export interface Change {
  base: Notes["pages"];
  pages: Notes["pages"];
}

export type Status = "loading" | "saved" | "saving" | "failed";

const SAVE_AFTER_MS = 1000;

interface Step {
  page: string;
  before: Stroke[];
  after: Stroke[];
}

/** How long writing without a pause may go unsaved. */
const SAVE_AT_LATEST_MS = 3000;
const RETRY_AFTER_MS = 5000;

/** Alike for a stroke made here and the same one come back from the server, which writes its parts in
 *  another order. */
const same = (stroke: Stroke) => JSON.stringify(Object.entries(stroke).sort(([a], [b]) => (a < b ? -1 : 1)));

/**
 * What was changed here since `base`, done again on `theirs`: strokes added here are put
 * after theirs unless they have them already, strokes rubbed out here are taken out of
 * theirs. Tells whether anything was done at all.
 */
function merged(base: Notes["pages"], mine: Notes["pages"], theirs: Notes["pages"]): { pages: Notes["pages"]; changed: boolean } {
  const pages = { ...theirs };
  let changed = false;
  for (const page of new Set([...Object.keys(base), ...Object.keys(mine)])) {
    const before = base[page] ?? EMPTY;
    const now = mine[page] ?? EMPTY;
    if (before === now) continue;
    const there = theirs[page] ?? EMPTY;
    const [was, is, has] = [before, now, there].map((strokes) => new Set(strokes.map(same)));
    const added = now.filter((stroke) => !was.has(same(stroke)) && !has.has(same(stroke)));
    const left = there.filter((stroke) => !was.has(same(stroke)) || is.has(same(stroke)));
    if (added.length === 0 && left.length === there.length) continue;
    const next = [...left, ...added];
    if (next.length > 0) pages[page] = next;
    else delete pages[page];
    changed = true;
  }
  return { pages, changed };
}

export class Notebook {
  status: Status = "loading";
  /** Another device wrote first: its notes were loaded, and what was written here put on top. */
  replaced = false;
  private pages: Notes["pages"] = {};
  /** The pages as the server has them, as far as is known here. */
  private base: Notes["pages"] = {};
  private rev = 0;
  private dirty = false;
  private dirtySince = 0;
  private saving = false;
  private leaving = false;
  private timer: ReturnType<typeof setTimeout> | undefined;
  private done: Step[] = [];
  private undone: Step[] = [];
  private listeners = new Set<() => void>();
  private disposed = false;
  private retries = 120;

  constructor(private io: NotesIo) {}

  async load(): Promise<void> {
    this.take(await this.io.load());
    this.status = "saved";
    // Written here before, and not known to be saved when the page ended.
    const kept = this.io.kept?.();
    const mine = kept && merged(kept.base, kept.pages, this.pages);
    if (mine?.changed) {
      this.pages = mine.pages;
      this.dirty = true;
      this.status = "saving";
      this.timer = setTimeout(() => void this.flush(), 0);
    } else if (kept) this.io.keep?.(null);
    this.tell();
  }

  private keep() {
    if (!this.io.keep) return;
    const change: Change = { base: {}, pages: {} };
    for (const page of new Set([...Object.keys(this.base), ...Object.keys(this.pages)])) {
      if (this.base[page] === this.pages[page]) continue;
      if (this.base[page]) change.base[page] = this.base[page];
      if (this.pages[page]) change.pages[page] = this.pages[page];
    }
    this.io.keep(change);
  }

  /** The server's notes in place of what is here. Steps back into the old pages go with them. */
  private take(notes: Notes) {
    clearTimeout(this.timer);
    this.rev = notes.rev;
    this.pages = notes.pages;
    this.base = notes.pages;
    this.done = [];
    this.undone = [];
    this.dirty = false;
    this.dirtySince = 0;
  }

  subscribe(listener: () => void): () => void {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  }

  page(page: string): Stroke[] {
    return this.pages[page] ?? EMPTY;
  }

  get canUndo() {
    return this.done.length > 0;
  }
  get canRedo() {
    return this.undone.length > 0;
  }

  add(page: string, stroke: Stroke) {
    this.replace(page, [...this.page(page), stroke]);
  }

  /**
   * Puts `strokes` in place of the page's own; used by the eraser. `continued` makes it
   * part of the step before it, so one drag of the eraser is undone at once.
   */
  replace(page: string, strokes: Stroke[], continued = false) {
    const last = this.done[this.done.length - 1];
    if (continued && last?.page === page) last.after = strokes;
    else this.done.push({ page, before: this.page(page), after: strokes });
    this.undone = [];
    this.set(page, strokes);
  }

  undo() {
    const step = this.done.pop();
    if (!step) return;
    this.undone.push(step);
    this.set(step.page, step.before);
  }

  redo() {
    const step = this.undone.pop();
    if (!step) return;
    this.done.push(step);
    this.set(step.page, step.after);
  }

  /** Saves what is not saved yet, at once. */
  async flush(leaving = false): Promise<void> {
    clearTimeout(this.timer);
    if (leaving) this.leaving = true;
    if (leaving && (this.saving || this.dirty)) this.keep();
    if (this.saving || !this.dirty) return;
    this.saving = true;
    this.dirty = false;
    this.dirtySince = 0;
    const sent = this.pages;
    let again = false;
    this.say("saving");
    try {
      const stored = await this.io.save({ version: 1, rev: this.rev, pages: sent }, this.leaving);
      this.rev = stored.rev;
      this.base = sent;
      this.io.keep?.(null);
      this.say(this.dirty ? "saving" : "saved");
    } catch (error) {
      if (!this.io.stale(error)) {
        this.dirty = true;
        this.saving = false;
        this.keep();
        this.say("failed");
        this.later();
        return;
      }
      // Another device wrote first. Its notes are taken, with what was written here since
      // the last save done again on top, and that is saved as the revision after theirs.
      try {
        const notes = await this.io.load();
        const mine = merged(this.base, this.pages, notes.pages);
        this.take(notes);
        this.pages = mine.pages;
        this.dirty = mine.changed;
        this.replaced = true;
        again = mine.changed;
        this.say(mine.changed ? "saving" : "saved");
      } catch {
        this.dirty = true;
        this.saving = false;
        this.keep();
        this.say("failed");
        this.later();
        return;
      }
    }
    this.saving = false;
    // Strokes that came while this save was out: at once when the page is leaving or the
    // notebook is closed, since no timer will run for them then.
    if (!this.dirty) return;
    if (again || this.leaving || this.disposed) void this.flush();
    else this.timer = setTimeout(() => void this.flush(), SAVE_AFTER_MS);
  }

  /**
   * The page is seen again: saving goes back to waiting a moment, and notes another
   * device wrote meanwhile are shown, unless something here is still to be saved.
   */
  async back(): Promise<void> {
    this.leaving = false;
    const idle = () => !this.dirty && !this.saving && !this.disposed && this.status !== "loading";
    if (!idle()) return;
    try {
      const notes = await this.io.load();
      if (!idle() || notes.rev === this.rev) return;
      this.take(notes);
      this.tell();
    } catch {
      // the next save will tell
    }
  }

  /** Closed, nobody is left to press the button for it: tried again by itself, for ten minutes. */
  private later() {
    if (this.disposed && this.retries-- > 0) this.timer = setTimeout(() => void this.flush(), RETRY_AFTER_MS);
  }

  dispose() {
    this.disposed = true;
    clearTimeout(this.timer);
    this.listeners.clear();
  }

  private set(page: string, strokes: Stroke[]) {
    const next = { ...this.pages };
    if (strokes.length > 0) next[page] = strokes;
    else delete next[page];
    this.pages = next;
    this.dirty = true;
    this.replaced = false;
    this.leaving = false;
    // A moment after the last stroke, but writing that never pauses is saved all the same.
    this.dirtySince ||= Date.now();
    clearTimeout(this.timer);
    this.timer = setTimeout(() => void this.flush(), Math.max(0, Math.min(SAVE_AFTER_MS, SAVE_AT_LATEST_MS - (Date.now() - this.dirtySince))));
    // Not on disk until the save a moment later has answered.
    this.say("saving");
  }

  private say(status: Status) {
    this.status = status;
    this.tell();
  }

  private tell() {
    for (const listener of [...this.listeners]) listener();
  }
}

const EMPTY: Stroke[] = [];
