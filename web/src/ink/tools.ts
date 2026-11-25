// What the hand holds: the tool, its colour and width, and whether a finger writes.
// Kept per device, shared by every page that is written on.

import type { Stroke, Tool } from "./model";

export const COLOURS: Record<Stroke["tool"], string[]> = {
  pen: ["#1c1c1c", "#d1343b", "#1f5fd1", "#1e8a4c"],
  marker: ["#ffd400", "#ff7a90", "#5cc8ff", "#8ee37d"],
};
/** Fractions of the page width. */
export const WIDTHS: Record<Stroke["tool"], number[]> = { pen: [0.0016, 0.0025, 0.0042], marker: [0.011, 0.018, 0.028] };
/** How near the eraser has to come, as a fraction of the page width. */
export const ERASER_REACH = 0.012;

interface Kept {
  lastWriting: Stroke["tool"];
  colour: Record<Stroke["tool"], number>;
  width: Record<Stroke["tool"], number>;
  finger: boolean;
}

const KEY = "labdeck.ink";

export class InkTools {
  tool: Tool = "hand";
  private kept: Kept = { lastWriting: "pen", colour: { pen: 0, marker: 0 }, width: { pen: 1, marker: 1 }, finger: false };
  private listeners = new Set<() => void>();

  constructor() {
    try {
      const raw = JSON.parse(localStorage.getItem(KEY) ?? "null") as Partial<Kept> | null;
      if (raw) this.kept = { ...this.kept, ...raw, colour: { ...this.kept.colour, ...raw.colour }, width: { ...this.kept.width, ...raw.width } };
    } catch {
      // nothing kept, or storage is not there
    }
  }

  get lastWriting() {
    return this.kept.lastWriting;
  }
  get finger() {
    return this.kept.finger;
  }
  /** The tool whose colour and width the palette shows. */
  get shown(): Stroke["tool"] {
    return this.tool === "pen" || this.tool === "marker" ? this.tool : this.kept.lastWriting;
  }
  colourIndex(tool: Stroke["tool"]) {
    return Math.min(this.kept.colour[tool] ?? 0, COLOURS[tool].length - 1);
  }
  widthIndex(tool: Stroke["tool"]) {
    return Math.min(this.kept.width[tool] ?? 1, WIDTHS[tool].length - 1);
  }
  colour(tool: Stroke["tool"]) {
    return COLOURS[tool][this.colourIndex(tool)];
  }
  width(tool: Stroke["tool"]) {
    return WIDTHS[tool][this.widthIndex(tool)];
  }

  pick(tool: Tool) {
    this.tool = tool;
    if (tool === "pen" || tool === "marker") this.kept.lastWriting = tool;
    this.changed();
  }
  setColour(index: number) {
    this.kept.colour[this.shown] = index;
    this.changed();
  }
  setWidth(index: number) {
    this.kept.width[this.shown] = index;
    this.changed();
  }
  setFinger(on: boolean) {
    this.kept.finger = on;
    this.changed();
  }

  subscribe(listener: () => void): () => void {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  }

  private changed() {
    try {
      localStorage.setItem(KEY, JSON.stringify(this.kept));
    } catch {
      // lasts until the page is closed
    }
    for (const listener of [...this.listeners]) listener();
  }
}
