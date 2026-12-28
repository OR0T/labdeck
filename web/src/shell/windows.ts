// The windows of the desktop: which are open, where, and in what order. Plain values and
// functions from one state to the next, so the same rules hold for a mouse, a finger and a key.

export type App = "terminal" | "files" | "machine" | "reviews" | "papers" | "programs" | "agents" | "settings";

export const HOME: Record<App, string> = { terminal: "/sessions", files: "/files", machine: "/machine", reviews: "/reviews", papers: "/papers", programs: "/programs", agents: "/agents", settings: "/settings" };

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
  /** Put in a half or a quarter of the space by dropping it at an edge; `x` to `h` are that part. */
  zone?: Zone;
  /** Where it was before it was put in a zone, to go back to when it is taken out. */
  was?: Rect;
  /** The desktop it is on, by its place in the list; the first when none is said. */
  space?: number;
}

export interface Desk {
  /** From the back to the front. */
  windows: Win[];
  /** The id of the next window: never used twice. */
  next: number;
  /** Where the zones meet, as shares of the width and the height: the line between two windows
   *  put side by side, which both follow when it is dragged. Halves until it is. */
  split?: Split;
  /** The desktops, each by its name ("" until one is given); one until another is added. */
  spaces?: string[];
  /** The desktop shown, by its place in the list. */
  space?: number;
  /** The space the windows were last fitted to: that of another screen, when it was used there. */
  area?: Area;
}

export interface Split {
  x: number;
  y: number;
}
const HALVES: Split = { x: 0.5, y: 0.5 };

/** The space windows live in: the screen without the menu bar and the Dock. */
export interface Area {
  w: number;
  h: number;
}

export const EMPTY: Desk = { windows: [], next: 1 };
export const MIN_W = 360;
export const MIN_H = 240;

const PREFIXES: [string, App][] = [["/sessions", "terminal"], ["/s/", "terminal"], ["/files", "files"], ["/machine", "machine"], ["/reviews", "reviews"], ["/papers", "papers"], ["/programs", "programs"], ["/agents", "agents"], ["/settings", "settings"]];

export function appOf(path: string): App {
  const [place, query = ""] = path.split("?");
  // The reader is shown the way a review is, but it is opened from the papers and belongs there.
  if (place === "/reviews/open" && new URLSearchParams(query).get("from") === "papers") return "papers";
  return PREFIXES.find(([prefix]) => place === prefix || place.startsWith(prefix.endsWith("/") ? prefix : `${prefix}/`))?.[1] ?? "terminal";
}

/** The last one that fits, as `findLast` would give it (Safari 15 has none). */
export const last = (windows: Win[], fits: (win: Win) => boolean) => [...windows].reverse().find(fits);

export const spacesOf = (desk: Desk) => (desk.spaces?.length ? desk.spaces : [""]);
/** The desktop shown. */
export const shownSpace = (desk: Desk) => Math.min(Math.max(desk.space ?? 0, 0), spacesOf(desk).length - 1);
export const spaceOf = (win: Win) => win.space ?? 0;
/** On the desktop shown and not put away. */
export const onScreen = (desk: Desk, win: Win) => !win.min && spaceOf(win) === shownSpace(desk);
/** The window in front, if any is on the screen. */
export const topmost = (desk: Desk) => last(desk.windows, (win) => onScreen(desk, win));

/** What is left of `rect` once `over` lies on it. */
function uncovered(rect: Rect, over: Rect): Rect[] {
  const [left, top, right, bottom] = [Math.max(rect.x, over.x), Math.max(rect.y, over.y), Math.min(rect.x + rect.w, over.x + over.w), Math.min(rect.y + rect.h, over.y + over.h)];
  if (left >= right || top >= bottom) return [rect];
  return [
    { x: rect.x, y: rect.y, w: rect.w, h: top - rect.y },
    { x: rect.x, y: bottom, w: rect.w, h: rect.y + rect.h - bottom },
    { x: rect.x, y: top, w: left - rect.x, h: bottom - top },
    { x: right, y: top, w: rect.x + rect.w - right, h: bottom - top },
  ].filter((part) => part.w > 0 && part.h > 0);
}

/** The windows on the screen of which nothing shows, for the windows in front of them. `gone`
 *  is one that no longer hides anything, as it is on its way out. */
export function covered(desk: Desk, area: Area, gone?: number): Set<number> {
  const hidden = new Set<number>();
  const above: Rect[] = [];
  for (let index = desk.windows.length - 1; index >= 0; index--) {
    const win = desk.windows[index];
    if (!onScreen(desk, win)) continue;
    const rect = win.full ? { x: 0, y: 0, w: area.w, h: area.h } : { x: win.x, y: win.y, w: win.w, h: win.h };
    if (above.reduce((left, over) => left.flatMap((part) => uncovered(part, over)), [rect]).length === 0) hidden.add(win.id);
    if (win.id !== gone) above.push(rect);
  }
  return hidden;
}

const clamp = (value: number, low: number, high: number) => Math.min(Math.max(value, low), Math.max(low, high));

/** How much of a window stays in the space when it is moved past an edge, so that it can be taken
 *  again: the height of its title bar, and this much of its width. */
const BAR = 32;
const KEEP = 96;

/** Within reach, as on a Mac: a window goes past the sides and the bottom as far as it is moved,
 *  keeping a piece of its title bar in the space, and never above the top. Its size is one that can
 *  be used and no larger than the space. */
function reachable(win: Win, area: Area): Win {
  const w = clamp(win.w, Math.min(MIN_W, area.w), area.w);
  const h = clamp(win.h, Math.min(MIN_H, area.h), area.h);
  return { ...win, w, h, x: clamp(win.x, Math.min(0, KEEP - w), Math.max(0, area.w - KEEP)), y: clamp(win.y, 0, Math.max(0, area.h - BAR)) };
}

/** Where a window can be taken to change its size. */
export type Handle = "left" | "right" | "top" | "bottom" | "top-left" | "top-right" | "bottom-left" | "bottom-right";
export type Rect = Pick<Win, "x" | "y" | "w" | "h">;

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
/** A new window, on the desktop shown. */
export function open(desk: Desk, path: string, area: Area): Desk {
  const win: Win = { id: desk.next, path, x: 0, y: 0, w: area.w, h: area.h, min: false, full: false, space: shownSpace(desk) };
  return { ...desk, windows: [...desk.windows, win], next: desk.next + 1 };
}

/** The window in front, from the Dock if it was put away, and its desktop shown. */
export function front(desk: Desk, id: number): Desk {
  const win = desk.windows.find((one) => one.id === id);
  if (!win) return desk;
  const shown = { ...desk, space: spaceOf(win) };
  if (desk.windows.at(-1) === win && !win.min) return shownSpace(desk) === spaceOf(win) ? desk : shown;
  return { ...shown, windows: [...desk.windows.filter((one) => one !== win), { ...win, min: false }] };
}

/** Another desktop, shown at once unless `show` is false. */
export const addSpace = (desk: Desk, show = true): Desk => ({ ...desk, spaces: [...spacesOf(desk), ""], space: show ? spacesOf(desk).length : shownSpace(desk) });

export const showSpace = (desk: Desk, space: number): Desk => (space >= 0 && space < spacesOf(desk).length ? { ...desk, space } : desk);

export const nameSpace = (desk: Desk, space: number, name: string): Desk => ({ ...desk, spaces: spacesOf(desk).map((one, index) => (index === space ? name.trim() : one)) });

/** A desktop taken away: its windows go to the one before it (the next, for the first). */
export function removeSpace(desk: Desk, space: number): Desk {
  const spaces = spacesOf(desk);
  if (spaces.length < 2 || space < 0 || space >= spaces.length) return desk;
  const to = Math.max(space - 1, 0);
  const moved = (at: number) => (at === space ? to : at > space ? at - 1 : at);
  return { ...desk, spaces: spaces.filter((_, index) => index !== space), space: moved(shownSpace(desk)), windows: desk.windows.map((win) => ({ ...win, space: moved(spaceOf(win)) })) };
}

/** A desktop moved to another place in the strip: its windows and the shown mark go with it. */
export function moveSpace(desk: Desk, from: number, to: number): Desk {
  const spaces = spacesOf(desk);
  if (from === to || from < 0 || from >= spaces.length || to < 0 || to >= spaces.length) return desk;
  const next = [...spaces];
  const [taken] = next.splice(from, 1);
  next.splice(to, 0, taken);
  const moved = (at: number) => {
    if (at === from) return to;
    if (from < to && at > from && at <= to) return at - 1;
    if (from > to && at >= to && at < from) return at + 1;
    return at;
  };
  return {
    ...desk,
    spaces: next,
    space: moved(shownSpace(desk)),
    windows: desk.windows.map((win) => ({ ...win, space: moved(spaceOf(win)) })),
  };
}

/** A window taken to another desktop, which stays where it is. */
export const moveToSpace = (desk: Desk, id: number, space: number): Desk =>
  space >= 0 && space < spacesOf(desk).length ? change(desk, id, (win) => ({ ...win, space, zone: undefined, was: undefined })) : desk;

export const close = (desk: Desk, id: number): Desk => ({ ...desk, windows: desk.windows.filter((win) => win.id !== id) });

export const minimise = (desk: Desk, id: number): Desk => change(desk, id, (win) => ({ ...win, min: true }));

export const toggleFull = (desk: Desk, id: number): Desk => change(desk, id, (win) => ({ ...win, full: !win.full }));

/** Moved or sized by hand: it is a window of its own again, in no zone. */
export const place = (desk: Desk, id: number, rect: Partial<Rect>, area: Area): Desk =>
  change(desk, id, (win) => reachable({ ...win, ...rect, full: false, zone: undefined, was: undefined }, area));

/** A part of the space a window is put in, as Windows does: a half by a side, a quarter by a
 *  corner, all of it by the top. The bottom gives the lower half, and the top then the upper
 *  half over it (`top`). */
export type Zone = "left" | "right" | "top-left" | "top-right" | "bottom-left" | "bottom-right" | "top" | "bottom" | "full";
/** How near an edge of the space the pointer has to be to put a window there. */
export const EDGE = 8;
/** How far along a side, from either end, the pointer is at a corner. */
const CORNER = 40;

/** The zone the pointer is at, as a point in the space; past an edge counts as at it. */
export function zoneAt(x: number, y: number, area: Area): Zone | null {
  const side = x <= EDGE ? "left" : x >= area.w - EDGE ? "right" : null;
  if (side) return y <= CORNER ? `top-${side}` : y >= area.h - CORNER ? `bottom-${side}` : side;
  return y <= EDGE ? "full" : y >= area.h - EDGE ? "bottom" : null;
}


/** The part of the space a zone is, the zones meeting at `split`. */
export function zoneRect(zone: Zone, area: Area, split: Split = HALVES): Rect {
  const [cx, cy] = [Math.round(area.w * split.x), Math.round(area.h * split.y)];
  const right = zone.endsWith("right");
  const [x, w] = zone === "full" || zone === "top" || zone === "bottom" ? [0, area.w] : right ? [cx, area.w - cx] : [0, cx];
  if (zone === "full" || zone === "left" || zone === "right") return { x, y: 0, w, h: area.h };
  const bottom = zone.startsWith("bottom");
  return { x, y: bottom ? cy : 0, w, h: bottom ? area.h - cy : cy };
}

const rectOf = ({ x, y, w, h }: Rect): Rect => ({ x, y, w, h });

/** The zone a window goes to at an edge, given the others: at the top, while another window has
 *  the lower half, it takes the upper half over it rather than all of the space. */
export function zoneFor(desk: Desk, id: number, zone: Zone): Zone {
  const below = desk.windows.some((win) => win.id !== id && onScreen(desk, win) && !win.full && win.zone === "bottom");
  return zone === "full" && below ? "top" : zone;
}

/** The zones on each side of the line across the width, and of the line across the height. */
const LEFT: Zone[] = ["left", "top-left", "bottom-left"];
const RIGHT: Zone[] = ["right", "top-right", "bottom-right"];
const TOP: Zone[] = ["top-left", "top-right", "top"];
const BOTTOM: Zone[] = ["bottom-left", "bottom-right", "bottom"];

/** Where the lines are for a window put in `zone`: a line dragged aside is kept while a window
 *  on its other side still meets it there, and is back at the half when none does. */
function splitFor(desk: Desk, id: number, zone: Zone): Split {
  const split = desk.split ?? HALVES;
  const others = new Set(desk.windows.filter((win) => win.id !== id && onScreen(desk, win) && !win.full && win.zone).map((win) => win.zone));
  const alone = (mine: Zone[], theirs: Zone[]) => mine.includes(zone) && !theirs.some((other) => others.has(other));
  return {
    x: alone(LEFT, RIGHT) || alone(RIGHT, LEFT) ? HALVES.x : split.x,
    y: alone(TOP, BOTTOM) || alone(BOTTOM, TOP) ? HALVES.y : split.y,
  };
}

/** Puts a window in a zone. Where it was before is kept once, so one moved from zone to zone
 *  still goes back to where it was first. */
export function snap(desk: Desk, id: number, zone: Zone, area: Area): Desk {
  if (zone === "full") return change(desk, id, (win) => ({ ...win, full: true }));
  const split = splitFor(desk, id, zone);
  const laid = { ...desk, split, windows: desk.windows.map((win) => (win.zone && win.id !== id ? { ...win, ...zoneRect(win.zone, area, split) } : win)) };
  return change(laid, id, (win) => ({ ...win, full: false, zone, was: win.was ?? rectOf(win), ...zoneRect(zone, area, split) }));
}

/** A line between windows put side by side: across the width (`x`) or the height (`y`), at `at`,
 *  running from `from` to `to` along the other way. */
export interface Divider {
  axis: keyof Split;
  at: number;
  from: number;
  to: number;
}

/** The lines between windows put side by side, where a window on the screen is in a zone on each
 *  side of them. */
export function dividers(desk: Desk, area: Area): Divider[] {
  const split = desk.split ?? HALVES;
  const [cx, cy] = [Math.round(area.w * split.x), Math.round(area.h * split.y)];
  const on = new Set(desk.windows.filter((win) => onScreen(desk, win) && !win.full && win.zone).map((win) => win.zone));
  const any = (...zones: Zone[]) => zones.some((zone) => on.has(zone));
  const found: Divider[] = [];
  // Between the left and the right: above the line across, below it, or both.
  const upper = any("left", "top-left") && any("right", "top-right");
  const lower = any("left", "bottom-left") && any("right", "bottom-right");
  if (upper || lower) found.push({ axis: "x", at: cx, from: upper ? 0 : cy, to: lower ? area.h : cy });
  // Between the top and the bottom: on the left, on the right, or both.
  const left = any("top-left", "top") && any("bottom-left", "bottom");
  const right = any("top-right", "top") && any("bottom-right", "bottom");
  if (left || right) found.push({ axis: "y", at: cy, from: left ? 0 : cx, to: right ? area.w : cx });
  return found;
}

/** The handles of a window in a zone that lie along a line it shares with the window beside it:
 *  the line is what is taken there, so they are left out and only it is drawn. */
export function alongLines(win: Win, lines: Divider[]): Set<Handle> {
  const along = new Set<Handle>();
  if (!win.zone || win.full || win.min) return along;
  const ends = (start: number, length: number, from: number, to: number) => start < to && start + length > from;
  for (const { axis, at, from, to } of lines) {
    if (axis === "x" && ends(win.y, win.h, from, to)) {
      const side = win.x + win.w === at ? "right" : win.x === at ? "left" : null;
      if (side) for (const handle of [side, `top-${side}`, `bottom-${side}`] as Handle[]) along.add(handle);
    } else if (axis === "y" && ends(win.x, win.w, from, to)) {
      const end = win.y + win.h === at ? "bottom" : win.y === at ? "top" : null;
      if (end) for (const handle of [end, `${end}-left`, `${end}-right`] as Handle[]) along.add(handle);
    }
  }
  return along;
}

/** The share of the space a side of a line keeps, where that is less than the least a window can
 *  be used at: a line in a narrow space still has somewhere to go. */
const SIDE = 1 / 3;

/** The line between the zones dragged to `at`: every window in a zone follows it, and none is
 *  made smaller than can be used, or than a third of the space where that is less. */
export function divide(desk: Desk, axis: keyof Split, at: number, area: Area): Desk {
  const [size, usable] = axis === "x" ? [area.w, MIN_W] : [area.h, MIN_H];
  const least = Math.min(usable, size * SIDE);
  const share = clamp(at / size, least / size, 1 - least / size);
  const split = { ...(desk.split ?? HALVES), [axis]: share };
  return { ...desk, split, windows: desk.windows.map((win) => (win.zone ? { ...win, ...zoneRect(win.zone, area, split) } : win)) };
}

/** How much of the space a window that only ever had all of it takes when taken out. */
const FLOATING = 2 / 3;

/** The size a window has when it is taken out of a zone or out of filling the space. */
export function floating(win: Win, area: Area): Pick<Rect, "w" | "h"> {
  const kept = win.was ?? win;
  if (kept.w < area.w || kept.h < area.h) return { w: kept.w, h: kept.h };
  return { w: Math.round(area.w * FLOATING), h: Math.round(area.h * FLOATING) };
}

/** Whether taking it by its title bar takes it out first: it fills the space, or a zone of it. */
export const liftable = (win: Win, area: Area) => win.full || win.zone !== undefined || (win.w >= area.w && win.h >= area.h);

/**
 * Taken by its title bar out of a zone or out of filling the space, a window gets back the size
 * it had, with the pointer `at` (a point in the space) on its bar where it was: at `share` of the
 * width and `down` below the top.
 */
export function lift(desk: Desk, id: number, at: [number, number], share: number, down: number, area: Area): Desk {
  return change(desk, id, (win) => {
    const { w, h } = floating(win, area);
    return reachable({ ...win, full: false, zone: undefined, was: undefined, w, h, x: Math.round(at[0] - share * w), y: Math.round(at[1] - down) }, area);
  });
}

export function moved(desk: Desk, id: number, path: string): Desk {
  return desk.windows.some((win) => win.id === id && win.path !== path) ? change(desk, id, (win) => ({ ...win, path })) : desk;
}

/** The space changed: every window stays within reach, one that had all of `was` has all of it
 *  again, and one in a zone has that zone of the new space. */
export const fit = (desk: Desk, area: Area, was = desk.area): Desk => ({
  ...desk,
  area,
  windows: desk.windows.map((win) =>
    win.zone ? { ...win, ...zoneRect(win.zone, area, desk.split) } : reachable(was && win.x === 0 && win.y === 0 && win.w === was.w && win.h === was.h ? { ...win, w: area.w, h: area.h } : win, area),
  ),
});

export interface Spot {
  x: number;
  y: number;
  scale: number;
}
/** Room left around each window when all are shown at once. */
const AROUND = 28;

/** Where each window goes when all are shown at once: a grid, every window whole and no larger than it is.
 *  A window that fills the screen has all of `whole`, of which `area` may be a part. */
export function spread(windows: Win[], area: Area, whole = area): Map<number, Spot> {
  const cols = Math.ceil(Math.sqrt(windows.length));
  const rows = Math.ceil(windows.length / Math.max(cols, 1));
  const [cw, ch] = [area.w / cols, area.h / rows];
  return new Map(
    windows.map((win, index) => {
      const [w, h] = win.full ? [whole.w, whole.h] : [win.w, win.h];
      const scale = Math.min(1, (cw - 2 * AROUND) / w, (ch - 2 * AROUND) / h);
      const x = (index % cols) * cw + (cw - w * scale) / 2;
      const y = Math.floor(index / cols) * ch + (ch - h * scale) / 2;
      return [win.id, { x, y, scale }];
    }),
  );
}
