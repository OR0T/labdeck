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
}

export type Status = "loading" | "saved" | "saving" | "failed";

const SAVE_AFTER_MS = 1000;

interface Step {
  page: string;
  before: Stroke[];
  after: Stroke[];
}

export class Notebook {
  status: Status = "loading";
  /** The notes were replaced by another device's; the last strokes here were not saved. */
  replaced = false;
  private pages: Notes["pages"] = {};
  private rev = 0;
  private dirty = false;
  private saving = false;
  private leaving = false;
  private timer: ReturnType<typeof setTimeout> | undefined;
  private done: Step[] = [];
  private undone: Step[] = [];
  private listeners = new Set<() => void>();
  private disposed = false;

  constructor(private io: NotesIo) {}

  async load(): Promise<void> {
    const notes = await this.io.load();
    this.rev = notes.rev;
    this.pages = notes.pages;
    this.status = "saved";
    this.tell();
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

  /** Puts `strokes` in place of the page's own; used by the eraser. */
  replace(page: string, strokes: Stroke[]) {
    this.done.push({ page, before: this.page(page), after: strokes });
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
    if (this.saving || !this.dirty) return;
    this.saving = true;
    this.dirty = false;
    this.say("saving");
    try {
      const stored = await this.io.save({ version: 1, rev: this.rev, pages: this.pages }, this.leaving);
      this.rev = stored.rev;
      this.say(this.dirty ? "saving" : "saved");
    } catch (error) {
      if (this.io.stale(error)) {
        // Another device wrote first. Its notes win; what was drawn here since is dropped.
        try {
          const notes = await this.io.load();
          this.rev = notes.rev;
          this.pages = notes.pages;
          this.done = [];
          this.undone = [];
          this.dirty = false;
          this.replaced = true;
          this.say("saved");
        } catch {
          this.dirty = true;
          this.say("failed");
        }
      } else {
        this.dirty = true;
        this.saving = false;
        this.say("failed");
        return;
      }
    }
    this.saving = false;
    // Strokes that came while this save was out: at once when leaving, since a hidden
    // page's timers may never run.
    if (this.dirty && !this.disposed) {
      if (this.leaving) void this.flush();
      else this.timer = setTimeout(() => void this.flush(), SAVE_AFTER_MS);
    }
  }

  /** The page is seen again: saving goes back to waiting a moment. */
  back() {
    this.leaving = false;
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
    clearTimeout(this.timer);
    this.timer = setTimeout(() => void this.flush(), SAVE_AFTER_MS);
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
