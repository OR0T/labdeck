import { expect, it } from "vitest";
import { applyOrder, cardWindowGeometry, dragShiftFor, reorderList, stripMetrics, targetIndexFromSlots } from "./spaces";

it("sizes desktop cards larger when there is room, matching the desktop aspect ratio", () => {
  const mac = stripMetrics({ w: 1440, h: 872 }, 4);
  // Larger than the old fixed 160x90 cards when 1440px wide.
  expect(mac.cardW).toBeGreaterThan(200);
  expect(mac.cardH).toBeGreaterThan(120);
  expect(Math.abs(mac.cardW / mac.cardH - 1440 / 872)).toBeLessThan(0.05);
  // All 4 cards + add button fit inside 1440px centered.
  expect(mac.totalW).toBeLessThanOrEqual(1440);
  expect(mac.startX).toBeGreaterThanOrEqual(16);
  expect(mac.stripH).toBeGreaterThan(mac.cardH + mac.topPad);

  // Shrinks gracefully when there are many desktops so they stay usable.
  const crowded = stripMetrics({ w: 1024, h: 700 }, 7);
  expect(crowded.cardW).toBeLessThan(mac.cardW);
  expect(crowded.cardW).toBeGreaterThanOrEqual(112);

  // Single desktop stays capped so it is not oversized.
  const single = stripMetrics({ w: 1440, h: 872 }, 1);
  expect(single.cardW).toBeLessThanOrEqual(280);
});

it("maps a live window into its desktop card with exact scale and clip-path", () => {
  const area = { w: 1440, h: 872 };
  const metrics = stripMetrics(area, 4);
  const fullWin = { id: 1, path: "/sessions", x: 100, y: 50, w: 600, h: 400, min: false, full: true, space: 1 };
  const gFull = cardWindowGeometry(fullWin, 1, area, metrics, 0);
  expect(Math.abs(gFull.left - (metrics.cardX(1) + metrics.border))).toBeLessThan(1);
  expect(Math.abs(gFull.top - (metrics.topPad + metrics.border))).toBeLessThan(1);
  expect(gFull.scale).toBeCloseTo(metrics.innerW / area.w, 2);
  expect(gFull.clipTop).toBe(0);
  expect(gFull.clipRight).toBe(0);
  expect(gFull.clipBottom).toBe(0);
  expect(gFull.clipLeft).toBe(0);

  // A window dragged partially past the left and bottom edges gets clipped to the card inner bounds.
  const partial = { id: 2, path: "/files", x: -120, y: 600, w: 700, h: 400, min: false, full: false, space: 2 };
  const gPart = cardWindowGeometry(partial, 2, area, metrics, 0);
  expect(gPart.clipLeft).toBe(120);
  expect(gPart.clipBottom).toBe(128);
  expect(gPart.clipTop).toBe(0);
  expect(gPart.clipRight).toBe(0);

  // Horizontal drag/shift offset moves the live window in lockstep with its card.
  const gShifted = cardWindowGeometry(fullWin, 1, area, metrics, 42);
  expect(gShifted.left).toBeCloseTo(gFull.left + 42, 2);
});

it("computes target index and sibling shifts during drag reordering", () => {
  const slots = [
    { left: 0, width: 100 },
    { left: 110, width: 100 },
    { left: 220, width: 100 },
    { left: 330, width: 100 },
  ];
  // Dragging index 0 (center 50) right by 130 -> center 180 (past slot 1 center 160, before slot 2 center 270) -> target 1.
  expect(targetIndexFromSlots(slots, 0, 130)).toBe(1);
  // Dragging index 0 right by 340 -> center 390 (past slot 3 midpoint 380) -> target 3.
  expect(targetIndexFromSlots(slots, 0, 340)).toBe(3);
  // Dragging index 3 (center 380) left by -250 -> center 130 -> target 1.
  expect(targetIndexFromSlots(slots, 3, -250)).toBe(1);
  // Dragging index 2 directly onto index 0's center lands at index 0.
  expect(targetIndexFromSlots(slots, 2, -220)).toBe(0);
  // Dragging index 2 barely -> stays at 2.
  expect(targetIndexFromSlots(slots, 2, 10)).toBe(2);

  // Sibling shifts make room for the dragged item.
  expect(dragShiftFor(0, 0, 2, 110)).toBe(0);
  expect(dragShiftFor(1, 0, 2, 110)).toBe(-110);
  expect(dragShiftFor(2, 0, 2, 110)).toBe(-110);
  expect(dragShiftFor(3, 0, 2, 110)).toBe(0);

  expect(dragShiftFor(0, 3, 1, 110)).toBe(0);
  expect(dragShiftFor(1, 3, 1, 110)).toBe(110);
  expect(dragShiftFor(2, 3, 1, 110)).toBe(110);
  expect(dragShiftFor(3, 3, 1, 110)).toBe(0);
});

it("reconciles custom tab order with live items and reorders lists", () => {
  const items = [{ id: "a" }, { id: "b" }, { id: "c" }, { id: "d" }];
  expect(applyOrder(items, (x) => x.id, ["c", "a"])).toEqual([{ id: "c" }, { id: "a" }, { id: "b" }, { id: "d" }]);
  expect(applyOrder(items, (x) => x.id, ["gone", "d", "b"])).toEqual([{ id: "d" }, { id: "b" }, { id: "a" }, { id: "c" }]);
  expect(applyOrder(items, (x) => x.id, [])).toEqual(items);

  expect(reorderList(["a", "b", "c", "d"], 3, 1)).toEqual(["a", "d", "b", "c"]);
  expect(reorderList(["a", "b", "c", "d"], 0, 2)).toEqual(["b", "c", "a", "d"]);
  expect(reorderList(["a", "b", "c"], 1, 1)).toEqual(["a", "b", "c"]);
});
