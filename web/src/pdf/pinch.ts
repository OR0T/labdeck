// Zooming a sheet of pages with two fingers or a trackpad, instead of the browser zooming the
// whole app. While the fingers move the sheet is only scaled on screen (cheap, so it follows
// them); when they let go the zoom is set once and the pages are drawn anew at that size,
// with the point that was between the fingers kept where it is.
//
// A pinch reaches a page in three ways: two touches (phones, iPads), Safari's gesture events
// (its trackpad pinch, and alongside touches on iOS), and a wheel with Control held (the
// trackpad pinch of Chrome, Edge and Firefox).

/** How long a trackpad pinch may pause before it counts as done, in milliseconds. */
const WHEEL_DONE_MS = 180;

export interface Focus {
  /** The point in the sheet, in its pixels before the zoom. */
  at: [number, number];
  /** Where on the screen that point is to stay. */
  client: [number, number];
  /** How many times larger the sheet becomes. */
  scale: number;
  /** The sheet's width before. */
  width: number;
}

interface Going {
  from: number;
  width: number;
  scale: number;
  at: [number, number];
  start: [number, number];
  now: [number, number];
  by: "touch" | "gesture" | "wheel";
}

type GestureLike = Event & { scale: number; clientX: number; clientY: number };

/**
 * Listens on `scroller` for pinches over `sheet`. `zoom()` is the zoom now; `zoomTo` is told
 * the new zoom, kept within `least` and `most`, and the point to keep in place.
 */
export function pinch(scroller: HTMLElement, sheet: HTMLElement, zoom: () => number, zoomTo: (zoom: number, focus: Focus) => void, least: number, most: number): () => void {
  let going: Going | null = null;
  let wheelTimer: ReturnType<typeof setTimeout> | undefined;
  let gap = 0;

  const begin = (by: Going["by"], client: [number, number]) => {
    const box = sheet.getBoundingClientRect();
    going = { from: zoom(), width: box.width, scale: 1, at: [client[0] - box.left, client[1] - box.top], start: client, now: client, by };
  };
  const show = () => {
    if (!going) return;
    const lowest = least / going.from;
    const highest = most / going.from;
    going.scale = Math.min(highest, Math.max(lowest, going.scale));
    sheet.style.transformOrigin = `${going.at[0]}px ${going.at[1]}px`;
    sheet.style.transform = `translate(${going.now[0] - going.start[0]}px, ${going.now[1] - going.start[1]}px) scale(${going.scale})`;
  };
  const end = () => {
    const done = going;
    going = null;
    if (!done) return;
    sheet.style.transform = "";
    sheet.style.transformOrigin = "";
    if (Math.abs(done.scale - 1) < 0.01) return;
    zoomTo(done.from * done.scale, { at: done.at, client: done.now, scale: done.scale, width: done.width });
  };

  // Only fingers count: a Pencil and the palm resting beside it are not a pinch.
  const fingers = (list: TouchList) => Array.from(list).filter((touch) => (touch as Touch & { touchType?: string }).touchType !== "stylus");
  const middle = (a: Touch, b: Touch): [number, number] => [(a.clientX + b.clientX) / 2, (a.clientY + b.clientY) / 2];
  const apart = (a: Touch, b: Touch) => Math.hypot(a.clientX - b.clientX, a.clientY - b.clientY);

  const touchstart = (event: TouchEvent) => {
    const two = fingers(event.touches);
    if (two.length !== 2) return;
    if (going?.by !== "touch") {
      begin("touch", middle(two[0], two[1]));
      gap = apart(two[0], two[1]) || 1;
    }
  };
  const touchmove = (event: TouchEvent) => {
    const two = fingers(event.touches);
    if (going?.by !== "touch" || two.length !== 2) return;
    event.preventDefault();
    going.scale = apart(two[0], two[1]) / gap;
    going.now = middle(two[0], two[1]);
    show();
  };
  const touchend = (event: TouchEvent) => {
    if (going?.by === "touch" && fingers(event.touches).length < 2) end();
  };

  // Safari: its trackpad pinch, and on iOS the same gesture as the touches above, which lead.
  const gesture = (event: Event) => {
    event.preventDefault();
    const { scale, clientX, clientY } = event as GestureLike;
    if (going && going.by !== "gesture") return;
    if (event.type === "gesturestart") begin("gesture", [clientX, clientY]);
    else if (!going) return;
    if (event.type === "gestureend") {
      end();
      return;
    }
    going!.scale = scale;
    show();
  };

  const wheel = (event: WheelEvent) => {
    if (!event.ctrlKey) return;
    event.preventDefault();
    if (going && going.by !== "wheel") return;
    if (!going) begin("wheel", [event.clientX, event.clientY]);
    // Lines and pages are counted as pixels a line or a page high.
    const pixels = event.deltaY * (event.deltaMode === 1 ? 16 : event.deltaMode === 2 ? 400 : 1);
    going!.scale *= Math.exp(-Math.max(-50, Math.min(50, pixels)) / 100);
    show();
    clearTimeout(wheelTimer);
    wheelTimer = setTimeout(end, WHEEL_DONE_MS);
  };

  const listeners: [string, (event: never) => void, AddEventListenerOptions][] = [
    ["touchstart", touchstart, { passive: true }],
    ["touchmove", touchmove, { passive: false }],
    ["touchend", touchend, { passive: true }],
    ["touchcancel", touchend, { passive: true }],
    ["gesturestart", gesture, { passive: false }],
    ["gesturechange", gesture, { passive: false }],
    ["gestureend", gesture, { passive: false }],
    ["wheel", wheel, { passive: false }],
  ];
  for (const [name, handler, options] of listeners) scroller.addEventListener(name, handler as EventListener, options);
  return () => {
    clearTimeout(wheelTimer);
    for (const [name, handler, options] of listeners) scroller.removeEventListener(name, handler as EventListener, options);
  };
}

/** Scrolls so the point that was between the fingers is back under them once the sheet has its new size. */
export function keepInPlace(scroller: HTMLElement, sheet: HTMLElement, focus: Focus) {
  const box = sheet.getBoundingClientRect();
  // As much larger as the sheet became, which a zoom kept within bounds may not be.
  const grown = box.width / focus.width;
  scroller.scrollLeft += box.left + focus.at[0] * grown - focus.client[0];
  scroller.scrollTop += box.top + focus.at[1] * grown - focus.client[1];
}
