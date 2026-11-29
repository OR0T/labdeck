// Turning strokes into pixels. A pen stroke is an outline that swells with pressure and
// tapers at its ends (perfect-freehand); a pencil is grains of graphite laid along the path,
// darker the harder it presses and broad and light where it leans; a marker is a flat,
// see-through band.

import { getStroke } from "perfect-freehand";
import type { Stroke } from "./model";

/** The outline of a pen stroke on a page `width` by `height` pixels large. */
export function penOutline(stroke: Stroke, width: number, height: number, finished = true): number[][] {
  const { points, pressure } = stroke;
  const real = pressure !== undefined && pressure.length * 2 === points.length;
  const input: number[][] = [];
  for (let i = 0; i + 1 < points.length; i += 2) input.push([points[i] * width, points[i + 1] * height, real ? pressure[i / 2] : 0.5]);
  return getStroke(input, {
    // The stored width is the line's width at a middling pressure.
    size: stroke.width * width * 2.1,
    thinning: 0.55,
    smoothing: 0.5,
    streamline: 0.32,
    // A mouse or a finger tells no pressure: the speed of the stroke stands in for it.
    simulatePressure: !real,
    last: finished,
  });
}

/** One dab of graphite: an ellipse `rx` along `angle` and `ry` across it, in page pixels. */
export interface Stamp {
  x: number;
  y: number;
  rx: number;
  ry: number;
  angle: number;
  alpha: number;
}

const smoothstep = (from: number, to: number, value: number) => {
  const t = Math.min(1, Math.max(0, (value - from) / (to - from)));
  return t * t * (3 - 2 * t);
};

/** The dabs of a pencil stroke on a page `width` by `height` pixels large. */
export function pencilStamps(stroke: Stroke, width: number, height: number): Stamp[] {
  const { points } = stroke;
  const count = points.length >> 1;
  const each = (values: number[] | undefined, fallback: number) => (index: number) => (values?.length === count ? values[index] : fallback);
  const pressure = each(stroke.pressure, 0.5);
  const lean = each(stroke.tilt, 0);
  const azimuth = each(stroke.azimuth, 0);
  // As wide as a pen's line of the same width at a middling pressure.
  const base = stroke.width * width;
  // Dabs close enough that their grains run into one line.
  const step = Math.max(0.5, base * 0.45);
  const stamps: Stamp[] = [];
  const dab = (x: number, y: number, pressed: number, leaning: number, way: number) => {
    // Upright the tip draws a thin line; laid on its side the lead's flank shades a band.
    const side = smoothstep(0.3, 0.85, leaning);
    const r = base * (0.55 + 0.75 * pressed);
    stamps.push({ x, y, rx: r * (1 + 4.5 * side), ry: r * (1 + 0.8 * side), angle: way, alpha: (0.12 + 0.45 * pressed) * (1 - 0.55 * side) });
  };
  if (count === 0) return stamps;
  dab(points[0] * width, points[1] * height, pressure(0), lean(0), azimuth(0));
  let since = 0;
  for (let i = 1; i < count; i++) {
    const [ax, ay, bx, by] = [points[2 * i - 2] * width, points[2 * i - 1] * height, points[2 * i] * width, points[2 * i + 1] * height];
    const length = Math.hypot(bx - ax, by - ay);
    let along = step - since;
    for (; along <= length; along += step) {
      const f = along / length;
      const mix = (get: (index: number) => number) => get(i - 1) + (get(i) - get(i - 1)) * f;
      dab(ax + (bx - ax) * f, ay + (by - ay) * f, mix(pressure), mix(lean), mix(azimuth));
    }
    since = length - (along - step);
  }
  // The stroke ends where the pencil left the page.
  const last = count - 1;
  if (since > 0) dab(points[2 * last] * width, points[2 * last + 1] * height, pressure(last), lean(last), azimuth(last));
  return stamps;
}

/** Paper's tooth: a tile of the colour whose grains take more or less of it. The same for every stroke, so grains line up. */
const grains = new Map<string, HTMLCanvasElement>();
function grain(colour: string): HTMLCanvasElement {
  let tile = grains.get(colour);
  if (tile) return tile;
  tile = document.createElement("canvas");
  tile.width = tile.height = 96;
  const ctx = tile.getContext("2d")!;
  ctx.fillStyle = colour;
  ctx.fillRect(0, 0, 96, 96);
  const image = ctx.getImageData(0, 0, 96, 96);
  // A fixed sequence (mulberry32), so a page looks the same each time it is drawn.
  let seed = 0x5eed;
  const random = () => {
    seed = (seed + 0x6d2b79f5) | 0;
    let t = Math.imul(seed ^ (seed >>> 15), 1 | seed);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
  for (let i = 3; i < image.data.length; i += 4) {
    const r = random();
    image.data[i] = r < 0.18 ? 60 * random() : 170 + 85 * random();
  }
  ctx.putImageData(image, 0, 0);
  grains.set(colour, tile);
  return tile;
}

/** A closed shape through the outline, rounded through the middle of each side. */
function trace(path: { moveTo(x: number, y: number): void; quadraticCurveTo(cx: number, cy: number, x: number, y: number): void; closePath(): void }, outline: number[][]) {
  if (outline.length < 2) return;
  const middle = (a: number[], b: number[]) => [(a[0] + b[0]) / 2, (a[1] + b[1]) / 2];
  const start = middle(outline[0], outline[1]);
  path.moveTo(start[0], start[1]);
  for (let i = 1; i < outline.length; i++) {
    const next = middle(outline[i], outline[(i + 1) % outline.length]);
    path.quadraticCurveTo(outline[i][0], outline[i][1], next[0], next[1]);
  }
  path.closePath();
}

/** Draws one stroke. `finished` is false while it is still being written. */
export function paint(ctx: CanvasRenderingContext2D, stroke: Stroke, width: number, height: number, finished = true) {
  const { points } = stroke;
  if (points.length < 2) return;
  ctx.save();
  if (stroke.tool === "marker") {
    ctx.globalAlpha = 0.38;
    ctx.strokeStyle = stroke.colour;
    ctx.lineWidth = stroke.width * width;
    ctx.lineCap = "round";
    ctx.lineJoin = "round";
    ctx.beginPath();
    ctx.moveTo(points[0] * width, points[1] * height);
    // One path, so the band does not darken where it crosses itself.
    for (let i = 2; i + 3 < points.length; i += 2) {
      const [x, y, nx, ny] = [points[i] * width, points[i + 1] * height, points[i + 2] * width, points[i + 3] * height];
      ctx.quadraticCurveTo(x, y, (x + nx) / 2, (y + ny) / 2);
    }
    ctx.lineTo(points[points.length - 2] * width, points[points.length - 1] * height);
    ctx.stroke();
  } else if (stroke.tool === "pencil") {
    ctx.fillStyle = ctx.createPattern(grain(stroke.colour), "repeat") ?? stroke.colour;
    for (const one of pencilStamps(stroke, width, height)) {
      ctx.globalAlpha = one.alpha;
      ctx.beginPath();
      ctx.ellipse(one.x, one.y, one.rx, one.ry, one.angle, 0, Math.PI * 2);
      ctx.fill();
    }
  } else {
    ctx.fillStyle = stroke.colour;
    ctx.beginPath();
    trace(ctx, penOutline(stroke, width, height, finished));
    ctx.fill();
  }
  ctx.restore();
}
