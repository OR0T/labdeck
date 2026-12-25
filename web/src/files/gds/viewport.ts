// Where the window on the layout is: its centre in database units, and CSS pixels to one unit.
// The layout's y points up.

export interface View {
  cx: number;
  cy: number;
  s: number;
}
export interface Size {
  w: number;
  h: number;
}
export type Box = [number, number, number, number];

export const toScreen = (v: View, size: Size, x: number, y: number): [number, number] => [
  (x - v.cx) * v.s + size.w / 2,
  size.h / 2 - (y - v.cy) * v.s,
];

export const toWorld = (v: View, size: Size, sx: number, sy: number): [number, number] => [
  v.cx + (sx - size.w / 2) / v.s,
  v.cy - (sy - size.h / 2) / v.s,
];

/** Zooms by `factor`, keeping what is under the pointer where it is. */
export function zoomAt(v: View, size: Size, sx: number, sy: number, factor: number): View {
  const s = Math.min(1e5, Math.max(1e-9, v.s * factor));
  const [x, y] = toWorld(v, size, sx, sy);
  return { s, cx: x - (sx - size.w / 2) / s, cy: y + (sy - size.h / 2) / s };
}

export function fitView([x0, y0, x1, y1]: Box, size: Size): View {
  const s = 0.95 * Math.min(size.w / Math.max(x1 - x0, 1), size.h / Math.max(y1 - y0, 1));
  return { cx: (x0 + x1) / 2, cy: (y0 + y1) / 2, s: Math.min(1e5, Math.max(1e-9, s)) };
}

export function visible(v: View, size: Size): Box {
  const [x0, y1] = toWorld(v, size, 0, 0);
  const [x1, y0] = toWorld(v, size, size.w, size.h);
  return [x0, y0, x1, y1];
}

export const inside = (a: Box, b: Box) => a[0] >= b[0] && a[1] >= b[1] && a[2] <= b[2] && a[3] <= b[3];

export const grown = ([x0, y0, x1, y1]: Box, by: number): Box => {
  const dx = (x1 - x0) * by;
  const dy = (y1 - y0) * by;
  return [x0 - dx, y0 - dy, x1 + dx, y1 + dy];
};

const short = (v: number) => String(Number(v.toFixed(3)));

/** A length in metres, in nm below a micrometre. */
export function lengthText(metres: number): string {
  const nm = metres * 1e9;
  return Math.abs(nm) < 999.9995 ? `${short(nm)} nm` : `${short(nm / 1000)} µm`;
}

/** The largest of 1, 2 or 5 times a power of ten that is not over `metres`. */
export function niceLength(metres: number): number {
  const power = 10 ** Math.floor(Math.log10(metres));
  const rest = metres / power;
  return (rest >= 5 ? 5 : rest >= 2 ? 2 : 1) * power;
}
