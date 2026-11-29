import { expect, it } from "vitest";
import { drawScale, hit, leanOf, pathOf, toolFor, type Stroke } from "./model";

const line: Stroke = { tool: "pen", colour: "#111", width: 0.003, points: [0.1, 0.1, 0.5, 0.1] };

it("draws a stroke as a path in the page's own units", () => {
  expect(pathOf([0.1, 0.2, 0.5, 0.25], 1000, 1400)).toBe("M100 280L500 350");
  expect(pathOf([0.12345, 0.5], 1000, 1000)).toBe("M123.5 500L123.5 500");
  expect(pathOf([], 1000, 1000)).toBe("");
});

it("an eraser touches a stroke anywhere along it, not only at its points", () => {
  expect(hit(line, 0.3, 0.105, 0.01, 1)).toBe(true);
  expect(hit(line, 0.3, 0.2, 0.01, 1)).toBe(false);
  expect(hit(line, 0.52, 0.1, 0.01, 1)).toBe(false);
  // On a tall page the same fraction of the height is further away.
  expect(hit(line, 0.3, 0.108, 0.01, 1)).toBe(true);
  expect(hit(line, 0.3, 0.108, 0.01, 1.5)).toBe(false);
  expect(hit({ ...line, points: [0.4, 0.4] }, 0.401, 0.4, 0.01, 1)).toBe(true);
});

it("a pen always writes, a mouse with a writing tool, a finger only when asked", () => {
  const picked = (tool: "hand" | "pen" | "marker" | "eraser", finger = false) => ({ tool, lastWriting: "marker" as const, finger });
  expect(toolFor("pen", picked("pen"))).toBe("pen");
  expect(toolFor("pen", picked("eraser"))).toBe("eraser");
  // With the hand chosen a Pencil still writes, with the tool it wrote with last.
  expect(toolFor("pen", picked("hand"))).toBe("marker");
  expect(toolFor("mouse", picked("marker"))).toBe("marker");
  expect(toolFor("mouse", picked("hand"))).toBe(null);
  expect(toolFor("touch", picked("pen"))).toBe(null);
  expect(toolFor("touch", picked("eraser", true))).toBe("eraser");
  expect(toolFor("touch", picked("hand", true))).toBe(null);
});

it("a page is drawn sharp for the screen but never larger than a phone can hold", () => {
  // 400 CSS px wide on a 2x screen, an A4 page of 595 by 842 points.
  expect(drawScale(400, 2, 595, 842)).toBeCloseTo(800 / 595);
  expect(drawScale(400, 3, 595, 842)).toBeCloseTo(800 / 595);
  // Zoomed far in, the width is held to 4096 px and the whole canvas to 12 million pixels.
  const scale = drawScale(3540, 2, 595, 842);
  expect(595 * scale).toBeLessThanOrEqual(4096);
  expect(595 * scale * 842 * scale).toBeLessThanOrEqual(12_000_000 + 1);
  expect(scale).toBeGreaterThan(4);
});

it("tells how far a pen leans, and which way, from what the browser gives", () => {
  expect(leanOf({ tiltX: 0, tiltY: 0 })).toEqual({ lean: 0, azimuth: 0 });
  const half = leanOf({ altitudeAngle: Math.PI / 4, azimuthAngle: Math.PI / 2, tiltX: 0, tiltY: 45 });
  expect(half.lean).toBeCloseTo(0.5);
  expect(half.azimuth).toBeCloseTo(Math.PI / 2);
  // Only the tilts: sixty degrees to the right is thirty above the page.
  const tilted = leanOf({ tiltX: 60, tiltY: 0 });
  expect(tilted.lean).toBeCloseTo(2 / 3);
  expect(tilted.azimuth).toBeCloseTo(0);
});
