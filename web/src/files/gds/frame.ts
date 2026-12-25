// A frame of the layout as the server sends it, and polygons cut into triangles.

export interface FrameLayer {
  layer: number;
  /** x0, y0, x1, y1 of each. */
  rects: Float32Array;
  /** Corners of each polygon. */
  counts: Float32Array;
  points: Float32Array;
}

export interface FrameGroup {
  /** Null for the shapes of large cells, which are already in place. */
  cell: number | null;
  boxed: boolean;
  /** a, b, c, d, tx, ty of each placement. */
  instances: Float32Array;
  layers: FrameLayer[];
}

export interface Frame {
  origin: [number, number];
  min_px: number;
  truncated: boolean;
  groups: FrameGroup[];
  /** cell, x0, y0, x1, y1 */
  outlines: [number, number, number, number, number][];
  /** layer, x, y, text */
  labels: [number, number, number, string][];
}

type At = [number, number];
interface Header extends Omit<Frame, "groups"> {
  groups: {
    cell: number | null;
    boxed: boolean;
    instances: At;
    layers: { layer: number; rects: At; counts: At; points: At }[];
  }[];
}

export function decodeFrame(buffer: ArrayBuffer): Frame {
  const length = new DataView(buffer).getUint32(0, true);
  const header = JSON.parse(new TextDecoder().decode(new Uint8Array(buffer, 4, length))) as Header;
  const data = new Float32Array(buffer, 4 + length);
  const list = ([at, n]: At) => data.subarray(at, at + n);
  return {
    ...header,
    groups: header.groups.map((g) => ({
      cell: g.cell,
      boxed: g.boxed,
      instances: list(g.instances),
      layers: g.layers.map((l) => ({
        layer: l.layer,
        rects: list(l.rects),
        counts: list(l.counts),
        points: list(l.points),
      })),
    })),
  };
}

/** Outlines with more corners than this are not filled. */
const FILL_CORNERS = 20_000;

/** Ear clipping: indices of the corners of each triangle. `points` is x, y, x, y, …. */
export function triangulate(points: ArrayLike<number>): number[] {
  const n = points.length >> 1;
  if (n < 3 || n > FILL_CORNERS) return [];
  const x = (i: number) => points[2 * i];
  const y = (i: number) => points[2 * i + 1];
  let twice = 0;
  for (let i = 0, j = n - 1; i < n; j = i++) twice += x(j) * y(i) - x(i) * y(j);
  const sign = twice < 0 ? -1 : 1;
  const next = Array.from({ length: n }, (_, i) => (i + 1) % n);
  const prev = Array.from({ length: n }, (_, i) => (i + n - 1) % n);
  const turn = (a: number, b: number, c: number) =>
    sign * ((x(b) - x(a)) * (y(c) - y(a)) - (y(b) - y(a)) * (x(c) - x(a)));
  const same = (a: number, b: number) => x(a) === x(b) && y(a) === y(b);
  /** Whether another corner lies in the triangle. */
  const blocked = (a: number, b: number, c: number) => {
    for (let p = next[c]; p !== a; p = next[p]) {
      if (same(p, a) || same(p, b) || same(p, c)) continue;
      if (turn(a, b, p) >= 0 && turn(b, c, p) >= 0 && turn(c, a, p) >= 0 && turn(prev[p], p, next[p]) <= 0) return true;
    }
    return false;
  };
  const out: number[] = [];
  let left = n;
  let at = 0;
  let since = 0;
  while (left > 3) {
    const a = prev[at];
    const c = next[at];
    const t = turn(a, at, c);
    // A round with no ear means a broken outline: cut a corner anyway, so that it ends.
    const forced = since > left;
    if (forced || t === 0 || (t > 0 && !blocked(a, at, c))) {
      if (t > 0) out.push(a, at, c);
      next[a] = c;
      prev[c] = a;
      left -= 1;
      since = 0;
      at = a;
    } else {
      since += 1;
      at = c;
    }
  }
  if (turn(prev[at], at, next[at]) > 0) out.push(prev[at], at, next[at]);
  return out;
}
