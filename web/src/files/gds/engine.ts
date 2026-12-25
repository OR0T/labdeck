// The layout on the screen: the window on it, the gestures that move it, asking for what it
// shows, and drawing that with the labels, rulers and scale bar over it.

import { Changed, getFrame, type Info, type Wanted } from "./api";
import type { Frame } from "./frame";
import { Scene, type Look } from "./scene";
import { snap } from "./snap";
import {
  fitView,
  grown,
  inside,
  lengthText,
  niceLength,
  toScreen,
  toWorld,
  visible,
  zoomAt,
  type Box,
  type Size,
  type View,
} from "./viewport";

export type Tool = "pan" | "box" | "ruler";

export interface Settings {
  cell: number;
  depth: number;
  hidden: Set<number>;
  tool: Tool;
}

export interface Events {
  /** Something was left out of the picture, or all is shown. */
  partial(partial: boolean): void;
  /** A first picture, or a new one, is on the screen. */
  drawn(): void;
  failed(message: string): void;
  changed(): void;
  rulers(count: number): void;
}

type Point = [number, number];
type Ruler = [Point, Point];

/** A frame slower than this is not redrawn while a gesture runs: the last picture is moved. */
const SLOW_MS = 60;
const MARGIN = 0.25;
const NAMES = 400;

const rgb = (hex: string): [number, number, number] => {
  const n = parseInt(hex.slice(1), 16);
  return [(n >> 16) / 255, ((n >> 8) & 255) / 255, (n & 255) / 255];
};

export class Engine {
  view: View = { cx: 0, cy: 0, s: 1 };
  private size: Size = { w: 0, h: 0 };
  private settings: Settings;
  private looks: (Look & { colour: string })[];
  private scene: Scene;
  private pen: CanvasRenderingContext2D;
  private frame: Frame | null = null;
  private fetched: { box: Box; s: number; key: string; partial: boolean } | null = null;
  private asking: AbortController | null = null;
  private failedKey = "";
  private drawnView: View = { cx: 0, cy: 0, s: 1 };
  /** The window of the picture that is on the screen. */
  private shown: View | null = null;
  /** When the card was given the picture it is still drawing. */
  private sent = 0;
  private stale = false;
  private arrived = false;
  private showing = false;
  private pending = false;
  private slow = false;
  private moving = false;
  private pumpTimer = 0;
  private idleTimer = 0;
  private rulers: Ruler[] = [];
  private start: Point | null = null;
  private hover: Point | null = null;
  private zoomBox: [number, number, number, number] | null = null;
  private pointers = new Map<number, Point>();
  private drag: { from: Point; view: View; moved: boolean; spent: boolean } | null = null;
  private pinch: { mid: Point; distance: number; view: View } | null = null;
  private gesture = 1;
  private undo: (() => void)[] = [];
  private gone = false;
  /** The window is as fitted: a change of the stage's size fits it again. */
  private fitted = true;

  static create(
    parts: { stage: HTMLElement; shapes: HTMLCanvasElement; over: HTMLCanvasElement; readout: HTMLElement },
    path: string,
    info: Info,
    settings: Settings,
    events: Events,
  ): Engine | null {
    const scene = Scene.create(parts.shapes);
    const pen = parts.over.getContext("2d");
    return scene && pen ? new Engine(parts, scene, pen, path, info, settings, events) : null;
  }

  private constructor(
    private parts: { stage: HTMLElement; shapes: HTMLCanvasElement; over: HTMLCanvasElement; readout: HTMLElement },
    scene: Scene,
    pen: CanvasRenderingContext2D,
    private path: string,
    private info: Info,
    settings: Settings,
    private events: Events,
  ) {
    this.scene = scene;
    this.pen = pen;
    this.settings = settings;
    this.looks = info.layers.map((l) => ({
      index: l.index,
      fill: rgb(l.fill),
      frame: rgb(l.frame),
      pattern: Uint32Array.from(l.pattern),
      colour: l.frame,
    }));
    this.listen();
    this.keepContext();
    const sizes = new ResizeObserver(() => this.resize());
    sizes.observe(parts.stage);
    // A change of theme changes the ground the layout is drawn on.
    const themes = new MutationObserver(() => this.repaint());
    themes.observe(document.documentElement, { attributes: true });
    this.undo.push(
      () => sizes.disconnect(),
      () => themes.disconnect(),
    );
    this.resize();
    this.fit();
  }

  dispose() {
    this.gone = true;
    this.asking?.abort();
    clearTimeout(this.pumpTimer);
    clearTimeout(this.idleTimer);
    for (const undo of this.undo) undo();
    this.scene.dispose();
  }

  /** The card's memory can be taken away, and is given back empty. */
  private keepContext() {
    const canvas = this.parts.shapes;
    // Without this the context is never given back.
    const lost = (e: Event) => e.preventDefault();
    const restored = () => {
      const scene = Scene.create(canvas);
      if (!scene) return;
      this.scene = scene;
      if (this.frame) scene.load(this.frame);
      this.sent = 0;
      this.slow = false;
      this.repaint();
    };
    canvas.addEventListener("webglcontextlost", lost);
    canvas.addEventListener("webglcontextrestored", restored);
    this.undo.push(
      () => canvas.removeEventListener("webglcontextlost", lost),
      () => canvas.removeEventListener("webglcontextrestored", restored),
    );
  }

  set(settings: Settings) {
    const other = settings.cell !== this.settings.cell;
    if (settings.tool !== this.settings.tool) this.start = this.hover = this.zoomBox = null;
    this.settings = settings;
    if (other) {
      // Nothing held is of this cell, and what is on its way may be of another.
      this.frame = null;
      this.fetched = null;
      this.scene.load({ origin: [0, 0], min_px: 1, truncated: false, groups: [], outlines: [], labels: [] });
      this.rulers = [];
      this.events.rulers(0);
      this.fit();
    }
    if (this.key() !== this.fetched?.key) {
      this.asking?.abort();
      this.asking = null;
      this.pump();
    }
    this.repaint();
  }

  clearRulers() {
    this.rulers = [];
    this.start = this.hover = null;
    this.events.rulers(0);
    this.redraw();
  }

  fit() {
    const box = this.info.cells[this.settings.cell]?.bbox;
    if (!box || !this.size.w) return;
    this.moveTo(fitView(box, this.size), false);
    this.fitted = true;
  }

  /** Draws the shapes again, not only what lies over them. */
  private repaint() {
    this.stale = true;
    this.redraw();
  }

  zoom(factor: number) {
    this.moveTo(zoomAt(this.view, this.size, this.size.w / 2, this.size.h / 2, factor), false);
  }

  private key() {
    const { cell, depth, hidden } = this.settings;
    return `${cell}:${depth}:${[...hidden].sort((a, b) => a - b).join(",")}`;
  }

  private moveTo(view: View, gesture: boolean) {
    this.fitted = false;
    this.view = view;
    this.moving = gesture;
    this.stale = true;
    this.redraw();
    this.pumpTimer ||= window.setTimeout(() => {
      this.pumpTimer = 0;
      this.pump();
    }, 90);
  }

  /** Asks for what the window shows, one request at a time. */
  private pump() {
    if (this.gone || this.asking || !this.size.w) return;
    const key = this.key();
    const shown = visible(this.view, this.size);
    const have = this.fetched;
    const near = have && this.view.s / have.s;
    if (have && near && have.key === key && inside(shown, have.box) && near < 1.5 && (near > 0.67 || !have.partial))
      return;
    const ratio = Math.min(window.devicePixelRatio || 1, 1.5);
    const box = grown(shown, MARGIN);
    const wanted: Wanted = {
      cell: this.settings.cell,
      box,
      scale: this.view.s * ratio,
      depth: this.settings.depth,
      hidden: [...this.settings.hidden],
    };
    const asked = `${key}:${box.join()}`;
    if (asked === this.failedKey) return;
    const asking = (this.asking = new AbortController());
    const s = this.view.s;
    getFrame(this.path, this.info.stamp, wanted, asking.signal).then(
      (frame) => {
        if (this.asking !== asking) return;
        this.asking = null;
        this.frame = frame;
        this.scene.load(frame);
        const partial = frame.truncated || frame.min_px > 1;
        this.fetched = { box, s, key, partial };
        this.events.partial(frame.truncated);
        this.moving = false;
        this.redraw(true);
        this.pump();
      },
      (error: unknown) => {
        if (this.asking !== asking) return;
        this.asking = null;
        if (error instanceof Changed) return this.events.changed();
        this.failedKey = asked;
        this.events.failed(error instanceof Error ? error.message : "");
      },
    );
  }

  private resize() {
    const { clientWidth: w, clientHeight: h } = this.parts.stage;
    if (!w || !h) return;
    const first = !this.size.w;
    this.size = { w, h };
    const ratio = Math.min(window.devicePixelRatio || 1, 2);
    for (const canvas of [this.parts.shapes, this.parts.over]) {
      canvas.width = Math.round(w * ratio);
      canvas.height = Math.round(h * ratio);
    }
    this.moving = false;
    if (first || this.fitted) this.fit();
    else this.moveTo(this.view, false);
  }

  private redraw(arrived = false) {
    if (arrived) this.arrived = true;
    if (this.pending || this.gone) return;
    this.pending = true;
    requestAnimationFrame(() => this.tick());
  }

  /** One frame of the screen. The card is given one picture at a time; while it is on a slow
   *  one, the last is moved under the pointer. */
  private tick() {
    this.pending = false;
    if (this.gone) return;
    const busy = this.scene.busy();
    if (this.sent) {
      if (busy) {
        this.shift();
      } else {
        this.slow = performance.now() - this.sent > SLOW_MS;
        this.sent = 0;
        this.shown = this.drawnView;
        this.parts.shapes.style.transform = "";
        if (this.showing) this.events.drawn();
        this.showing = false;
      }
    }
    const behind = this.stale || this.arrived;
    if (!busy && behind) {
      if (this.slow && this.moving && !this.arrived) {
        this.shift();
        this.wait();
      } else {
        this.paint();
      }
    }
    if (this.sent) this.shift();
    this.over();
    if (this.sent) this.redraw();
  }

  /** Draws in full once the gesture has stopped. */
  private wait() {
    clearTimeout(this.idleTimer);
    this.idleTimer = window.setTimeout(() => {
      this.moving = false;
      this.redraw();
    }, 140);
  }

  /** Moves the picture on the screen to where the window is now. */
  private shift() {
    const { view: v, shown: d } = this;
    if (!d) return;
    const k = v.s / d.s;
    this.parts.shapes.style.transform = `translate(${(d.cx - v.cx) * v.s}px, ${(v.cy - d.cy) * v.s}px) scale(${k})`;
  }

  private paint() {
    const ratio = this.parts.shapes.width / this.size.w;
    const ground = getComputedStyle(this.parts.stage).backgroundColor.match(/[\d.]+/g) ?? ["255", "255", "255"];
    const [r, g, b] = ground.map((v) => Number(v) / 255);
    const looks = this.looks.filter((l) => !this.settings.hidden.has(l.index));
    const { view, scene } = this;
    scene.draw(looks, [scene.origin[0] - view.cx, scene.origin[1] - view.cy], view.s, ratio, [r, g, b]);
    this.drawnView = view;
    this.stale = false;
    this.showing ||= this.arrived;
    this.arrived = false;
    this.sent = performance.now();
    // A quick card has it on the screen with this frame.
    if (!this.slow) this.parts.shapes.style.transform = "";
  }

  /** Outlines and names of closed cells, texts, rulers, the box being dragged, the scale bar. */
  private over() {
    const { pen, size, view, frame } = this;
    const ratio = this.parts.over.width / size.w;
    pen.setTransform(ratio, 0, 0, ratio, 0, 0);
    pen.clearRect(0, 0, size.w, size.h);
    const style = getComputedStyle(this.parts.stage);
    const ink = style.color;
    const halo = style.backgroundColor;
    const accent = style.getPropertyValue("--accent") || ink;
    const at = (x: number, y: number) => toScreen(view, size, x, y);
    const write = (text: string, x: number, y: number, colour: string) => {
      pen.strokeStyle = halo;
      pen.lineWidth = 3;
      pen.strokeText(text, x, y);
      pen.fillStyle = colour;
      pen.fillText(text, x, y);
    };
    pen.textBaseline = "middle";
    pen.textAlign = "center";
    pen.font = `11px ${style.getPropertyValue("--font-num") || "monospace"}`;
    pen.lineJoin = "round";
    if (frame) {
      const [ox, oy] = frame.origin;
      pen.strokeStyle = ink;
      pen.lineWidth = 1;
      pen.beginPath();
      for (const [, x0, y0, x1, y1] of frame.outlines) {
        const [sx, sy] = at(ox + x0, oy + y1);
        pen.rect(sx, sy, (x1 - x0) * view.s, (y1 - y0) * view.s);
      }
      pen.stroke();
      let names = 0;
      for (const [cell, x0, y0, x1, y1] of frame.outlines) {
        const [w, h] = [(x1 - x0) * view.s, (y1 - y0) * view.s];
        if (names >= NAMES || w < 36 || h < 12) continue;
        const [sx, sy] = at(ox + (x0 + x1) / 2, oy + (y0 + y1) / 2);
        if (sx < 0 || sy < 0 || sx > size.w || sy > size.h) continue;
        names += 1;
        const name = this.info.cells[cell].name;
        write(name.slice(0, Math.max(3, Math.floor(w / 7))), sx, sy, ink);
      }
      const colours = new Map(this.looks.map((l) => [l.index, l.colour]));
      for (const [layer, x, y, text] of frame.labels) {
        if (this.settings.hidden.has(layer)) continue;
        const [sx, sy] = at(ox + x, oy + y);
        if (sx >= 0 && sy >= 0 && sx <= size.w && sy <= size.h) write(text, sx, sy, colours.get(layer) ?? ink);
      }
    }
    const measured: Ruler[] = [...this.rulers];
    if (this.start && this.hover) measured.push([this.start, this.hover]);
    for (const [a, b] of measured) {
      const [ax, ay] = at(...a);
      const [bx, by] = at(...b);
      pen.strokeStyle = halo;
      pen.lineWidth = 4;
      for (const [colour, width] of [
        [halo, 4],
        [accent, 1.5],
      ] as const) {
        pen.strokeStyle = colour;
        pen.lineWidth = width;
        pen.beginPath();
        pen.moveTo(ax, ay);
        pen.lineTo(bx, by);
        for (const [x, y] of [
          [ax, ay],
          [bx, by],
        ]) {
          pen.moveTo(x - 4, y - 4);
          pen.lineTo(x + 4, y + 4);
          pen.moveTo(x + 4, y - 4);
          pen.lineTo(x - 4, y + 4);
        }
        pen.stroke();
      }
      const unit = this.info.metres_per_dbu;
      const [dx, dy] = [Math.abs(b[0] - a[0]) * unit, Math.abs(b[1] - a[1]) * unit];
      let text = lengthText(Math.hypot(dx, dy));
      if (dx && dy) text += `  (Δx ${lengthText(dx)}, Δy ${lengthText(dy)})`;
      write(text, (ax + bx) / 2, (ay + by) / 2 - 12, ink);
    }
    if (this.zoomBox) {
      const [x0, y0, x1, y1] = this.zoomBox;
      pen.strokeStyle = accent;
      pen.lineWidth = 1.5;
      pen.strokeRect(Math.min(x0, x1), Math.min(y0, y1), Math.abs(x1 - x0), Math.abs(y1 - y0));
    }
    const unit = this.info.metres_per_dbu;
    const length = niceLength((110 / view.s) * unit);
    const wide = (length / unit) * view.s;
    const [right, bottom] = [size.w - 12, size.h - 14];
    pen.fillStyle = halo;
    pen.fillRect(right - wide - 4, bottom - 18, wide + 8, 26);
    pen.fillStyle = ink;
    pen.fillRect(right - wide, bottom, wide, 2);
    pen.fillRect(right - wide, bottom - 4, 2, 8);
    pen.fillRect(right - 2, bottom - 4, 2, 8);
    write(lengthText(length), right - wide / 2, bottom - 9, ink);
  }

  private local(e: { clientX: number; clientY: number }): Point {
    const box = this.parts.stage.getBoundingClientRect();
    return [e.clientX - box.left, e.clientY - box.top];
  }

  /** The point of the layout under the pointer, on a corner or edge when one is near. */
  private measured([x, y]: Point): Point {
    const world = toWorld(this.view, this.size, x, y);
    const frame = this.frame;
    if (frame) {
      const shown = new Set(this.looks.map((l) => l.index).filter((i) => !this.settings.hidden.has(i)));
      const [ox, oy] = frame.origin;
      const found = snap(frame, shown, world[0] - ox, world[1] - oy, 9 / this.view.s);
      if (found) return [Math.round(found[0] + ox), Math.round(found[1] + oy)];
    }
    return [Math.round(world[0]), Math.round(world[1])];
  }

  private say(point: Point) {
    const [x, y] = toWorld(this.view, this.size, ...point);
    const um = (v: number) => (v * this.info.metres_per_dbu * 1e6).toFixed(3);
    this.parts.readout.textContent = `x ${um(x)}  y ${um(y)} µm`;
  }

  private add(ruler: Ruler) {
    this.rulers.push(ruler);
    this.start = this.hover = null;
    this.events.rulers(this.rulers.length);
  }

  private listen() {
    const el = this.parts.over;
    const on = <K extends string>(type: K, handler: (e: never) => void, options?: AddEventListenerOptions) => {
      el.addEventListener(type, handler as EventListener, options);
      this.undo.push(() => el.removeEventListener(type, handler as EventListener, options));
    };
    on("pointerdown", (e: PointerEvent) => {
      if (e.button > 1) return;
      el.setPointerCapture?.(e.pointerId);
      const point = this.local(e);
      this.pointers.set(e.pointerId, point);
      if (this.pointers.size === 1) {
        this.drag = { from: point, view: this.view, moved: false, spent: false };
      } else if (this.pointers.size === 2) {
        const [a, b] = [...this.pointers.values()];
        this.pinch = { mid: [(a[0] + b[0]) / 2, (a[1] + b[1]) / 2], distance: Math.hypot(a[0] - b[0], a[1] - b[1]) || 1, view: this.view };
        // Two fingers move the window, whatever tool is chosen.
        if (this.drag) this.drag.spent = true;
        this.zoomBox = null;
      }
    });
    on("pointermove", (e: PointerEvent) => {
      const point = this.local(e);
      this.say(point);
      if (this.pointers.has(e.pointerId)) this.pointers.set(e.pointerId, point);
      if (this.pinch && this.pointers.size >= 2) {
        const [a, b] = [...this.pointers.values()];
        const mid: Point = [(a[0] + b[0]) / 2, (a[1] + b[1]) / 2];
        const { view, mid: from, distance } = this.pinch;
        const next = zoomAt(view, this.size, from[0], from[1], Math.hypot(a[0] - b[0], a[1] - b[1]) / distance);
        this.moveTo({ s: next.s, cx: next.cx - (mid[0] - from[0]) / next.s, cy: next.cy + (mid[1] - from[1]) / next.s }, true);
        return;
      }
      const drag = this.drag;
      if (this.settings.tool === "ruler" && !drag?.spent && (this.start || drag)) {
        if (drag && Math.hypot(point[0] - drag.from[0], point[1] - drag.from[1]) > 6) {
          drag.moved = true;
          this.start ??= this.measured(drag.from);
        }
        if (this.start) {
          this.hover = this.measured(point);
          this.redraw();
        }
        return;
      }
      if (!drag || drag.spent || !this.pointers.has(e.pointerId)) return;
      const [dx, dy] = [point[0] - drag.from[0], point[1] - drag.from[1]];
      if (Math.hypot(dx, dy) > 3) drag.moved = true;
      if (this.settings.tool === "box" && e.buttons !== 4) {
        this.zoomBox = [drag.from[0], drag.from[1], point[0], point[1]];
        this.redraw();
      } else if (drag.moved) {
        const { view } = drag;
        this.moveTo({ s: view.s, cx: view.cx - dx / view.s, cy: view.cy + dy / view.s }, true);
      }
    });
    const lift = (e: PointerEvent) => {
      if (!this.pointers.delete(e.pointerId)) return;
      const drag = this.drag;
      if (this.pointers.size === 1 && this.pinch) {
        // The finger that stays goes on panning from where it is.
        const [rest] = [...this.pointers.values()];
        this.pinch = null;
        this.drag = { from: rest, view: this.view, moved: true, spent: this.settings.tool !== "pan" };
        return;
      }
      if (this.pointers.size) return;
      this.pinch = this.drag = null;
      this.moving = false;
      if (e.type === "pointercancel" || !drag || drag.spent) {
        this.zoomBox = null;
      } else if (this.settings.tool === "ruler") {
        const point = this.measured(this.local(e));
        if (!this.start) {
          this.start = point;
          this.hover = point;
        } else if (point[0] !== this.start[0] || point[1] !== this.start[1]) {
          this.add([this.start, point]);
        }
      } else if (this.zoomBox) {
        const [x0, y0, x1, y1] = this.zoomBox;
        this.zoomBox = null;
        if (Math.abs(x1 - x0) > 8 && Math.abs(y1 - y0) > 8) {
          const [ax, ay] = toWorld(this.view, this.size, x0, y0);
          const [bx, by] = toWorld(this.view, this.size, x1, y1);
          this.moveTo(fitView([Math.min(ax, bx), Math.min(ay, by), Math.max(ax, bx), Math.max(ay, by)], this.size), false);
        }
      }
      this.redraw();
    };
    on("pointerup", lift);
    on("pointercancel", lift);
    on("dblclick", (e: MouseEvent) => {
      if (this.settings.tool !== "pan") return;
      const [x, y] = this.local(e);
      this.moveTo(zoomAt(this.view, this.size, x, y, 2), false);
    });
    on(
      "wheel",
      (e: WheelEvent) => {
        e.preventDefault();
        const step = e.deltaMode === 1 ? 16 : e.deltaMode === 2 ? 100 : 1;
        const delta = Math.max(-200, Math.min(200, e.deltaY * step));
        // A trackpad pinch comes as a wheel with Ctrl held, in small steps.
        const [x, y] = this.local(e);
        this.moveTo(zoomAt(this.view, this.size, x, y, Math.exp(-delta * (e.ctrlKey ? 0.01 : 0.002))), true);
      },
      { passive: false },
    );
    // Safari, and so the Mac app, reports a trackpad pinch as gestures of its own. A touch screen
    // does too, beside the pointers, which already do it.
    const pinching = (e: Event & { scale: number } & MouseEvent) => {
      e.preventDefault();
      if (e.type === "gesturestart") this.gesture = 1;
      else if (!this.pointers.size) {
        const [x, y] = this.local(e);
        this.moveTo(zoomAt(this.view, this.size, x, y, e.scale / this.gesture), true);
        this.gesture = e.scale;
      }
    };
    on("gesturestart", pinching);
    on("gesturechange", pinching);
    on("keydown", (e: KeyboardEvent) => {
      if (e.metaKey || e.ctrlKey || e.altKey) return;
      const { w, h } = this.size;
      const pan = (dx: number, dy: number) =>
        this.moveTo({ ...this.view, cx: this.view.cx + (dx * w) / 8 / this.view.s, cy: this.view.cy + (dy * h) / 8 / this.view.s }, false);
      if (e.key === "+" || e.key === "=") this.zoom(1.5);
      else if (e.key === "-") this.zoom(1 / 1.5);
      else if (e.key === "f" || e.key === "0") this.fit();
      else if (e.key === "ArrowLeft") pan(-1, 0);
      else if (e.key === "ArrowRight") pan(1, 0);
      else if (e.key === "ArrowUp") pan(0, 1);
      else if (e.key === "ArrowDown") pan(0, -1);
      else return;
      e.preventDefault();
    });
  }
}
