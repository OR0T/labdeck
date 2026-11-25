// Turning strokes into pixels. A pen stroke is an outline that swells with pressure and
// tapers at its ends (perfect-freehand); a marker is a flat, see-through band.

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
  } else {
    ctx.fillStyle = stroke.colour;
    ctx.beginPath();
    trace(ctx, penOutline(stroke, width, height, finished));
    ctx.fill();
  }
  ctx.restore();
}
