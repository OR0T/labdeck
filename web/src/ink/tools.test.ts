import { beforeEach, expect, it, vi } from "vitest";
import { COLOURS, InkTools, WIDTHS } from "./tools";

beforeEach(() => localStorage.clear());

it("starts with the hand and a middling pen", () => {
  const tools = new InkTools();
  expect(tools.tool).toBe("hand");
  expect(tools.lastWriting).toBe("pen");
  expect(tools.width("pen")).toBe(WIDTHS.pen[1]);
  expect(tools.colour("marker")).toBe(COLOURS.marker[0]);
});

it("keeps a colour and a width for the pen and for the marker apart, across visits", () => {
  const tools = new InkTools();
  const heard = vi.fn();
  tools.subscribe(heard);
  tools.pick("marker");
  tools.setColour(2);
  tools.pick("pen");
  tools.setWidth(0);
  tools.setFinger(true);
  expect(heard).toHaveBeenCalledTimes(5);

  const again = new InkTools();
  // The tool itself is not kept: a visit starts with the hand, so a mouse scrolls and selects.
  expect(again.tool).toBe("hand");
  expect(again.lastWriting).toBe("pen");
  expect(again.colour("marker")).toBe(COLOURS.marker[2]);
  expect(again.colour("pen")).toBe(COLOURS.pen[0]);
  expect(again.width("pen")).toBe(WIDTHS.pen[0]);
  expect(again.finger).toBe(true);
});

it("shows the last writing tool's colours while the eraser is held", () => {
  const tools = new InkTools();
  tools.pick("marker");
  tools.pick("eraser");
  expect(tools.shown).toBe("marker");
});

it("survives what it cannot read", () => {
  localStorage.setItem("labdeck.ink", "{nonsense");
  expect(new InkTools().width("pen")).toBe(WIDTHS.pen[1]);
});

it("keeps the pencil's own colour and width, and makes it the tool a Pencil writes with", () => {
  const tools = new InkTools();
  tools.pick("pencil");
  tools.setWidth(2);
  expect(tools.lastWriting).toBe("pencil");
  expect(tools.shown).toBe("pencil");
  expect(tools.width("pencil")).toBe(WIDTHS.pencil[2]);
  expect(tools.width("pen")).toBe(WIDTHS.pen[1]);
  tools.pick("eraser");
  expect(tools.shown).toBe("pencil");
});

it("starts folded, and remembers being opened", () => {
  const tools = new InkTools();
  expect(tools.open).toBe(false);
  tools.setOpen(true);
  expect(new InkTools().open).toBe(true);
});

it("swaps between the eraser and what was held before, as a Pencil's double tap does in a notes app", () => {
  const tools = new InkTools();
  tools.pick("pencil");
  tools.swap();
  expect(tools.tool).toBe("eraser");
  tools.swap();
  expect(tools.tool).toBe("pencil");
  // With the hand chosen a Pencil writes with the last tool; the swap gives the hand back.
  tools.pick("hand");
  tools.swap();
  expect(tools.tool).toBe("eraser");
  tools.swap();
  expect(tools.tool).toBe("hand");
  // The eraser picked from the palette goes back to the last writing tool.
  tools.pick("eraser");
  tools.swap();
  expect(tools.tool).toBe("pencil");
});
