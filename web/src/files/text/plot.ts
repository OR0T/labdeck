// The arithmetic of a line plot: merged buckets, ranges and tick marks.

import type { Point, SeriesPage } from "./api";

export type Buckets = Map<number, (Point | null)[]>;

export function merge(into: Buckets, page: SeriesPage): void {
  for (const { b, y } of page.buckets) {
    const have = into.get(b);
    if (!have) {
      into.set(b, y);
      continue;
    }
    y.forEach((p, i) => {
      const q = have[i];
      if (!p || !q) {
        have[i] = q ?? p;
        return;
      }
      have[i] = {
        lo: p.lo[1] < q.lo[1] ? p.lo : q.lo,
        hi: p.hi[1] > q.hi[1] ? p.hi : q.hi,
        pos: !q.pos || (p.pos && p.pos[1] < q.pos[1]) ? p.pos : q.pos,
      };
    });
  }
}

/** The points of one column in file order: the low and high of each part, in turn. */
export function points(buckets: Buckets, column: number, logY: boolean): [number, number][] {
  const out: [number, number][] = [];
  for (const b of [...buckets.keys()].sort((a, c) => a - c)) {
    const p = buckets.get(b)![column];
    if (!p) continue;
    const low = logY ? p.pos : p.lo;
    if (!low || (logY && p.hi[1] <= 0)) continue;
    const pair = low[0] <= p.hi[0] ? [low, p.hi] : [p.hi, low];
    out.push(pair[0]);
    if (pair[0][0] !== pair[1][0] || pair[0][1] !== pair[1][1]) out.push(pair[1]);
  }
  return out;
}

export interface Axis {
  min: number;
  max: number;
  log: boolean;
}

export function axisOf(values: number[], log: boolean): Axis {
  let min = Infinity;
  let max = -Infinity;
  for (const v of values) {
    if (log && v <= 0) continue;
    if (v < min) min = v;
    if (v > max) max = v;
  }
  if (min > max) return { min: log ? 1 : 0, max: log ? 10 : 1, log };
  if (min === max) {
    const pad = log ? 0 : Math.abs(min) * 0.1 || 1;
    return { min: log ? min / 10 : min - pad, max: log ? max * 10 : max + pad, log };
  }
  return { min, max, log };
}

/** Where a value lies along the axis, from 0 to 1. */
export function place(axis: Axis, v: number): number {
  if (axis.log) return (Math.log10(v) - Math.log10(axis.min)) / (Math.log10(axis.max) - Math.log10(axis.min));
  return (v - axis.min) / (axis.max - axis.min);
}

export function ticks(axis: Axis, most = 6): number[] {
  if (axis.log) {
    const first = Math.ceil(Math.log10(axis.min) - 1e-9);
    const last = Math.floor(Math.log10(axis.max) + 1e-9);
    const step = Math.max(1, Math.ceil((last - first + 1) / most));
    const out = [];
    for (let e = first; e <= last; e += step) out.push(10 ** e);
    if (out.length >= 2) return out;
  }
  const span = axis.max - axis.min;
  const raw = span / most;
  const unit = 10 ** Math.floor(Math.log10(raw));
  const step = [1, 2, 5, 10].map((m) => m * unit).find((s) => s >= raw)!;
  const out = [];
  for (let k = Math.ceil(axis.min / step); k * step <= axis.max && out.length <= most + 1; k++) out.push(k * step);
  return out;
}

export function tickLabel(v: number): string {
  if (v === 0) return "0";
  const size = Math.abs(v);
  return size >= 1e5 || size < 1e-3 ? v.toExponential(1).replace(".0e", "e") : String(Number(v.toPrecision(5)));
}
