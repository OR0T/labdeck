import { describe, expect, it } from "vitest";
import { strings } from "../../strings";
import { decodeFrame, triangulate } from "./frame";
import { isOasisName } from "./name";
import { snap } from "./snap";
import { fitView, inside, lengthText, niceLength, toScreen, toWorld, visible, zoomAt } from "./viewport";

describe("names", () => {
  it("knows which layouts it cannot read", () => {
    expect(isOasisName("x.OAS")).toBe(true);
    expect(isOasisName("x.gds")).toBe(false);
  });
});

describe("viewport", () => {
  const view = { cx: 100, cy: 50, s: 2 };
  const size = { w: 800, h: 600 };

  it("has y pointing up and keeps the point under the pointer when zooming", () => {
    expect(toScreen(view, size, 100, 60)).toEqual([400, 280]);
    const at = toWorld(view, size, 10, 20);
    const zoomed = zoomAt(view, size, 10, 20, 3);
    expect(zoomed.s).toBe(6);
    toScreen(zoomed, size, ...at).forEach((v, i) => expect(v).toBeCloseTo([10, 20][i]));
  });

  it("fits a box with a margin and knows what shows", () => {
    const fitted = fitView([0, 0, 1000, 100], size);
    expect(fitted.cx).toBe(500);
    expect(fitted.cy).toBe(50);
    expect(fitted.s).toBeCloseTo(0.76);
    const shown = visible(fitted, size);
    expect(inside([0, 0, 1000, 100], shown)).toBe(true);
    expect(inside(shown, [0, 0, 1000, 100])).toBe(false);
  });

  it("writes lengths in nm below a micrometre", () => {
    expect(lengthText(0.054e-6)).toBe("54 nm");
    expect(lengthText(1.2345e-6)).toBe("1.234 µm");
    expect(lengthText(2500e-6)).toBe("2500 µm");
    expect(niceLength(1.3e-6)).toBeCloseTo(1e-6, 12);
    expect(niceLength(47e-9)).toBeCloseTo(20e-9, 14);
  });
});

/** Twice the area of the triangles. */
function area(points: number[], triangles: number[]) {
  let sum = 0;
  for (let i = 0; i < triangles.length; i += 3) {
    const [a, b, c] = [triangles[i] * 2, triangles[i + 1] * 2, triangles[i + 2] * 2];
    sum += Math.abs(
      (points[b] - points[a]) * (points[c + 1] - points[a + 1]) -
        (points[c] - points[a]) * (points[b + 1] - points[a + 1]),
    );
  }
  return sum;
}

describe("triangulate", () => {
  it("fills concave polygons of either winding", () => {
    const ell = [0, 0, 30, 0, 30, 10, 10, 10, 10, 30, 0, 30];
    const u = [0, 0, 30, 0, 30, 30, 20, 30, 20, 10, 10, 10, 10, 30, 0, 30];
    const reversed = [0, 30, 10, 30, 10, 10, 30, 10, 30, 0, 0, 0];
    expect(area(ell, triangulate(ell))).toBe(2 * 500);
    expect(area(u, triangulate(u))).toBe(2 * 700);
    expect(area(reversed, triangulate(reversed))).toBe(2 * 500);
  });

  it("copes with a hole cut open into one outline, and with rubbish", () => {
    const ring = [0, 0, 30, 0, 30, 30, 0, 30, 0, 0, 10, 10, 10, 20, 20, 20, 20, 10, 10, 10];
    expect(area(ring, triangulate(ring))).toBe(2 * 800);
    expect(triangulate([0, 0, 1, 1])).toEqual([]);
    expect(() => triangulate([0, 0, 0, 0, 0, 0, 0, 0])).not.toThrow();
  });
});

describe("decodeFrame", () => {
  const pack = (header: object, numbers: number[]) => {
    let text = JSON.stringify(header);
    while (new TextEncoder().encode(text).length % 4) text += " ";
    const bytes = new TextEncoder().encode(text);
    const buffer = new ArrayBuffer(4 + bytes.length + numbers.length * 4);
    new DataView(buffer).setUint32(0, bytes.length, true);
    new Uint8Array(buffer, 4).set(bytes);
    new Float32Array(buffer, 4 + bytes.length).set(numbers);
    return buffer;
  };

  it("finds each list by its place", () => {
    const frame = decodeFrame(
      pack(
        {
          origin: [5, 6],
          min_px: 1,
          truncated: false,
          groups: [
            { cell: 2, boxed: false, instances: [0, 6], layers: [{ layer: 1, rects: [6, 4], counts: [10, 0], points: [10, 0] }] },
          ],
          outlines: [],
          labels: [],
        },
        [1, 0, 0, 1, 7, 8, 0, 0, 3, 4],
      ),
    );
    expect(frame.origin).toEqual([5, 6]);
    expect([...frame.groups[0].instances]).toEqual([1, 0, 0, 1, 7, 8]);
    expect([...frame.groups[0].layers[0].rects]).toEqual([0, 0, 3, 4]);
  });

  it("refuses a short answer", () => {
    expect(() => decodeFrame(new ArrayBuffer(2))).toThrow();
  });
});

it("has the same words in both languages", () => {
  expect(Object.keys(strings.gdsEn).sort()).toEqual(Object.keys(strings.gds).sort());
});

describe("snap", () => {
  const frame = {
    origin: [0, 0] as [number, number],
    min_px: 1,
    truncated: false,
    outlines: [],
    labels: [],
    groups: [
      {
        cell: 0,
        boxed: false,
        instances: new Float32Array([1, 0, 0, 1, 100, 0]),
        layers: [{ layer: 3, rects: new Float32Array([0, 0, 10, 10]), counts: new Float32Array(), points: new Float32Array() }],
      },
    ],
  };

  it("finds corners and edges of shown layers", () => {
    expect(snap(frame, new Set([3]), 111, 11, 3)).toEqual([110, 10]);
    expect(snap(frame, new Set([3]), 105, 11, 3)).toEqual([105, 10]);
    expect(snap(frame, new Set([3]), 130, 11, 3)).toBeNull();
    expect(snap(frame, new Set(), 110, 10, 3)).toBeNull();
  });
});
