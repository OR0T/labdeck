import { expect, it } from "vitest";
import { penOutline } from "./draw";
import type { Stroke } from "./model";

const line = (pressure?: number[]): Stroke => ({ tool: "pen", colour: "#111", width: 0.004, points: [0.1, 0.5, 0.3, 0.5, 0.5, 0.5, 0.7, 0.5, 0.9, 0.5], pressure });
/** How tall the outline is around `x`, on a page 1000 wide. */
const thickness = (outline: number[][], x: number) => {
  const near = outline.filter(([px]) => Math.abs(px - x) < 60).map(([, py]) => py);
  return Math.max(...near) - Math.min(...near);
};

it("draws a pen stroke as an outline around its points", () => {
  const outline = penOutline(line(), 1000, 1400);
  expect(outline.length).toBeGreaterThan(8);
  const ys = outline.map(([, y]) => y);
  expect(Math.min(...ys)).toBeLessThan(700);
  expect(Math.max(...ys)).toBeGreaterThan(700);
});

it("makes the line thicker where the pen pressed harder", () => {
  // A slightly wavy line of forty points, pressed lightly at first and hard at the end.
  const points: number[] = [];
  const pressure: number[] = [];
  for (let n = 0; n < 40; n++) {
    points.push(0.1 + n * 0.02, 0.5 + (n % 2) * 0.0005);
    pressure.push(n < 20 ? 0.1 : 0.9);
  }
  const outline = penOutline({ ...line(), points, pressure }, 1000, 1400);
  expect(thickness(outline, 750)).toBeGreaterThan(thickness(outline, 250) * 1.5);
});

it("ignores pressures that do not match the points", () => {
  expect(penOutline(line([0.5]), 1000, 1400).length).toBeGreaterThan(8);
});
