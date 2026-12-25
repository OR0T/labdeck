// The corner or edge of a drawn shape nearest to a point, for the ruler.

import type { Frame } from "./frame";

interface Placed {
  layers: { layer: number; rects: Float32Array; counts: Float32Array; points: Float32Array }[];
  instances: Float32Array;
  box: [number, number, number, number];
}

function prepare(frame: Frame): Placed[] {
  return frame.groups
    .filter((g) => !g.boxed)
    .map((g) => {
      const box: Placed["box"] = [Infinity, Infinity, -Infinity, -Infinity];
      for (const l of g.layers) {
        for (const list of [l.rects, l.points]) {
          for (let i = 0; i < list.length; i += 2) {
            box[0] = Math.min(box[0], list[i]);
            box[1] = Math.min(box[1], list[i + 1]);
            box[2] = Math.max(box[2], list[i]);
            box[3] = Math.max(box[3], list[i + 1]);
          }
        }
      }
      return { layers: g.layers, instances: g.instances, box };
    });
}

const prepared = new WeakMap<Frame, Placed[]>();

/** `x`, `y` and `reach` are in the frame's coordinates. Null when nothing is within reach. */
export function snap(frame: Frame, shown: Set<number>, x: number, y: number, reach: number): [number, number] | null {
  let placed = prepared.get(frame);
  if (!placed) prepared.set(frame, (placed = prepare(frame)));
  let best = reach;
  let found: [number, number] | null = null;
  // A corner wins over an edge that is about as near.
  const offer = (px: number, py: number, corner: boolean) => {
    const distance = Math.hypot(px - x, py - y) * (corner ? 0.6 : 1);
    if (distance < best) {
      best = distance;
      found = [px, py];
    }
  };
  const edge = (ax: number, ay: number, bx: number, by: number) => {
    offer(ax, ay, true);
    const dx = bx - ax;
    const dy = by - ay;
    const along = Math.min(1, Math.max(0, ((x - ax) * dx + (y - ay) * dy) / (dx * dx + dy * dy || 1)));
    offer(ax + dx * along, ay + dy * along, false);
  };
  for (const group of placed) {
    const [bx0, by0, bx1, by1] = group.box;
    const m = group.instances;
    for (let k = 0; k < m.length; k += 6) {
      const [a, b, c, d, tx, ty] = [m[k], m[k + 1], m[k + 2], m[k + 3], m[k + 4], m[k + 5]];
      // Whether this placement comes near the point at all.
      const xs = [a * bx0 + c * by0, a * bx1 + c * by0, a * bx0 + c * by1, a * bx1 + c * by1];
      const ys = [b * bx0 + d * by0, b * bx1 + d * by0, b * bx0 + d * by1, b * bx1 + d * by1];
      if (x < tx + Math.min(...xs) - reach || x > tx + Math.max(...xs) + reach) continue;
      if (y < ty + Math.min(...ys) - reach || y > ty + Math.max(...ys) + reach) continue;
      const px = (u: number, v: number) => a * u + c * v + tx;
      const py = (u: number, v: number) => b * u + d * v + ty;
      const line = (u: number, v: number, s: number, t: number) => edge(px(u, v), py(u, v), px(s, t), py(s, t));
      for (const l of group.layers) {
        if (!shown.has(l.layer)) continue;
        const r = l.rects;
        for (let i = 0; i < r.length; i += 4) {
          line(r[i], r[i + 1], r[i + 2], r[i + 1]);
          line(r[i + 2], r[i + 1], r[i + 2], r[i + 3]);
          line(r[i + 2], r[i + 3], r[i], r[i + 3]);
          line(r[i], r[i + 3], r[i], r[i + 1]);
        }
        let from = 0;
        for (const count of l.counts) {
          for (let i = 0; i < count; i++) {
            const p = from + 2 * i;
            const q = from + 2 * ((i + 1) % count);
            line(l.points[p], l.points[p + 1], l.points[q], l.points[q + 1]);
          }
          from += count * 2;
        }
      }
    }
  }
  return found;
}
