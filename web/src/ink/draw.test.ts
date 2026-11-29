import { expect, it } from "vitest";
import { penOutline, pencilStamps } from "./draw";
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

const pencil = (pressure: number, lean: number): Stroke => ({
  tool: "pencil",
  colour: "#333",
  width: 0.003,
  points: [0.1, 0.5, 0.2, 0.5, 0.3, 0.5],
  pressure: [pressure, pressure, pressure],
  tilt: [lean, lean, lean],
  azimuth: [Math.PI / 2, Math.PI / 2, Math.PI / 2],
});
const mean = (values: number[]) => values.reduce((sum, value) => sum + value, 0) / values.length;

it("lays a pencil stroke down as grains along its path, darker where pressed harder", () => {
  const light = pencilStamps(pencil(0.2, 0), 1000, 1400);
  const hard = pencilStamps(pencil(0.9, 0), 1000, 1400);
  expect(light.length).toBeGreaterThan(20);
  expect(light[0].x).toBeCloseTo(100);
  expect(light[light.length - 1].x).toBeCloseTo(300);
  expect(mean(hard.map((one) => one.alpha))).toBeGreaterThan(mean(light.map((one) => one.alpha)));
  expect(mean(hard.map((one) => one.rx))).toBeGreaterThan(mean(light.map((one) => one.rx)));
});

it("shades with a pencil laid on its side: wider, lighter, turned the way it leans", () => {
  const upright = pencilStamps(pencil(0.5, 0), 1000, 1400);
  const side = pencilStamps(pencil(0.5, 0.8), 1000, 1400);
  expect(mean(side.map((one) => one.rx))).toBeGreaterThan(mean(upright.map((one) => one.rx)) * 3);
  expect(mean(side.map((one) => one.alpha))).toBeLessThan(mean(upright.map((one) => one.alpha)));
  expect(side[0].angle).toBeCloseTo(Math.PI / 2);
});

it("draws a pencil stroke from a mouse, which tells neither pressure nor lean", () => {
  const stamps = pencilStamps({ tool: "pencil", colour: "#333", width: 0.003, points: [0.1, 0.5, 0.3, 0.5] }, 1000, 1400);
  expect(stamps.length).toBeGreaterThan(20);
  expect(stamps.every((one) => one.alpha > 0 && one.rx > 0)).toBe(true);
});
