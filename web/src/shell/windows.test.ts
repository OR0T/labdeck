import { expect, it } from "vitest";
import { addSpace, alongLines, appOf, close, covered, divide, dividers, EMPTY, fit, front, lift, liftable, minimise, moveSpace, moveToSpace, moved, nameSpace, open, place, removeSpace, shownSpace, showSpace, snap, spacesOf, spread, stretch, toggleFull, topmost, zoneAt, zoneFor, type Desk } from "./windows";

const AREA = { w: 1200, h: 800 };
const ids = (desk: Desk) => desk.windows.map((win) => win.id);

it("knows which application a place belongs to", () => {
  expect(appOf("/")).toBe("terminal");
  expect(appOf("/sessions")).toBe("terminal");
  expect(appOf("/s/main?view=term")).toBe("terminal");
  expect(appOf("/files/view?path=/a/settings")).toBe("files");
  expect(appOf("/machine")).toBe("machine");
  expect(appOf("/reviews/open?port=1")).toBe("reviews");
  // The reader is opened from the papers and is theirs, not a review.
  expect(appOf("/reviews/open?port=1&name=Sunlight&path=%2F&from=papers")).toBe("papers");
  expect(appOf("/papers/view?path=x")).toBe("papers");
  expect(appOf("/settings")).toBe("settings");
  expect(appOf("/nowhere")).toBe("terminal");
});

it("opens a window in front, with the whole space to itself", () => {
  let desk = open(EMPTY, "/sessions", AREA);
  desk = open(desk, "/files", AREA);
  expect(ids(desk)).toEqual([1, 2]);
  expect(topmost(desk)?.id).toBe(2);
  for (const win of desk.windows) expect([win.x, win.y, win.w, win.h, win.full]).toEqual([0, 0, AREA.w, AREA.h, false]);
});

it("a window that had the whole space keeps having it when the space changes", () => {
  let desk = open(open(EMPTY, "/sessions", AREA), "/files", AREA);
  desk = place(desk, 2, { x: 100, y: 50, w: 500, h: 400 }, AREA);
  const wider = { w: 1600, h: 900 };
  desk = fit(desk, wider, AREA);
  const [whole, placed] = desk.windows;
  expect([whole.x, whole.y, whole.w, whole.h]).toEqual([0, 0, 1600, 900]);
  expect([placed.x, placed.y, placed.w, placed.h]).toEqual([100, 50, 500, 400]);
  // Smaller again, and without knowing what the space was before.
  expect(fit(desk, AREA, wider).windows[0].w).toBe(AREA.w);
  expect(fit(desk, { w: 800, h: 500 }).windows[0].w).toBe(800);
});

it("brings a window to the front and keeps the others in their order", () => {
  let desk = open(open(open(EMPTY, "/", AREA), "/files", AREA), "/machine", AREA);
  desk = front(desk, 1);
  expect(ids(desk)).toEqual([2, 3, 1]);
  expect(front(desk, 1)).toBe(desk);
  expect(front(desk, 99)).toBe(desk);
});

it("closes a window, and the one behind it is in front", () => {
  let desk = open(open(EMPTY, "/", AREA), "/files", AREA);
  desk = close(desk, 2);
  expect(ids(desk)).toEqual([1]);
  expect(topmost(desk)?.id).toBe(1);
  // A number is not used twice, so what remembers a window never meets another one.
  expect(open(desk, "/machine", AREA).windows.at(-1)?.id).toBe(3);
});

it("puts a minimised window away, and bringing it to the front brings it back", () => {
  let desk = open(open(EMPTY, "/", AREA), "/files", AREA);
  desk = minimise(desk, 2);
  expect(topmost(desk)?.id).toBe(1);
  expect(desk.windows.find((win) => win.id === 2)?.min).toBe(true);
  desk = front(desk, 2);
  expect(topmost(desk)?.id).toBe(2);
  expect(desk.windows.at(-1)?.min).toBe(false);
});

it("moves past the sides and the bottom within reach, keeping a piece of its bar in the space, and never above the top", () => {
  let desk = place(open(EMPTY, "/", AREA), 1, { w: 500, h: 400 }, AREA);
  // As far as it is moved, while a piece of it is in the space.
  desk = place(desk, 1, { x: -300, y: 500 }, AREA);
  let win = desk.windows[0];
  expect([win.x, win.y]).toEqual([-300, 500]);
  desk = place(desk, 1, { x: -5000, y: -50 }, AREA);
  win = desk.windows[0];
  expect([win.x + win.w, win.y]).toEqual([96, 0]);
  desk = place(desk, 1, { x: 5000, y: 5000 }, AREA);
  win = desk.windows[0];
  expect([win.x, win.y]).toEqual([AREA.w - 96, AREA.h - 32]);
  desk = place(desk, 1, { w: 10, h: 10 }, AREA);
  expect(desk.windows[0].w).toBe(360);
  expect(desk.windows[0].h).toBe(240);
});

it("stretches by a side or a corner and keeps the opposite edges where they were", () => {
  const start = { x: 300, y: 200, w: 500, h: 400 };
  expect(stretch(start, "left", -100, 999, AREA)).toEqual({ x: 200, y: 200, w: 600, h: 400 });
  expect(stretch(start, "right", 50, 999, AREA)).toEqual({ x: 300, y: 200, w: 550, h: 400 });
  expect(stretch(start, "top-left", 20, 30, AREA)).toEqual({ x: 320, y: 230, w: 480, h: 370 });
  expect(stretch(start, "top-right", 20, -30, AREA)).toEqual({ x: 300, y: 170, w: 520, h: 430 });
  expect(stretch(start, "bottom-left", -20, 30, AREA)).toEqual({ x: 280, y: 200, w: 520, h: 430 });
  expect(stretch(start, "bottom-right", -20, -30, AREA)).toEqual({ x: 300, y: 200, w: 480, h: 370 });
  // Not past the space, and not smaller than can be used, with the other edge still in place.
  expect(stretch(start, "left", -1000, 0, AREA)).toEqual({ x: 0, y: 200, w: 800, h: 400 });
  expect(stretch(start, "left", 1000, 0, AREA)).toEqual({ x: 440, y: 200, w: 360, h: 400 });
  expect(stretch(start, "bottom-right", 1000, 1000, AREA)).toEqual({ x: 300, y: 200, w: 900, h: 600 });
  expect(stretch(start, "top-right", -1000, 1000, AREA)).toEqual({ x: 300, y: 360, w: 360, h: 240 });
});

it("fills the screen and comes back to the size it had", () => {
  let desk = place(open(EMPTY, "/", AREA), 1, { x: 100, y: 50, w: 500, h: 400 }, AREA);
  desk = toggleFull(desk, 1);
  expect(desk.windows[0].full).toBe(true);
  desk = toggleFull(desk, 1);
  const { x, y, w, h, full } = desk.windows[0];
  expect([x, y, w, h, full]).toEqual([100, 50, 500, 400, false]);
});

it("takes half the screen when dropped at an edge", () => {
  let desk = open(open(EMPTY, "/", AREA), "/files", AREA);
  desk = snap(snap(desk, 1, "left", AREA), 2, "right", AREA);
  const [left, right] = [desk.windows.find((win) => win.id === 1)!, desk.windows.find((win) => win.id === 2)!];
  expect([left.x, left.y, left.w, left.h]).toEqual([0, 0, 600, 800]);
  expect([right.x, right.y, right.w, right.h]).toEqual([600, 0, 600, 800]);
});

it("knows the zone under the pointer: a side, a corner, the top, or none", () => {
  expect(zoneAt(600, 400, AREA)).toBeNull();
  expect(zoneAt(3, 400, AREA)).toBe("left");
  expect(zoneAt(-40, 400, AREA)).toBe("left"); // over the Dock
  expect(zoneAt(1198, 400, AREA)).toBe("right");
  expect(zoneAt(2, 20, AREA)).toBe("top-left");
  expect(zoneAt(1199, 790, AREA)).toBe("bottom-right");
  expect(zoneAt(600, 2, AREA)).toBe("full");
});

it("gives the lower half at the bottom edge", () => {
  expect(zoneAt(600, 798, AREA)).toBe("bottom");
  const desk = snap(open(EMPTY, "/", AREA), 1, "bottom", AREA);
  const win = desk.windows[0];
  expect([win.x, win.y, win.w, win.h]).toEqual([0, 400, 1200, 400]);
});

it("lets the line go as far as a third of a space too narrow for two windows at their least", () => {
  const narrow = { w: 705, h: 822 };
  let desk = snap(snap(open(open(EMPTY, "/", narrow), "/files", narrow), 1, "left", narrow), 2, "right", narrow);
  desk = divide(desk, "x", 100, narrow);
  expect(desk.windows.map((win) => win.w)).toEqual([235, 470]);
  desk = divide(desk, "x", 700, narrow);
  expect(desk.windows.map((win) => win.w)).toEqual([470, 235]);
});

it("moves both windows put side by side when the line between them is dragged", () => {
  let desk = open(open(EMPTY, "/", AREA), "/files", AREA);
  expect(dividers(desk, AREA)).toEqual([]);
  desk = snap(snap(desk, 1, "left", AREA), 2, "right", AREA);
  expect(dividers(desk, AREA)).toEqual([{ axis: "x", at: 600, from: 0, to: 800 }]);
  desk = divide(desk, "x", 720, AREA);
  const [left, right] = [desk.windows.find((win) => win.id === 1)!, desk.windows.find((win) => win.id === 2)!];
  expect([left.x, left.w, right.x, right.w]).toEqual([0, 720, 720, 480]);
  expect(dividers(desk, AREA)).toEqual([{ axis: "x", at: 720, from: 0, to: 800 }]);
  // Neither is made smaller than can be used.
  desk = divide(desk, "x", 1150, AREA);
  expect(desk.windows.find((win) => win.id === 2)!.w).toBe(360);
  // A window opened and put in a zone afterwards meets the others at the same line.
  desk = snap(open(desk, "/machine", AREA), 3, "top-right", AREA);
  const third = desk.windows.find((win) => win.id === 3)!;
  expect([third.x, third.w]).toEqual([840, 360]);
  // Put away, a window leaves no line behind it.
  expect(dividers(minimise(desk, 1), AREA)).toEqual([]);
  // Once no window meets it, the line is back at the half for the next window put at a side.
  let apart = place(place(place(desk, 1, { x: 10 }, AREA), 2, { x: 20 }, AREA), 3, { x: 30 }, AREA);
  apart = snap(apart, 2, "right", AREA);
  expect([apart.windows.find((win) => win.id === 2)!.x, apart.windows.find((win) => win.id === 2)!.w]).toEqual([600, 600]);
  // Along the line only the line is taken: the windows' own handles there are left out.
  const lines = dividers(desk, AREA);
  expect([...alongLines(desk.windows.find((win) => win.id === 1)!, lines)].sort()).toEqual(["bottom-right", "right", "top-right"]);
  expect([...alongLines(desk.windows.find((win) => win.id === 2)!, lines)].sort()).toEqual(["bottom-left", "left", "top-left"]);
  expect(alongLines(desk.windows.find((win) => win.id === 2)!, []).size).toBe(0);
});

it("puts a window at the top over one in the lower half in the upper half, and all of the space otherwise", () => {
  let desk = open(open(EMPTY, "/", AREA), "/files", AREA);
  expect(zoneFor(desk, 2, "full")).toBe("full");
  desk = snap(desk, 1, "bottom", AREA);
  expect(zoneFor(desk, 2, "full")).toBe("top");
  expect(zoneFor(desk, 1, "full")).toBe("full"); // the window in the lower half itself
  expect(zoneFor(desk, 2, "left")).toBe("left");
  desk = snap(desk, 2, zoneFor(desk, 2, "full"), AREA);
  const top = desk.windows.find((win) => win.id === 2)!;
  expect([top.x, top.y, top.w, top.h, top.full]).toEqual([0, 0, 1200, 400, false]);
  // The two share the line between them, all across.
  expect(dividers(desk, AREA)).toEqual([{ axis: "y", at: 400, from: 0, to: 1200 }]);
  desk = divide(desk, "y", 500, AREA);
  expect([desk.windows.find((win) => win.id === 2)!.h, desk.windows.find((win) => win.id === 1)!.y]).toEqual([500, 500]);
  // Put away, the one below no longer holds the top to its upper half.
  expect(zoneFor(minimise(desk, 1), 3, "full")).toBe("full");
});

it("moves the quarters and the lower half together across the height", () => {
  let desk = open(open(EMPTY, "/", AREA), "/files", AREA);
  desk = snap(snap(desk, 1, "top-left", AREA), 2, "bottom", AREA);
  // Only where they meet: the quarter is on the left, the lower half below all of it.
  expect(dividers(desk, AREA)).toEqual([{ axis: "y", at: 400, from: 0, to: 600 }]);
  desk = divide(desk, "y", 300, AREA);
  const [top, bottom] = [desk.windows.find((win) => win.id === 1)!, desk.windows.find((win) => win.id === 2)!];
  expect([top.h, bottom.y, bottom.h]).toEqual([300, 300, 500]);
});

it("puts a window in a quarter by a corner, and back where it was when taken out", () => {
  let desk = place(open(EMPTY, "/", AREA), 1, { x: 100, y: 50, w: 500, h: 400 }, AREA);
  desk = snap(desk, 1, "top-right", AREA);
  let win = desk.windows[0];
  expect([win.x, win.y, win.w, win.h, win.zone]).toEqual([600, 0, 600, 400, "top-right"]);
  // From one zone to another, it still goes back to where it was first.
  desk = snap(desk, 1, "left", AREA);
  expect(desk.windows[0].was).toEqual({ x: 100, y: 50, w: 500, h: 400 });
  expect(liftable(desk.windows[0], AREA)).toBe(true);
  // Taken by its bar 100 px in at the middle of its width, it has its size back under the pointer there.
  desk = lift(desk, 1, [300, 100], 0.5, 10, AREA);
  win = desk.windows[0];
  expect([win.x, win.y, win.w, win.h, win.zone, win.was]).toEqual([50, 90, 500, 400, undefined, undefined]);
});

it("takes a window that only ever filled the space out at two thirds of it", () => {
  let desk = open(EMPTY, "/", AREA);
  expect(liftable(desk.windows[0], AREA)).toBe(true);
  desk = lift(desk, 1, [600, 10], 0.5, 10, AREA);
  const win = desk.windows[0];
  expect([win.w, win.h, win.x, win.y]).toEqual([800, 533, 200, 0]);
  expect(liftable(win, AREA)).toBe(false);
  // Filling the screen, it comes out at the size it keeps.
  desk = lift(toggleFull(place(desk, 1, { x: 10, y: 10, w: 400, h: 300 }, AREA), 1), 1, [600, 10], 0.25, 5, AREA);
  expect([desk.windows[0].w, desk.windows[0].h, desk.windows[0].full]).toEqual([400, 300, false]);
});

it("keeps a window in its zone when the space changes, until it is moved by hand", () => {
  let desk = snap(open(EMPTY, "/", AREA), 1, "bottom-left", AREA);
  desk = fit(desk, { w: 1000, h: 600 }, AREA);
  expect([desk.windows[0].x, desk.windows[0].y, desk.windows[0].w, desk.windows[0].h]).toEqual([0, 300, 500, 300]);
  desk = place(desk, 1, { x: 20 }, { w: 1000, h: 600 });
  expect([desk.windows[0].zone, desk.windows[0].was]).toEqual([undefined, undefined]);
});

it("remembers where a window has gone", () => {
  const desk = moved(open(EMPTY, "/sessions", AREA), 1, "/s/main");
  expect(desk.windows[0].path).toBe("/s/main");
  expect(moved(desk, 1, "/s/main")).toBe(desk);
});

it("keeps windows on named desktops: each shows its own, and a window brought forward shows its desktop", () => {
  let desk = open(EMPTY, "/sessions", AREA);
  expect(spacesOf(desk)).toEqual([""]);
  desk = addSpace(desk);
  expect([spacesOf(desk).length, shownSpace(desk)]).toEqual([2, 1]);
  expect(topmost(desk)).toBeUndefined(); // the new desktop is empty
  desk = open(desk, "/files", AREA);
  expect(desk.windows.map((win) => win.space)).toEqual([0, 1]);
  expect(topmost(desk)?.path).toBe("/files");
  expect(shownSpace(addSpace(desk, false))).toBe(1); // added without being shown
  desk = nameSpace(desk, 1, "  papers  ");
  expect(spacesOf(desk)).toEqual(["", "papers"]);
  // Back on the first, its own window is in front; the other's window is brought forward with its desktop.
  desk = showSpace(desk, 0);
  expect(topmost(desk)?.path).toBe("/sessions");
  desk = front(desk, 2);
  expect([shownSpace(desk), topmost(desk)?.path]).toEqual([1, "/files"]);
  // A window taken to another desktop leaves the one shown.
  desk = moveToSpace(desk, 2, 0);
  expect([shownSpace(desk), topmost(desk)]).toEqual([1, undefined]);
  // A desktop taken away gives its windows to the one before it.
  desk = moveToSpace(addSpace(desk), 1, 2);
  desk = removeSpace(desk, 2);
  expect([spacesOf(desk), desk.windows.map((win) => win.space)]).toEqual([["", "papers"], [1, 0]]);
  expect(removeSpace(removeSpace(desk, 1), 0).spaces).toEqual([""]); // the last stays
});

it("puts windows side by side only with those on the desktop shown", () => {
  let desk = snap(open(EMPTY, "/", AREA), 1, "left", AREA);
  desk = open(addSpace(desk), "/files", AREA);
  desk = snap(desk, 2, "right", AREA);
  expect(dividers(desk, AREA)).toEqual([]);
  expect(desk.windows.find((win) => win.id === 2)!.w).toBe(600);
});

it("keeps every window within reach when the screen gets smaller: a piece of its bar in the space", () => {
  let desk = place(open(EMPTY, "/", AREA), 1, { x: 1000, y: 700, w: 400, h: 300 }, AREA);
  desk = fit(desk, { w: 600, h: 400 });
  const win = desk.windows[0];
  expect(win.x).toBeLessThanOrEqual(600 - 96);
  expect(win.y).toBeLessThanOrEqual(400 - 32);
});

it("spreads every window out so that none covers another, each no larger than it is", () => {
  let desk = EMPTY;
  for (const path of ["/", "/files", "/machine", "/papers", "/settings"]) desk = open(desk, path, AREA);
  desk = toggleFull(minimise(desk, 2), 3);
  const spots = spread(desk.windows, AREA);
  const boxes = desk.windows.map((win) => {
    const spot = spots.get(win.id)!;
    expect(spot.scale).toBeGreaterThan(0);
    expect(spot.scale).toBeLessThanOrEqual(1);
    const [w, h] = win.full ? [AREA.w, AREA.h] : [win.w, win.h];
    return { x: spot.x, y: spot.y, r: spot.x + w * spot.scale, b: spot.y + h * spot.scale };
  });
  for (const [index, one] of boxes.entries()) {
    expect(one.x).toBeGreaterThanOrEqual(0);
    expect(one.r).toBeLessThanOrEqual(AREA.w);
    expect(one.b).toBeLessThanOrEqual(AREA.h);
    for (const other of boxes.slice(index + 1)) expect(one.r <= other.x || other.r <= one.x || one.b <= other.y || other.b <= one.y).toBe(true);
  }
  expect(spread([], AREA).size).toBe(0);
});

it("moves a desktop to another position while keeping windows on their desktop and the current desktop active", () => {
  let desk = open(EMPTY, "/reviews", AREA);
  desk = nameSpace(desk, 0, "PAGES");
  desk = open(addSpace(desk), "/papers", AREA);
  desk = nameSpace(desk, 1, "TEX");
  desk = open(addSpace(desk), "/machine", AREA);
  desk = nameSpace(desk, 2, "SUNLIGHT");
  desk = open(addSpace(desk), "/sessions", AREA);
  desk = nameSpace(desk, 3, "TERMINAL");
  // Add a second window on PAGES (space 0) and snap one on TERMINAL (space 3) to verify fields survive.
  desk = snap(desk, 4, "left", AREA);
  desk = open(showSpace(desk, 0), "/files", AREA);
  desk = showSpace(desk, 3); // current is TERMINAL

  // Move current desktop TERMINAL (3) to index 1.
  let next = moveSpace(desk, 3, 1);
  expect(spacesOf(next)).toEqual(["PAGES", "TERMINAL", "TEX", "SUNLIGHT"]);
  expect(shownSpace(next)).toBe(1);
  expect(next.windows.map((w) => [w.path, w.space])).toEqual([
    ["/reviews", 0],
    ["/papers", 2],
    ["/machine", 3],
    ["/sessions", 1],
    ["/files", 0],
  ]);
  expect(next.windows.find((w) => w.id === 4)?.zone).toBe("left");
  expect(topmost(next)?.path).toBe("/sessions");

  // Move PAGES (0) past current (1) to the end (3): current TERMINAL shifts left to 0.
  next = moveSpace(next, 0, 3);
  expect(spacesOf(next)).toEqual(["TERMINAL", "TEX", "SUNLIGHT", "PAGES"]);
  expect(shownSpace(next)).toBe(0);
  expect(next.windows.map((w) => [w.path, w.space])).toEqual([
    ["/reviews", 3],
    ["/papers", 1],
    ["/machine", 2],
    ["/sessions", 0],
    ["/files", 3],
  ]);

  // Move SUNLIGHT (2) left to 1: current (0) stays 0.
  next = moveSpace(next, 2, 1);
  expect(spacesOf(next)).toEqual(["TERMINAL", "SUNLIGHT", "TEX", "PAGES"]);
  expect(shownSpace(next)).toBe(0);
  expect(next.windows.find((w) => w.path === "/machine")?.space).toBe(1);
  expect(next.windows.find((w) => w.path === "/papers")?.space).toBe(2);

  // No-op cases return the exact same reference.
  expect(moveSpace(next, 1, 1)).toBe(next);
  expect(moveSpace(next, -1, 1)).toBe(next);
  expect(moveSpace(next, 1, 4)).toBe(next);
  expect(moveSpace(open(EMPTY, "/", AREA), 0, 0)).toEqual(open(EMPTY, "/", AREA));

  // Works when win.space and desk.space were omitted (implicit 0).
  const implicit: Desk = { windows: [{ id: 1, path: "/sessions", x: 0, y: 0, w: 800, h: 600, min: false, full: false }], next: 2, spaces: ["A", "B"] };
  const movedImplicit = moveSpace(implicit, 0, 1);
  expect(spacesOf(movedImplicit)).toEqual(["B", "A"]);
  expect(shownSpace(movedImplicit)).toBe(1);
  expect(movedImplicit.windows[0].space).toBe(1);
});

it("knows which windows are wholly under others", () => {
  let desk = open(open(EMPTY, "/sessions", AREA), "/files", AREA);
  // The same place: the one behind is not seen at all.
  expect([...covered(desk, AREA)]).toEqual([1]);
  // A corner of it shows.
  desk = place(desk, 2, { x: 100, y: 50 }, AREA);
  expect([...covered(desk, AREA)]).toEqual([]);
  // Two halves side by side over it hide it as one window would.
  desk = open(desk, "/machine", AREA);
  desk = snap(desk, 2, "left", AREA);
  desk = snap(desk, 3, "right", AREA);
  expect([...covered(desk, AREA)]).toEqual([1]);
  // A window put away hides nothing, and nor does one on another desktop.
  expect([...covered(minimise(desk, 3), AREA)]).toEqual([]);
  expect([...covered(moveToSpace(addSpace(desk, false), 3, 1), AREA)]).toEqual([]);
  // Nor does one that is on its way out.
  expect([...covered(desk, AREA, 3)]).toEqual([]);
});

it("counts a window that fills the space by the space, not by the size it goes back to", () => {
  let desk = open(open(EMPTY, "/sessions", AREA), "/files", AREA);
  desk = place(desk, 2, { x: 100, y: 50, w: 500, h: 400 }, AREA);
  expect([...covered(desk, AREA)]).toEqual([]);
  expect([...covered(toggleFull(desk, 2), AREA)]).toEqual([1]);
});
