// The windows of the desktop: which are open, where, and in what order. Plain values and
// functions from one state to the next, so the same rules hold for a mouse, a finger and a key.

export type App = "terminal" | "files" | "machine" | "reviews" | "papers" | "settings";

export interface Win {
  id: number;
  /** Where the window is in the app: a path with its query. */
  path: string;
  x: number;
  y: number;
  w: number;
  h: number;
  /** Put away in the Dock. */
  min: boolean;
  /** Fills the screen; `x` to `h` keep the size to come back to. */
  full: boolean;
}

export interface Desk {
  /** From the back to the front. */
  windows: Win[];
  /** The id of the next window: never used twice. */
  next: number;
}

/** The space windows live in: the screen without the menu bar and the Dock. */
export interface Area {
  w: number;
  h: number;
}

export const EMPTY: Desk = { windows: [], next: 1 };
export const MIN_W = 360;
export const MIN_H = 240;

const PREFIXES: [string, App][] = [["/sessions", "terminal"], ["/s/", "terminal"], ["/files", "files"], ["/machine", "machine"], ["/reviews", "reviews"], ["/papers", "papers"], ["/settings", "settings"]];

export function appOf(path: string): App {
  const [place, query = ""] = path.split("?");
  // The reader is shown the way a review is, but it is opened from the papers and belongs there.
  if (place === "/reviews/open" && new URLSearchParams(query).get("from") === "papers") return "papers";
  return PREFIXES.find(([prefix]) => place === prefix || place.startsWith(prefix.endsWith("/") ? prefix : `${prefix}/`))?.[1] ?? "terminal";
}

/** The window in front, if any is on the screen. */
/** The last one that fits, as `findLast` would give it (Safari 15 has none). */
export const last = (windows: Win[], fits: (win: Win) => boolean) => [...windows].reverse().find(fits);
export const topmost = (desk: Desk) => last(desk.windows, (win) => !win.min);

const clamp = (value: number, low: number, high: number) => Math.min(Math.max(value, low), Math.max(low, high));

/** Wholly inside the space, so every edge can be taken hold of and none goes over the Dock. */
function within(win: Win, area: Area): Win {
  const w = clamp(win.w, Math.min(MIN_W, area.w), area.w);
  const h = clamp(win.h, Math.min(MIN_H, area.h), area.h);
  return { ...win, w, h, x: clamp(win.x, 0, area.w - w), y: clamp(win.y, 0, area.h - h) };
}

/** Where a window can be taken to change its size. */
export type Handle = "left" | "right" | "top-left" | "top-right" | "bottom-left" | "bottom-right";
type Rect = Pick<Win, "x" | "y" | "w" | "h">;

/** `start` with the edges of `handle` moved by the pointer; the edges across from them stay where they were. */
export function stretch(start: Rect, handle: Handle, dx: number, dy: number, area: Area): Rect {
  let { x, y, w, h } = start;
  if (handle.endsWith("left")) {
    x = clamp(start.x + dx, 0, start.x + start.w - MIN_W);
    w = start.x + start.w - x;
  } else if (handle.endsWith("right")) {
    w = clamp(start.w + dx, MIN_W, area.w - start.x);
  }
  if (handle.startsWith("top")) {
    y = clamp(start.y + dy, 0, start.y + start.h - MIN_H);
    h = start.y + start.h - y;
  } else if (handle.startsWith("bottom")) {
    h = clamp(start.h + dy, MIN_H, area.h - start.y);
  }
  return { x, y, w, h };
}

const change = (desk: Desk, id: number, how: (win: Win) => Win): Desk => ({ ...desk, windows: desk.windows.map((win) => (win.id === id ? how(win) : win)) });

/** A new window has the whole space: one thing at a time, until it is made smaller by hand. */
export function open(desk: Desk, path: string, area: Area): Desk {
  return { windows: [...desk.windows, { id: desk.next, path, x: 0, y: 0, w: area.w, h: area.h, min: false, full: false }], next: desk.next + 1 };
}

export function front(desk: Desk, id: number): Desk {
  const win = desk.windows.find((one) => one.id === id);
  if (!win || (desk.windows.at(-1) === win && !win.min)) return desk;
  return { ...desk, windows: [...desk.windows.filter((one) => one !== win), { ...win, min: false }] };
}

export const close = (desk: Desk, id: number): Desk => ({ ...desk, windows: desk.windows.filter((win) => win.id !== id) });

export const minimise = (desk: Desk, id: number): Desk => change(desk, id, (win) => ({ ...win, min: true }));

export const toggleFull = (desk: Desk, id: number): Desk => change(desk, id, (win) => ({ ...win, full: !win.full }));

export const place = (desk: Desk, id: number, rect: Partial<Pick<Win, "x" | "y" | "w" | "h">>, area: Area): Desk =>
  change(desk, id, (win) => within({ ...win, ...rect, full: false }, area));

export function snap(desk: Desk, id: number, side: "left" | "right", area: Area): Desk {
  const half = Math.floor(area.w / 2);
  return change(desk, id, (win) => ({ ...win, full: false, x: side === "left" ? 0 : half, y: 0, w: side === "left" ? half : area.w - half, h: area.h }));
}

export function moved(desk: Desk, id: number, path: string): Desk {
  return desk.windows.some((win) => win.id === id && win.path !== path) ? change(desk, id, (win) => ({ ...win, path })) : desk;
}

/** The icon of an application: its window comes to the front, or goes away when it is there already, or opens. */
export function activate(desk: Desk, app: App, home: string, area: Area): Desk {
  const own = last(desk.windows, (win) => appOf(win.path) === app);
  if (!own) return open(desk, home, area);
  return topmost(desk) === own ? minimise(desk, own.id) : front(desk, own.id);
}

/** The space changed: every window stays within reach, and one that had all of `was` has all of it again. */
export const fit = (desk: Desk, area: Area, was?: Area): Desk => ({
  ...desk,
  windows: desk.windows.map((win) => within(was && win.x === 0 && win.y === 0 && win.w === was.w && win.h === was.h ? { ...win, w: area.w, h: area.h } : win, area)),
});

export interface Spot {
  x: number;
  y: number;
  scale: number;
}
/** Room left around each window when all are shown at once. */
const AROUND = 28;

/** Where each window goes when all are shown at once: a grid, every window whole and no larger than it is. */
export function spread(windows: Win[], area: Area): Map<number, Spot> {
  const cols = Math.ceil(Math.sqrt(windows.length));
  const rows = Math.ceil(windows.length / Math.max(cols, 1));
  const [cw, ch] = [area.w / cols, area.h / rows];
  return new Map(
    windows.map((win, index) => {
      const [w, h] = win.full ? [area.w, area.h] : [win.w, win.h];
      const scale = Math.min(1, (cw - 2 * AROUND) / w, (ch - 2 * AROUND) / h);
      const x = (index % cols) * cw + (cw - w * scale) / 2;
      const y = Math.floor(index / cols) * ch + (ch - h * scale) / 2;
      return [win.id, { x, y, scale }];
    }),
  );
}
