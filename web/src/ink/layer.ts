// The writing surface over one page: two canvases (what is written, and the stroke under
// the pen) and the pointer handling that makes it feel like paper.
//
// What keeps the ink under the pen tip: every sample the system has is used
// (`getCoalescedEvents`), the points it predicts are drawn ahead of the pen and thrown
// away when the real ones come (`getPredictedEvents`), the stroke being written lives on a
// canvas of its own so the page's other strokes are not drawn again, and that canvas asks
// for the low-latency path where the browser has one.
//
// The canvases are kept in a shadow root of their own: a tool that looks for "the canvas" of
// its page (Sunlight puts its PDF in place of the first one) cannot take the ink for it.

import { paint } from "./draw";
import { inkStyle } from "./style";
import { hit, leanOf, toolFor, type Stroke, type Writing } from "./model";
import type { Notebook } from "./notebook";
import { ERASER_REACH, type InkTools } from "./tools";

/** iOS gives a page a few hundred megabytes of canvas in all; a page of ink gets 20 of them. */
const LARGEST = 5_000_000;

/** A pointer that stays within this many pixels of where it came down has not moved. */
const TAP_REACH = 4;
/** A pen that leans less than this is held upright; its lean is not kept. */
const UPRIGHT = 0.05;

const SHEET_STYLE = `:host{position:absolute;inset:0;pointer-events:none;z-index:5;mix-blend-mode:multiply}
canvas{position:absolute;inset:0;width:100%;height:100%;max-width:none}`;

interface Writing_ {
  pointer: number;
  /** Written with a finger: a second finger makes it a pinch instead. */
  finger: boolean;
  tool: Writing;
  stroke: Stroke;
  /** Whether the pen told a pressure that is worth keeping. */
  pressed: boolean;
  /** Whether the pen leaned anywhere along the stroke. */
  leaned: boolean;
  /** Points the system expects next; drawn, never kept. */
  ahead: number[];
  /** The eraser has taken something in this drag already. */
  erased?: boolean;
  /** Where the pointer came down, in CSS pixels, and whether it has left that spot. */
  tapped?: [number, number];
  moved?: boolean;
}

export class InkLayer {
  /** Holds the canvases, out of reach of the page's own scripts and styles. */
  private sheet = document.createElement("div");
  private base = document.createElement("canvas");
  private live = document.createElement("canvas");
  private drawn: Stroke[] = [];
  private writing: Writing_ | null = null;
  private frame = 0;
  private sized: ResizeObserver;
  private seen: IntersectionObserver;
  /** Near the screen; far from it the ink gives its canvas back. */
  private near = true;
  private stops: (() => void)[] = [];
  private width = 0;
  private height = 0;
  private quietUntil = 0;
  /** Where a Pencil hovers above the page, before it touches it. */
  private hover: [number, number] | null = null;

  constructor(
    private host: HTMLElement,
    private page: string,
    private book: Notebook,
    private tools: InkTools,
  ) {
    inkStyle();
    this.base.className = "ink-canvas";
    this.live.className = "ink-canvas";
    this.sheet.className = "ink-sheet";
    const root = this.sheet.attachShadow({ mode: "open" });
    const style = document.createElement("style");
    style.textContent = SHEET_STYLE;
    root.append(style, this.base, this.live);
    host.append(this.sheet);
    this.sized = new ResizeObserver(() => this.resize());
    this.sized.observe(host);
    this.seen = new IntersectionObserver(
      (entries) => {
        const near = entries[entries.length - 1].isIntersecting;
        if (near === this.near) return;
        this.near = near;
        if (near) this.refresh();
        else if (!this.writing) {
          this.base.width = 0;
          this.base.height = 0;
          this.drawn = [];
        }
      },
      { rootMargin: "800px 0px" },
    );
    this.seen.observe(host);
    this.stops.push(book.subscribe(() => this.refresh()), tools.subscribe(() => this.mark()));
    const on = <K extends keyof HTMLElementEventMap>(name: K, handler: (event: HTMLElementEventMap[K]) => void, options?: AddEventListenerOptions) => {
      host.addEventListener(name, handler, options);
      this.stops.push(() => host.removeEventListener(name, handler, options));
    };
    on("pointerdown", (event) => this.down(event));
    on("pointermove", (event) => this.move(event));
    on("pointerup", (event) => this.up(event));
    on("pointercancel", (event) => this.cancel(event));
    on("pointerleave", (event) => {
      if (event.pointerType !== "pen" || !this.hover) return;
      this.hover = null;
      this.ask();
    });
    // Capture that goes without an up or a cancel must not leave the layer deaf to the next pen.
    on("lostpointercapture", (event) => this.cancel(event));
    // A Pencil is a touch to Safari and would scroll the page; stopping the touch here
    // leaves the pointer events that write. A finger keeps scrolling unless it writes too.
    const touch = (event: TouchEvent) => {
      const stylus = Array.from(event.touches).some((one) => (one as Touch & { touchType?: string }).touchType === "stylus");
      // While a stroke is being written, the hand resting on the screen must not scroll it away.
      if (stylus || this.writing || (tools.finger && tools.tool !== "hand")) event.preventDefault();
    };
    on("touchstart", touch, { passive: false });
    on("touchmove", touch, { passive: false });
    // While a stroke is written, the page underneath gets no mouse events of its own.
    // Nor the click that the end of a stroke would otherwise be to it.
    const quiet = (event: Event) => {
      if (!this.writing && performance.now() > this.quietUntil) return;
      event.stopPropagation();
      if (event.type === "click") event.preventDefault();
    };
    for (const name of ["mousedown", "mousemove", "mouseup", "click"] as const) on(name, quiet, { capture: true });
    this.mark();
    this.resize();
  }

  destroy() {
    cancelAnimationFrame(this.frame);
    this.sized.disconnect();
    this.seen.disconnect();
    for (const stop of this.stops) stop();
    for (const canvas of [this.base, this.live]) {
      // Safari gives a canvas's memory back at once only when it is sized to nothing.
      canvas.width = 0;
      canvas.height = 0;
      canvas.remove();
    }
    this.sheet.remove();
    this.host.classList.remove("ink-page", "ink-writing", "ink-finger");
    this.host.removeAttribute("data-strokes");
  }

  /** Puts the ink back on its page if the page's own script took it off. */
  keep() {
    if (this.sheet.parentNode !== this.host) this.host.append(this.sheet);
  }

  /** How the page behaves under a finger and a mouse follows the tool. */
  private mark() {
    this.host.classList.add("ink-page");
    this.host.classList.toggle("ink-writing", this.tools.tool !== "hand");
    this.host.classList.toggle("ink-finger", this.tools.finger && this.tools.tool !== "hand");
  }

  /** A canvas holds memory only once it has something to show. */
  private fit(canvas: HTMLCanvasElement) {
    if (canvas.width === this.width && canvas.height === this.height) return;
    canvas.width = this.width;
    canvas.height = this.height;
  }

  private resize() {
    const width = this.host.clientWidth;
    const height = this.host.clientHeight;
    if (!width || !height) return;
    const ratio = Math.min(window.devicePixelRatio || 1, 2, Math.sqrt(LARGEST / (width * height)));
    const [w, h] = [Math.round(width * ratio), Math.round(height * ratio)];
    if (w === this.width && h === this.height) return;
    this.width = w;
    this.height = h;
    if (this.live.width) this.fit(this.live);
    this.drawn = [];
    this.refresh();
    this.sketch();
  }

  /** Brings the lower canvas up to the notebook. One stroke more is drawn on top; anything else is drawn afresh. */
  private refresh() {
    const strokes = this.book.page(this.page);
    this.host.setAttribute("data-strokes", String(strokes.length));
    if ((strokes === this.drawn && this.base.width > 0) || !this.width || !this.near) return;
    const sized = this.base.width === this.width && this.base.height === this.height;
    if (strokes.length === 0 && !this.base.width) {
      this.drawn = strokes;
      return;
    }
    this.fit(this.base);
    const ctx = this.base.getContext("2d");
    if (!ctx) return;
    const one = sized && strokes.length === this.drawn.length + 1 && this.drawn.every((stroke, n) => stroke === strokes[n]);
    if (!one) ctx.clearRect(0, 0, this.width, this.height);
    for (const stroke of one ? [strokes[strokes.length - 1]] : strokes) paint(ctx, stroke, this.width, this.height);
    this.drawn = strokes;
  }

  /** Draws the stroke under the pen, with the points expected next. */
  private sketch() {
    cancelAnimationFrame(this.frame);
    this.frame = 0;
    if (!this.live.width) return;
    const ctx = this.live.getContext("2d", { desynchronized: true });
    if (!ctx) return;
    ctx.clearRect(0, 0, this.width, this.height);
    const now = this.writing;
    if (!now) {
      if (this.hover) this.preview(ctx, this.hover);
      return;
    }
    if (now.tool === "eraser") return;
    const points = now.ahead.length ? [...now.stroke.points, ...now.ahead] : now.stroke.points;
    const count = points.length / 2;
    const pressure = now.pressed ? padded(now.stroke.pressure!, count) : undefined;
    const tilt = now.leaned ? padded(now.stroke.tilt!, count) : undefined;
    const azimuth = now.leaned ? padded(now.stroke.azimuth!, count) : undefined;
    paint(ctx, { ...now.stroke, points, pressure, tilt, azimuth }, this.width, this.height, false);
  }

  /** Where a hovering Pencil would land, and how wide it would write: a faint dot, or a ring for the eraser. */
  private preview(ctx: CanvasRenderingContext2D, [x, y]: [number, number]) {
    const tool = toolFor("pen", this.tools);
    if (!tool) return;
    ctx.save();
    ctx.beginPath();
    if (tool === "eraser") {
      ctx.arc(x * this.width, y * this.height, ERASER_REACH * this.width, 0, Math.PI * 2);
      ctx.strokeStyle = "rgba(60, 60, 67, 0.5)";
      ctx.lineWidth = Math.max(1, this.width / 600);
      ctx.stroke();
    } else {
      ctx.arc(x * this.width, y * this.height, Math.max(1.5, (this.tools.width(tool) * this.width) / 2), 0, Math.PI * 2);
      ctx.globalAlpha = 0.45;
      ctx.fillStyle = this.tools.colour(tool);
      ctx.fill();
    }
    ctx.restore();
  }

  private ask() {
    if (!this.frame) this.frame = requestAnimationFrame(() => this.sketch());
  }

  private where(event: { clientX: number; clientY: number }): [number, number] {
    const box = this.host.getBoundingClientRect();
    return [(event.clientX - box.left) / box.width, (event.clientY - box.top) / box.height];
  }

  private erase(x: number, y: number, now: Writing_) {
    const all = this.book.page(this.page);
    const left = all.filter((stroke) => !hit(stroke, x, y, ERASER_REACH, this.host.clientHeight / this.host.clientWidth));
    if (left.length === all.length) return;
    // One drag is one step to undo, however many strokes it passes over.
    this.book.replace(this.page, left, now.erased);
    now.erased = true;
  }

  private down(event: PointerEvent) {
    // Two fingers zoom: what the first one began is no stroke.
    if (this.writing?.finger && event.pointerType === "touch") {
      this.writing = null;
      this.sketch();
      return;
    }
    // A second pointer (a palm, another finger) does not take over the stroke being written.
    if (this.writing || (event.pointerType === "mouse" && event.button !== 0)) return;
    const tool = toolFor(event.pointerType, this.tools);
    if (!tool) return;
    event.preventDefault();
    try {
      this.host.setPointerCapture(event.pointerId);
    } catch {
      // not a pointer that can be captured
    }
    const [x, y] = this.where(event);
    const kind = tool === "eraser" ? this.tools.lastWriting : tool;
    const { lean, azimuth } = leanOf(event);
    const stroke: Stroke = { tool: kind, colour: this.tools.colour(kind), width: this.tools.width(kind), points: [x, y], pressure: [event.pressure], tilt: [lean], azimuth: [azimuth] };
    this.hover = null;
    this.writing = { pointer: event.pointerId, finger: event.pointerType === "touch", tool, stroke, pressed: false, leaned: event.pointerType === "pen" && lean > UPRIGHT, ahead: [], tapped: [event.clientX, event.clientY] };
    if (tool === "eraser") this.erase(x, y, this.writing);
    else {
      this.fit(this.live);
      this.ask();
    }
  }

  private move(event: PointerEvent) {
    const now = this.writing;
    // A Pencil above the page, not touching it, shows where it would write.
    if (!now && event.pointerType === "pen" && event.buttons === 0) {
      this.hover = this.where(event);
      this.fit(this.live);
      this.ask();
      return;
    }
    if (!now || now.pointer !== event.pointerId) return;
    if (now.tapped && Math.hypot(event.clientX - now.tapped[0], event.clientY - now.tapped[1]) > TAP_REACH) now.moved = true;
    const events = event.getCoalescedEvents?.() ?? [];
    for (const one of events.length > 0 ? events : [event]) {
      const [x, y] = this.where(one);
      if (now.tool === "eraser") {
        this.erase(x, y, now);
        continue;
      }
      now.stroke.points.push(x, y);
      now.stroke.pressure!.push(one.pressure);
      const { lean, azimuth } = leanOf(one);
      now.stroke.tilt!.push(lean);
      now.stroke.azimuth!.push(azimuth);
      if (event.pointerType === "pen" && lean > UPRIGHT) now.leaned = true;
      // A mouse and a finger report a constant; only a pen's changing pressure is kept.
      if (event.pointerType === "pen" && one.pressure > 0 && one.pressure !== 0.5) now.pressed = true;
    }
    if (now.tool === "eraser") return;
    now.ahead = [];
    for (const one of event.getPredictedEvents?.() ?? []) now.ahead.push(...this.where(one));
    this.ask();
  }

  private up(event: PointerEvent) {
    const now = this.writing;
    if (!now || now.pointer !== event.pointerId) return;
    this.writing = null;
    if (now.tapped && this.tools.tool === "hand" && !now.moved) {
      // With the hand chosen, a Pencil that only touched the page meant what lies there
      // (a link, a button of the tool underneath), not a dot of ink.
      this.sketch();
      const under = document.elementFromPoint(event.clientX, event.clientY);
      if (under instanceof HTMLElement) under.click();
      return;
    }
    this.quietUntil = performance.now() + 350;
    if (now.tool !== "eraser") {
      const round = (value: number, to: number) => Math.round(value * to) / to;
      const stroke: Stroke = { ...now.stroke, points: now.stroke.points.map((value) => round(value, 1e5)) };
      if (now.pressed) stroke.pressure = now.stroke.pressure!.map((value) => round(value, 100));
      else delete stroke.pressure;
      if (now.leaned) {
        stroke.tilt = now.stroke.tilt!.map((value) => round(value, 100));
        stroke.azimuth = now.stroke.azimuth!.map((value) => round(value, 100));
      } else {
        delete stroke.tilt;
        delete stroke.azimuth;
      }
      // Onto the lower canvas first, then off the upper one, so the stroke never blinks.
      this.book.add(this.page, stroke);
    }
    this.sketch();
  }

  /** What the system takes away mid-stroke (palm rejection, a gesture) leaves no mark. */
  private cancel(event: PointerEvent) {
    if (this.writing?.pointer !== event.pointerId) return;
    this.writing = null;
    this.sketch();
  }
}

/** The pressures, with the last one repeated for the points that are only expected. */
function padded(pressure: number[], length: number): number[] {
  const out = pressure.slice(0, length);
  while (out.length < length) out.push(out[out.length - 1] ?? 0.5);
  return out;
}
