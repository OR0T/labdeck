// The lines held in the page: a window on the file, grown at either end and trimmed at the
// other, so the browser holds a few thousand lines of a file of any size.

import type { Line, Page } from "./api";

export const KEPT = 3000;

export interface Held {
  lines: Line[];
  /** The bytes the window covers: matching lines only may be in it. */
  from: number;
  to: number;
}

export const empty: Held = { lines: [], from: 0, to: 0 };

export function atStart(page: Page): Held {
  return held(page.lines, 0, page.next);
}

export function atEnd(page: Page, size: number): Held {
  return held(page.lines, page.next, size);
}

/** An unfinished last line is read again, so `to` stops before it. */
function held(lines: Line[], from: number, to: number): Held {
  const last = lines[lines.length - 1];
  return { lines, from, to: last && !last.nl && last.e >= to ? last.o : to };
}

export function append(window: Held, page: Page): Held {
  const first = page.lines[0]?.o ?? Infinity;
  let lines = window.lines.filter((l) => l.o < first && l.o < window.to).concat(page.lines);
  let from = window.from;
  if (lines.length > KEPT) {
    lines = lines.slice(lines.length - KEPT);
    from = lines[0].o;
  }
  return held(lines, from, Math.max(page.next, window.to));
}

export function prepend(window: Held, page: Page): Held {
  let lines = page.lines.concat(window.lines);
  let to = window.to;
  if (lines.length > KEPT) {
    lines = lines.slice(0, KEPT);
    to = lines[lines.length - 1].e;
  }
  return { lines, from: page.next, to };
}

/** True when the line the window ended with is not there any more: the file was rewritten. */
export function rewritten(last: Line, again: Page): boolean {
  const same = again.lines[0];
  return !same || same.o !== last.o || !same.t.startsWith(last.t);
}
