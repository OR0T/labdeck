// Handwriting on a page. Points are fractions of the page's width and height, so the same
// notes fit any zoom and any screen.

export type Tool = "hand" | "pen" | "pencil" | "marker" | "eraser";

export interface Stroke {
  tool: "pen" | "pencil" | "marker";
  colour: string;
  /** A fraction of the page width. */
  width: number;
  /** x0, y0, x1, y1, … */
  points: number[];
  /** How hard the pen pressed at each point, 0 to 1. Absent for a mouse or a finger. */
  pressure?: number[];
  /** How far the pen leaned at each point, 0 upright to 1 flat. Absent where nothing leaned. */
  tilt?: number[];
  /** Which way it leaned at each point, in radians on the page. Kept with `tilt`. */
  azimuth?: number[];
}

export interface Notes {
  version: 1;
  rev: number;
  pages: Record<string, Stroke[]>;
  /** The name of this save, on its way to the server. */
  save?: string;
  /** The names of the last saves, from the server. */
  saves?: string[];
}

const tenth = (value: number) => Math.round(value * 10) / 10;

/** The stroke as an SVG path on a page `width` by `height` units large. */
export function pathOf(points: number[], width: number, height: number): string {
  let path = "";
  for (let i = 0; i + 1 < points.length; i += 2) {
    path += `${i === 0 ? "M" : "L"}${tenth(points[i] * width)} ${tenth(points[i + 1] * height)}`;
  }
  // One point alone is a dot: a line to itself, which round caps make visible.
  return points.length === 2 ? path + path.replace("M", "L") : path;
}

/**
 * Whether the point is within `reach` (a fraction of the page width) of the stroke.
 * `aspect` is the page's height over its width.
 */
export function hit(stroke: Stroke, x: number, y: number, reach: number, aspect: number): boolean {
  const p = stroke.points;
  const py = y * aspect;
  for (let i = 0; i + 1 < p.length; i += 2) {
    const ax = p[i];
    const ay = p[i + 1] * aspect;
    const last = i + 3 >= p.length;
    const bx = last ? ax : p[i + 2];
    const by = last ? ay : p[i + 3] * aspect;
    const dx = bx - ax;
    const dy = by - ay;
    const length = dx * dx + dy * dy;
    const along = length === 0 ? 0 : Math.max(0, Math.min(1, ((x - ax) * dx + (py - ay) * dy) / length));
    if (Math.hypot(x - (ax + along * dx), py - (ay + along * dy)) <= reach) return true;
  }
  return false;
}

export type Writing = Exclude<Tool, "hand">;

/**
 * How far a pen leans, 0 upright to 1 flat on the page, and which way, from a pointer event.
 * Browsers that know the angles give them; the others give the two tilts, in degrees.
 */
export function leanOf(event: { altitudeAngle?: number; azimuthAngle?: number; tiltX: number; tiltY: number }): { lean: number; azimuth: number } {
  if (typeof event.altitudeAngle === "number" && typeof event.azimuthAngle === "number") {
    return { lean: Math.min(1, Math.max(0, 1 - event.altitudeAngle / (Math.PI / 2))), azimuth: event.azimuthAngle };
  }
  if (!event.tiltX && !event.tiltY) return { lean: 0, azimuth: 0 };
  const x = Math.tan((event.tiltX * Math.PI) / 180);
  const y = Math.tan((event.tiltY * Math.PI) / 180);
  const altitude = Math.atan(1 / Math.hypot(x, y));
  return { lean: 1 - altitude / (Math.PI / 2), azimuth: Math.atan2(y, x) };
}

/**
 * What this kind of pointer does on a page, if anything. A Pencil always writes, as in a
 * notes app: with the hand chosen it uses the tool it wrote with last. A finger scrolls
 * unless asked to write, and a mouse writes only with a writing tool chosen.
 */
export function toolFor(pointerType: string, picked: { tool: Tool; lastWriting: Stroke["tool"]; finger: boolean }): Writing | null {
  if (pointerType === "pen") return picked.tool === "hand" ? picked.lastWriting : picked.tool;
  if (picked.tool === "hand") return null;
  if (pointerType === "touch" && !picked.finger) return null;
  return picked.tool;
}

const WIDEST = 4096;
/** iOS Safari draws nothing on a canvas of more than about 16.7 million pixels. */
const LARGEST = 12_000_000;

/**
 * The scale at which a page is drawn into a holder `cssWidth` wide: sharp for the screen
 * (up to two device pixels per CSS pixel), within what a phone's canvas can hold.
 */
export function drawScale(cssWidth: number, pixelRatio: number, pageWidth: number, pageHeight: number): number {
  const sharp = (cssWidth * Math.min(pixelRatio || 1, 2)) / pageWidth;
  return Math.min(sharp, WIDEST / pageWidth, Math.sqrt(LARGEST / (pageWidth * pageHeight)));
}
