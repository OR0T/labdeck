import { FitAddon } from "@xterm/addon-fit";
import { Unicode11Addon } from "@xterm/addon-unicode11";
import { WebglAddon } from "@xterm/addon-webgl";
import { Terminal as Xterm } from "@xterm/xterm";
import "@xterm/xterm/css/xterm.css";
import "@fontsource/jetbrains-mono/400.css";
import "@fontsource/jetbrains-mono/700.css";
import { useEffect, useImperativeHandle, useLayoutEffect, useRef, useState, type Ref } from "react";
import { useLook } from "../files/look";
import { readPref, terminalFontSize } from "../prefs";
import { strings } from "../strings";
import { terminalColours, terminalFont, THEME_CHANGED } from "../theme";
import { api, idPath } from "../api";
import { useAway, useFront, useSeen } from "../shell/seen";
import { Arrived, watchHanded } from "./Arrived";
import { Links, type NamedFile } from "./links";
import { foldBlank } from "./fold";
import { bytes } from "./keys";
import { Concealer, Pictures, placements } from "./pictures";
import { termSocket, type TermMode, type TermSocket } from "./termSocket";
import { addTaker, settleKeyboard, typesUnasked } from "./keyboard";
import { wireTyping } from "./typing";
import "./terminal.css";

/** A press that moved this far before it was let go was a drag. */
const DRAG_PX = 4;
/** A finger has to move this many pixels up or down before it scrolls rather than taps. */
const TOUCH_SLOP = 8;
const COPIED_TRIES = 6;
const COPIED_EVERY_MS = 150;

/** What tmux copied just now; it is asked a few times, as tmux copies after the release reaches it. */
async function justCopied(): Promise<string> {
  for (let attempt = 0; attempt < COPIED_TRIES; attempt += 1) {
    await new Promise((done) => setTimeout(done, COPIED_EVERY_MS));
    const { text } = await api.get<{ text: string | null }>("/api/tmux/copied");
    if (text) return text;
  }
  throw new Error("nothing was copied");
}

const t = strings.terminal;
const RESIZE_WAIT_MS = 150;
const FONT_WAIT_MS = 1500;
/** Half a blink of the cursor, as the CSS has it (terminal.css). */
const CURSOR_BLINK_MS = 550;
/** A terminal unseen this long gives its GPU context back: a quick look elsewhere costs nothing. */
const UNSEEN_WAIT_MS = 5000;
/** A terminal in a window put away or on another desktop this long closes its connection, so a
 *  tmux client elsewhere has its size and panes back. `labdeck.terminal-away-ms` in the
 *  browser's storage sets another wait. */
const AWAY_WAIT_MS = 30_000;

/** What the keys below a terminal need from the screen they type into. */
export interface PaneHandle {
  send(text: string): void;
  /** Sends what the field on the terminal still holds. */
  flush(): void;
  applicationCursor(): boolean;
  focus(): void;
}

interface Props {
  pane: string;
  mode: TermMode;
  handle?: Ref<PaneHandle | null>;
  /** Whether the on-screen Ctrl button is armed, and what to do once it was used. */
  ctrl: () => boolean;
  ctrlUsed: () => void;
  onSize?: (size: { cols: number; rows: number } | null) => void;
  onClosed?: (closed: boolean) => void;
  /** Offered every key by its tmux name first; true when it was taken (tmux's prefix keys). */
  onKey?: (name: string) => boolean;
  keyArmed?: () => boolean;
  /** The screen is up and can take the keyboard. */
  onReady?: () => void;
  /** The keys go to this pane (the default); among tiles, to one of them only. */
  current?: boolean;
  /** The keyboard came to this screen. */
  onActive?: () => void;
  /** In tile mode: the space the whole window is fitted to. Given to one tile only. */
  fitTo?: () => HTMLElement | null;
  /** Claude Code runs here: blank rows it leaves at the bottom are not shown. */
  agent?: boolean;
  /** The size of one character cell, once known. */
  onCell?: (width: number, height: number) => void;
}

/** What this needs of the emulator's own drawing, which it offers no other way to reach. */
interface Drawing {
  _isPaused: boolean;
  _needsFullRefresh: boolean;
  _needsSelectionRefresh: boolean;
  _selectionState: { start: unknown; end: unknown; columnSelectMode: boolean };
  handleSelectionChanged(start: unknown, end: unknown, columnSelectMode: boolean): void;
  _handleIntersectionChange?(entry: { isIntersecting: boolean }): void;
}

/**
 * The emulator stops drawing while nothing shows it, except for the selection: it is told of one,
 * empty or not, as lines scroll away, and the DOM renderer then draws the whole screen again for
 * each. While it is paused the selection is only noted, and drawn with the rest when it is seen.
 * The answer draws it at once when its window says it is seen: the emulator would hear of it from
 * the browser only after a frame had shown the old screen.
 */
function selectionWaits(term: Xterm): () => void {
  const drawing = (term as unknown as { _core?: { _renderService?: Drawing } })._core?._renderService;
  if (!drawing?.handleSelectionChanged || !drawing._selectionState) return () => undefined;
  const draw = drawing.handleSelectionChanged.bind(drawing);
  drawing.handleSelectionChanged = (start, end, columnSelectMode) => {
    if (!drawing._isPaused) return draw(start, end, columnSelectMode);
    Object.assign(drawing._selectionState, { start, end, columnSelectMode });
    drawing._needsSelectionRefresh = true;
    drawing._needsFullRefresh = true;
  };
  return () => {
    if (drawing._isPaused) drawing._handleIntersectionChange?.({ isIntersecting: true });
  };
}

/** What this needs of the emulator's own colours, which it offers no other way to reach. */
interface Colours {
  colors: { foreground: { rgba: number }; background: { css: string; rgba: number }; contrastCache: { setColor(bg: number, fg: number, drawn: object): void } };
  onChangeColors(listener: () => void): unknown;
}

/**
 * Reversed text keeps the background's colour. Asked for a minimum contrast, the emulator's DOM
 * renderer takes such text for foreground on foreground and draws it a middling grey; the colour
 * it looks up for that pair is put there first, and again when the colours change.
 */
function keepReversed(term: Xterm) {
  const theme = (term as unknown as { _core?: { _themeService?: Colours } })._core?._themeService;
  if (!theme?.onChangeColors || !theme.colors.contrastCache) return;
  const put = () => {
    const { foreground, background } = theme.colors;
    // On glass the ground is clear, and the letters taken from it are not.
    const letters = { css: background.css.slice(0, 7), rgba: (background.rgba | 0xff) >>> 0 };
    theme.colors.contrastCache.setColor(foreground.rgba, foreground.rgba, letters);
  };
  put();
  theme.onChangeColors(put);
}

/** Renderer names that mean WebGL is drawn on the processor, or that hide what draws it. */
const SOFTWARE = /swiftshader|llvmpipe|softpipe|software|basic render|^webkit webgl$|^mozilla$/i;

/** What draws WebGL2 here, asked once: "gpu", "software" (on the processor, or nothing says), or none. */
let probed: "gpu" | "software" | null | undefined;
function webgl2(): "gpu" | "software" | null {
  if (probed !== undefined) return probed;
  try {
    // A browser that would draw on the processor gives no context that has to be fast.
    const fast = document.createElement("canvas").getContext("webgl2", { failIfMajorPerformanceCaveat: true });
    const gl = fast ?? document.createElement("canvas").getContext("webgl2");
    if (!gl) return (probed = null);
    const info = gl.getExtension("WEBGL_debug_renderer_info");
    const name = info ? String(gl.getParameter(info.UNMASKED_RENDERER_WEBGL)) : "";
    gl.getExtension("WEBGL_lose_context")?.loseContext();
    return (probed = fast && name && !SOFTWARE.test(name) ? "gpu" : "software");
  } catch {
    return (probed = null);
  }
}

/** The renderer asked for in the browser's storage: "dom", "webgl", or anything else for the default. */
function askedRenderer(): string {
  try {
    return (localStorage.getItem("labdeck.terminal-renderer") ?? "").replace(/^"(.*)"$/, "$1");
  } catch {
    return "";
  }
}

/** Whether the page is drawn as glass (theme.ts). */
const glass = () => document.documentElement.hasAttribute("data-glass");

/** What this needs of the drawing on the GPU, which the addon offers no way to reach. */
interface GpuRenderer {
  renderRows?(start: number, end: number): void;
  _rectangleRenderer?: { value?: Rectangles };
}
interface Rectangles {
  _updateRectangle?(vertices: { attributes: Float32Array }, offset: number, fg: number, bg: number, ...where: number[]): void;
}
/** In a cell's colours: which kind they are, none for the terminal's own, and that they are reversed. */
const COLOUR_KIND = 0x3000000;
const REVERSED = 0x4000000;

/**
 * Lets what is under the terminal through a canvas drawn on the GPU. The emulator mixes what it
 * draws for an opaque ground: on a clear one its faint letters came out too bright, lost on a
 * light ground, what was drawn before stayed until the browser had shown it, and faint or
 * slanted letters, whose cells it takes for ones with a colour, had the full ground behind them.
 */
function drawnClear(addon: WebglAddon, gl: WebGL2RenderingContext | null) {
  const renderer = (addon as unknown as { _renderer?: GpuRenderer })._renderer;
  if (!gl || !renderer?.renderRows) return;
  const mix = () => gl.blendFuncSeparate(gl.SRC_ALPHA, gl.ONE_MINUS_SRC_ALPHA, gl.ONE, gl.ONE_MINUS_SRC_ALPHA);
  const seen = new WeakSet<Rectangles>();
  const ownGroundClear = (rectangles: Rectangles | undefined) => {
    if (!rectangles?._updateRectangle || seen.has(rectangles)) return;
    seen.add(rectangles);
    const put = rectangles._updateRectangle.bind(rectangles);
    rectangles._updateRectangle = (vertices, offset, fg, bg, ...where) => {
      put(vertices, offset, fg, bg, ...where);
      // The last of a rectangle's eight numbers is how opaque it is.
      if (glass() && !(fg & REVERSED) && !(bg & COLOUR_KIND)) vertices.attributes[offset + 7] = 0;
    };
  };
  const draw = renderer.renderRows.bind(renderer);
  renderer.renderRows = (start, end) => {
    ownGroundClear(renderer._rectangleRenderer?.value);
    if (glass()) {
      mix();
      gl.clear(gl.COLOR_BUFFER_BIT);
    }
    draw(start, end);
  };
}

/**
 * Draws the terminal with WebGL where the browser has a GPU for it, which keeps a screen of many
 * colours and a fast scroll smooth; with the DOM renderer otherwise (WebGL on the processor is
 * slower than the DOM, and a browser that does not say what draws it is taken to draw on the
 * processor), and from the moment the GPU context is lost (a phone or an iPad under memory
 * pressure drops it), without stopping. `labdeck.terminal-renderer` in the browser's storage can
 * ask for `dom` or `webgl` whatever the GPU. The host says which one draws (`data-renderer`).
 */
function drawOnGpu(term: Xterm, host: HTMLElement, woken: () => void): { dispose(): void } {
  let addon: WebglAddon | null = null;
  const dom = () => {
    addon?.dispose();
    addon = null;
    host.dataset.renderer = "dom";
  };
  /** The canvases the addon made, whose context is its own. */
  let canvases: HTMLCanvasElement[] = [];
  // A pane that goes gives its context back at once: browsers keep only so many.
  const release = () => {
    if (!addon) return;
    for (const canvas of canvases) (canvas.getContext("webgl2") as WebGL2RenderingContext | null)?.getExtension("WEBGL_lose_context")?.loseContext();
    canvases = [];
    dom();
  };
  host.dataset.renderer = "dom";
  const asked = askedRenderer();
  const drawn = asked === "dom" ? null : webgl2();
  if (!drawn || (drawn === "software" && asked !== "webgl")) return { dispose: dom };
  /** The GPU took a context back, or gave none: it is not asked again. */
  let refused = false;
  const take = () => {
    try {
      const gpu = new WebglAddon();
      gpu.onContextLoss(() => {
        refused = true;
        dom();
      });
      const before = new Set(term.element?.querySelectorAll("canvas"));
      term.loadAddon(gpu);
      canvases = [...(term.element?.querySelectorAll("canvas") ?? [])].filter((canvas) => !before.has(canvas));
      for (const canvas of canvases) drawnClear(gpu, canvas.getContext("webgl2") as WebGL2RenderingContext | null);
      addon = gpu;
      host.dataset.renderer = "webgl";
    } catch {
      refused = true;
      dom();
    }
  };
  take();
  // A terminal that nothing shows (its window put away, on another desktop or under another, or
  // the tab hidden) gives its context and canvases back after a while, and takes them again when
  // it is seen. The emulator goes on taking in the output, and does not draw while unseen.
  let inView = true;
  let timer: ReturnType<typeof setTimeout> | undefined;
  const look = () => {
    clearTimeout(timer);
    timer = undefined;
    if (inView && !document.hidden) {
      if (!addon && !refused) {
        take();
        woken();
      }
    } else if (addon) timer = setTimeout(release, UNSEEN_WAIT_MS);
  };
  const watch =
    typeof IntersectionObserver === "undefined"
      ? null
      : new IntersectionObserver((entries) => {
          inView = entries[entries.length - 1].isIntersecting;
          look();
        });
  watch?.observe(host);
  document.addEventListener("visibilitychange", look);
  return {
    dispose() {
      clearTimeout(timer);
      watch?.disconnect();
      document.removeEventListener("visibilitychange", look);
      release();
    },
  };
}

/** Opens an address beside labdeck, as a link of a page would. */
function openAddress(address: string) {
  if (!/^https?:\/\//i.test(address)) return;
  const link = document.createElement("a");
  Object.assign(link, { href: address, target: "_blank", rel: "noopener noreferrer" });
  link.click();
}

/** One tmux pane's screen, live, with the keyboard when it is clicked. */
export function PaneScreen(props: Props) {
  const { pane, mode } = props;
  const host = useRef<HTMLDivElement>(null);
  const handle = useRef<PaneHandle | null>(null);
  const now = useRef(props);
  now.current = props;
  const [lookAt, looking] = useLook();
  const [arrived, setArrived] = useState<NamedFile | null>(null);
  const leads = Boolean(props.fitTo);
  const current = useRef<((on: boolean) => void) | null>(null);
  const isCurrent = props.current ?? true;
  const isFront = useFront();
  const front = useRef(isFront);
  front.current = isFront;
  useEffect(() => {
    if (!typesUnasked()) current.current?.(isCurrent);
    settleKeyboard();
  }, [isCurrent, isFront]);
  const seen = useSeen();
  const drawNow = useRef<() => void>(() => undefined);
  useLayoutEffect(() => {
    if (seen) drawNow.current();
  }, [seen]);
  const socket = useRef<TermSocket | null>(null);
  const away = useAway();
  useEffect(() => {
    if (!away) return socket.current?.resume();
    const later = setTimeout(() => socket.current?.pause(), readPref("terminal-away-ms", AWAY_WAIT_MS));
    return () => clearTimeout(later);
  }, [away, pane, mode, leads]);
  useImperativeHandle(props.handle, () => ({
    send: (text) => handle.current?.send(text),
    flush: () => handle.current?.flush(),
    applicationCursor: () => handle.current?.applicationCursor() ?? false,
    focus: () => handle.current?.focus(),
  }));

  useEffect(() => {
    let cancelled = false;
    let teardown = () => {};
    const fontSize = terminalFontSize();
    // The cell width is measured once, when the terminal opens, so the font must be there first,
    // bold too: WebGL draws each glyph once and keeps it.
    const faces = [`${fontSize}px "JetBrains Mono"`, `bold ${fontSize}px "JetBrains Mono"`];
    const fonts = document.fonts
      ? Promise.race([Promise.all(faces.map((face) => document.fonts.load(face))), new Promise((done) => setTimeout(done, FONT_WAIT_MS))])
      : Promise.resolve();
    fonts.catch(() => {}).then(() => {
      if (!cancelled) teardown = start(host.current!, fontSize);
    });
    return () => {
      cancelled = true;
      teardown();
    };
  }, [pane, mode, leads]);

  function start(element: HTMLDivElement, fontSize: number): () => void {
    const style = getComputedStyle(document.documentElement);
    const term = new Xterm({
      fontFamily: style.getPropertyValue("--font-term").trim(),
      fontSize,
      scrollback: 2000,
      cursorBlink: false,
      allowProposedApi: true,
      // Also the width of the scrollbar, which the fit calculation leaves free.
      overviewRuler: { width: 6 },
      theme: terminalColours(),
      allowTransparency: glass(),
      // A program colours the ground under its text for a light or a dark terminal of its own
      // choice, and the text would be lost on it in the other: it is then drawn lighter or darker.
      minimumContrastRatio: 4.5,
    });
    const fit = new FitAddon();
    term.loadAddon(fit);
    term.loadAddon(new Unicode11Addon());
    term.unicode.activeVersion = "11";
    term.open(element);
    const askFiles = (names: string[]) => api.post<NamedFile[]>(`/api/panes/${idPath(pane)}/files`, { names });
    term.registerLinkProvider(new Links(term, askFiles, { file: lookAt, address: openAddress }));
    // An address a program marks itself is opened as the others are.
    term.options.linkHandler = { activate: (_event, address) => openAddress(address) };
    const handed = watchHanded(term, askFiles, setArrived);
    drawNow.current = selectionWaits(term);
    keepReversed(term);
    // Drawn with WebGL again, its cursor blinks again.
    let isOn = now.current.current ?? true;
    const gpu = drawOnGpu(term, element, () => current.current?.(isOn));
    // A face that comes after the first glyphs were drawn: WebGL keeps glyphs drawn in a stand-in
    // face until it is told to draw them again. The DOM lays its text out again by itself.
    // Only the terminal's own faces count (a PDF brings many of its own), once a frame at most.
    let atlasClears = 0;
    let clearing = 0;
    const fontsCame = (event: Event) => {
      const faces = (event as FontFaceSetLoadEvent).fontfaces ?? [];
      if (element.dataset.renderer !== "webgl" || clearing || !faces.some((face) => face.family.replace(/"/g, "") === "JetBrains Mono")) return;
      clearing = requestAnimationFrame(() => {
        clearing = 0;
        atlasClears++;
        term.clearTextureAtlas();
      });
    };
    document.fonts?.addEventListener("loadingdone", fontsCame);
    // What the screen shows, whichever renderer draws it: read by the end-to-end tests.
    const viewed = element as HTMLElement & { labdeckView?: () => unknown };
    viewed.labdeckView = () => {
      const buffer = term.buffer.active;
      const rows = Array.from({ length: term.rows }, (_, y) => buffer.getLine(buffer.viewportY + y)?.translateToString(true) ?? "");
      return { rows, fontSize: term.options.fontSize ?? 0, selection: term.getSelection(), cursor: term.options.cursorInactiveStyle, atlasClears };
    };
    // Typing on the terminal goes to a field of our own, placed at the cursor so a syllable
    // being composed shows where it will land. The emulator's hidden field splits Hangul
    // into jamo on iPad, so it is never given the keyboard.
    if (term.textarea) term.textarea.disabled = true;
    const capture = document.createElement("textarea");
    capture.className = "term-capture";
    capture.rows = 1;
    capture.setAttribute("aria-label", t.capture);
    for (const [name, value] of [["autocapitalize", "off"], ["autocorrect", "off"], ["autocomplete", "off"], ["spellcheck", "false"]]) capture.setAttribute(name, value);
    term.element!.append(capture);
    /** What is typed goes to the prompt, so the prompt is shown: back from wherever the wheel went. */
    const say = (text: string) => {
      fold.end();
      link.send(bytes(text));
    };
    const typing = wireTyping(capture, {
      direct: () => true,
      send: say,
      ctrl: () => now.current.ctrl(),
      ctrlUsed: () => now.current.ctrlUsed(),
      applicationCursor: () => term.modes.applicationCursorKeysMode,
      bracketedPaste: () => term.modes.bracketedPasteMode,
      key: (name) => now.current.onKey?.(name) ?? false,
      armed: () => now.current.keyArmed?.() ?? false,
    });
    const place = () => {
      const screen = term.element!.querySelector<HTMLElement>(".xterm-screen");
      if (!screen || !term.cols || !term.rows) return;
      const cursor = term.buffer.active;
      capture.style.left = `${screen.offsetLeft + (cursor.cursorX * screen.clientWidth) / term.cols}px`;
      capture.style.top = `${screen.offsetTop + ((cursor.cursorY + fold.shift()) * screen.clientHeight) / term.rows}px`;
      capture.style.height = `${screen.clientHeight / term.rows}px`;
    };
    const moved = term.onCursorMove(place);
    const fold = foldBlank(term, () => now.current.agent ?? false, place);
    const filled = () => capture.classList.toggle("filled", capture.value !== "");
    // The cursor is solid and blinks in the pane the keys go to, and is an outline elsewhere.
    // The emulator itself never has the keyboard, so it draws its "inactive" cursor always, and
    // its own blinking, which needs the keyboard, never starts. The DOM renderer's cursor blinks
    // by CSS (terminal.css); WebGL draws the cursor itself, so it is blinked here.
    const still = matchMedia("(prefers-reduced-motion: reduce)");
    let blink: ReturnType<typeof setInterval> | undefined;
    let lit = true;
    const stopBlink = () => {
      clearInterval(blink);
      blink = undefined;
    };
    const mark = (on: boolean) => {
      isOn = on;
      stopBlink();
      lit = true;
      term.options.cursorInactiveStyle = on ? "block" : "outline";
      element.classList.toggle("current", on);
      if (!on || still.matches || element.dataset.renderer !== "webgl") return;
      blink = setInterval(() => {
        // Back to the DOM (the GPU was taken back): CSS blinks it from now on.
        if (element.dataset.renderer !== "webgl") {
          stopBlink();
          term.options.cursorInactiveStyle = "block";
          return;
        }
        lit = !lit;
        term.options.cursorInactiveStyle = lit ? "block" : "none";
      }, CURSOR_BLINK_MS);
    };
    // A cursor that moves is shown at once, as a terminal shows it.
    const relit = term.onCursorMove(() => {
      if (blink && !lit) {
        lit = true;
        term.options.cursorInactiveStyle = "block";
      }
    });
    mark(isOn);
    current.current = mark;
    const onFocus = () => now.current.onActive?.();
    // A click, not a drag: selecting text or scrolling does not ask for the keyboard.
    const toCapture = () => {
      place();
      capture.focus({ preventScroll: true });
    };
    capture.addEventListener("input", filled);
    capture.addEventListener("compositionend", filled);
    capture.addEventListener("focus", onFocus);
    element.addEventListener("click", toCapture);
    const dropTaker = addTaker({
      field: capture,
      wanted: () => front.current && (now.current.current ?? true),
      take: toCapture,
      lead: (on) => on !== isOn && mark(on),
    });
    now.current.onClosed?.(false);
    now.current.onSize?.(null);

    const cell = () => {
      const screen = term.element?.querySelector<HTMLElement>(".xterm-screen");
      return screen && screen.clientWidth && term.cols && term.rows ? { w: screen.clientWidth / term.cols, h: screen.clientHeight / term.rows } : null;
    };
    // A tile that leads sizes the whole window to the space all the tiles share.
    const windowSize = () => {
      const space = now.current.fitTo?.();
      const each = cell();
      if (!space || !each) return null;
      return { cols: Math.floor(space.clientWidth / each.w), rows: Math.floor(space.clientHeight / each.h) };
    };
    let lastFit: { layout: string; size: { cols: number; rows: number } } | undefined;
    const wanted = () => {
      if (mode !== "fit") return mode === "tile" ? windowSize() : null;
      const { clientWidth, clientHeight } = element;
      if (!clientWidth || !clientHeight) return null;
      const size = fit.proposeDimensions();
      if (!size || !Number.isFinite(size.cols) || !Number.isFinite(size.rows)) return null;
      // xterm divides a rounded canvas width by the current number of columns.
      // Another device's grid can move a column across the rounding boundary
      // while this window is hidden. Keep our own fit for that one-column drift.
      const layout = [clientWidth, clientHeight, window.devicePixelRatio, element.dataset.renderer, term.options.fontFamily, term.options.fontSize].join("/");
      if (lastFit?.layout === layout && lastFit.size.rows === size.rows && Math.abs(lastFit.size.cols - size.cols) <= 1) return lastFit.size;
      lastFit = { layout, size };
      return size;
    };
    const tellCell = () => {
      const each = cell();
      if (each) now.current.onCell?.(each.w, each.h);
    };

    // Pictures lie over the cells of their placeholders, drawn again after the emulator draws.
    const layer = document.createElement("div");
    layer.className = "term-pictures";
    term.element!.append(layer);
    // A frame over a picture the page does not have comes a moment later, so it is drawn again then.
    const pictures = new Pictures(
      layer,
      () => picturesLater(),
      () => link.redraw(),
    );
    let picturesFrame = 0;
    const drawPictures = () => {
      picturesFrame = 0;
      const screen = term.element?.querySelector<HTMLElement>(".xterm-screen");
      const each = cell();
      if (!screen || !each) return;
      layer.style.left = `${screen.offsetLeft}px`;
      layer.style.top = `${screen.offsetTop}px`;
      layer.style.width = `${screen.clientWidth}px`;
      layer.style.height = `${screen.clientHeight}px`;
      pictures.draw(placements(term), each);
    };
    const picturesLater = () => {
      if (!picturesFrame && pictures.wanted()) picturesFrame = requestAnimationFrame(drawPictures);
    };
    const rendered = term.onRender(picturesLater);
    let concealer = new Concealer();

    // Output is gathered and written once per frame, so a burst costs one layout.
    let waiting: Uint8Array[] = [];
    let frame = 0;
    const flush = () => {
      frame = 0;
      if (waiting.length === 0) return;
      const total = waiting.reduce((sum, part) => sum + part.length, 0);
      const all = new Uint8Array(total);
      let at = 0;
      for (const part of waiting) {
        all.set(part, at);
        at += part.length;
      }
      waiting = [];
      term.write(all);
    };

    const link = termSocket(pane, mode, wanted, {
      onReset(cols, rows) {
        waiting = [];
        concealer = new Concealer();
        if (term.cols !== cols || term.rows !== rows) term.resize(cols, rows);
        term.reset();
        fold.reset();
        handed.reset();
        // The emulator draws a cursor only once its own field has had the keyboard, which
        // never happens here. Leaving the alternate screen, a no-op on the normal one, is
        // the other thing that starts it.
        term.write("\x1b[?1047l");
        now.current.onSize?.({ cols, rows });
        tellCell();
      },
      onData(data) {
        waiting.push(concealer.feed(data));
        if (concealer.seen) pictures.saw();
        // A hidden tab gets no animation frames; write at once so nothing piles up.
        if (document.hidden) flush();
        else if (!frame) frame = requestAnimationFrame(flush);
      },
      onPicture(picture) {
        pictures.add(picture);
        picturesLater();
      },
      onPicturePlace(id, cols, rows) {
        pictures.place(id, cols, rows);
        picturesLater();
      },
      onPictureGone(id) {
        pictures.remove(id);
        picturesLater();
      },
      onPictures(ids) {
        pictures.keep(ids);
        picturesLater();
      },
      onClosed: () => now.current.onClosed?.(true),
      onConnection(up) {
        if (!up) return;
        // A new connection sends every picture's bytes again, and is asked for with the size of now.
        pictures.clear();
        sent = "";
      },
    });
    socket.current = link;
    handle.current = {
      send: say,
      flush: () => typing.flush(),
      applicationCursor: () => term.modes.applicationCursorKeysMode,
      focus: toCapture,
    };
    now.current.onReady?.();

    const recolour = () => {
      term.options.allowTransparency = glass();
      term.options.theme = terminalColours();
      // Another design brings another face; the same face is left alone, as setting it measures again.
      if (term.options.fontFamily !== terminalFont()) term.options.fontFamily = terminalFont();
    };
    window.addEventListener(THEME_CHANGED, recolour);

    // The wheel moves through what scrolled away by as many lines as it was turned. The
    // emulator's own reckoning moves a line or two for a whole turn on a dense screen. A
    // program that reads the mouse, or has the whole screen, keeps getting the wheel itself.
    let turned = 0;
    const onWheel = (wheel: WheelEvent) => {
      if (term.buffer.active.type !== "normal" || term.modes.mouseTrackingMode !== "none" || wheel.ctrlKey || wheel.deltaY === 0) return;
      const line = cell()?.h ?? fontSize;
      turned += wheel.deltaMode === WheelEvent.DOM_DELTA_PIXEL ? wheel.deltaY / line : wheel.deltaMode === WheelEvent.DOM_DELTA_LINE ? wheel.deltaY : wheel.deltaY * term.rows;
      const lines = Math.trunc(turned);
      turned -= lines;
      if (lines !== 0) term.scrollLines(lines);
      fold.looked();
      wheel.preventDefault();
      wheel.stopPropagation();
    };
    // Before the emulator's own listeners, which are further in.
    element.addEventListener("wheel", onWheel, { capture: true, passive: false });

    // A finger drawn up or down is a wheel turned as far, so it goes where the wheel goes: back
    // through what scrolled away, or to a program that reads the mouse. Let go while moving,
    // it rolls on and slows, as a list does on a phone. Sideways is left to the page (the
    // terminal kept at its size scrolls sideways), and a tap stays a tap.
    let finger: { id: number; x: number; y: number; moved: boolean; at: number; speed: number } | null = null;
    let rolling = 0;
    /** Where the finger was last: a program that reads the mouse is told where the wheel turned. */
    let fingerAt = { x: 0, y: 0 };
    const turn = (by: number) => {
      const screen = element.querySelector(".xterm-screen");
      screen?.dispatchEvent(new WheelEvent("wheel", { deltaY: by, deltaMode: WheelEvent.DOM_DELTA_PIXEL, clientX: fingerAt.x, clientY: fingerAt.y, bubbles: true, cancelable: true }));
    };
    const onTouchStart = (touch: TouchEvent) => {
      cancelAnimationFrame(rolling);
      const one = touch.touches.length === 1 ? touch.touches[0] : null;
      finger = one ? { id: one.identifier, x: one.clientX, y: one.clientY, moved: false, at: touch.timeStamp, speed: 0 } : null;
    };
    const onTouchMove = (touch: TouchEvent) => {
      const one = finger && Array.from(touch.touches).find((t) => t.identifier === finger!.id);
      if (!finger || !one || touch.touches.length !== 1) return;
      const dx = one.clientX - finger.x;
      const dy = one.clientY - finger.y;
      if (!finger.moved) {
        if (Math.abs(dy) < TOUCH_SLOP || Math.abs(dy) < Math.abs(dx)) return;
        finger.moved = true;
      }
      touch.preventDefault();
      const gap = Math.max(1, touch.timeStamp - finger.at);
      finger.speed = 0.8 * (-dy / gap) + 0.2 * finger.speed;
      finger.x = one.clientX;
      finger.y = one.clientY;
      finger.at = touch.timeStamp;
      fingerAt = { x: one.clientX, y: one.clientY };
      turn(-dy);
    };
    const onTouchEnd = () => {
      const done = finger;
      finger = null;
      if (!done?.moved || Math.abs(done.speed) < 0.1) return;
      let speed = done.speed;
      let last = performance.now();
      const roll = (now: number) => {
        const gap = now - last;
        last = now;
        speed *= Math.pow(0.95, gap / 16);
        if (Math.abs(speed) < 0.05) return;
        turn(speed * gap);
        rolling = requestAnimationFrame(roll);
      };
      rolling = requestAnimationFrame(roll);
    };
    element.addEventListener("touchstart", onTouchStart, { passive: true });
    element.addEventListener("touchmove", onTouchMove, { passive: false });
    element.addEventListener("touchend", onTouchEnd, { passive: true });
    element.addEventListener("touchcancel", onTouchEnd, { passive: true });

    // A program that reads the mouse gets the drag, and tmux copies what it went over into a
    // buffer of its own, where the device's paste does not look. The clipboard is written
    // while the release is still the user's doing, with the text that tmux then tells.
    let pressedAt: { x: number; y: number } | null = null;
    const onDown = (down: PointerEvent) => {
      pressedAt = term.modes.mouseTrackingMode === "none" ? null : { x: down.clientX, y: down.clientY };
    };
    const onUp = (up: PointerEvent) => {
      const from = pressedAt;
      pressedAt = null;
      const dragged = from && Math.hypot(up.clientX - from.x, up.clientY - from.y) > DRAG_PX;
      if (!dragged && up.detail < 2) return;
      if (!from || !navigator.clipboard?.write || typeof ClipboardItem === "undefined") return;
      const text = justCopied().then((copied) => new Blob([copied], { type: "text/plain" }));
      navigator.clipboard.write([new ClipboardItem({ "text/plain": text })]).catch(() => undefined);
    };
    // The scrollbar moves the view too.
    const onHeld = (held: PointerEvent) => {
      if (held.buttons !== 0) fold.looked();
    };
    element.addEventListener("pointermove", onHeld);
    element.addEventListener("pointerdown", onDown, { capture: true });
    element.addEventListener("pointerup", onUp, { capture: true });

    const typed = term.onData((text) => link.send(bytes(text)));
    const binary = term.onBinary((text) => link.send(Uint8Array.from(text, (ch) => ch.charCodeAt(0))));

    let timer: ReturnType<typeof setTimeout> | null = null;
    let sent = "";
    const refit = ([entry]: ResizeObserverEntry[]) => {
      if (timer) clearTimeout(timer);
      // A quick hide and restore can both fall inside the debounce interval.
      if (mode === "fit" && (!entry.contentRect.width || !entry.contentRect.height)) {
        sent = "";
        return;
      }
      timer = setTimeout(() => {
        const next = wanted();
        if (!next || !Number.isFinite(next.cols)) {
          // Not laid out. Another device may size the pane meanwhile, so what was sent no longer holds.
          sent = "";
          return;
        }
        if (`${next.cols}x${next.rows}` === sent) return;
        if (next.cols === term.cols && next.rows === term.rows) return;
        sent = `${next.cols}x${next.rows}`;
        link.resize(next.cols, next.rows);
      }, RESIZE_WAIT_MS);
    };
    const observer = new ResizeObserver(refit);
    if (mode === "fit") observer.observe(element);
    const space = mode === "tile" ? now.current.fitTo?.() : null;
    if (space) observer.observe(space);

    return () => {
      observer.disconnect();
      window.removeEventListener(THEME_CHANGED, recolour);
      if (timer) clearTimeout(timer);
      if (frame) cancelAnimationFrame(frame);
      if (picturesFrame) cancelAnimationFrame(picturesFrame);
      pictures.clear();
      rendered.dispose();
      stopBlink();
      relit.dispose();
      document.fonts?.removeEventListener("loadingdone", fontsCame);
      cancelAnimationFrame(clearing);
      delete viewed.labdeckView;
      gpu.dispose();
      typed.dispose();
      binary.dispose();
      moved.dispose();
      fold.dispose();
      handed.dispose();
      setArrived(null);
      element.removeEventListener("click", toCapture);
      element.removeEventListener("wheel", onWheel, { capture: true });
      cancelAnimationFrame(rolling);
      element.removeEventListener("touchstart", onTouchStart);
      element.removeEventListener("touchmove", onTouchMove);
      element.removeEventListener("touchend", onTouchEnd);
      element.removeEventListener("touchcancel", onTouchEnd);
      dropTaker();
      typing.dispose();
      handle.current = null;
      current.current = null;
      drawNow.current = () => undefined;
      socket.current = null;
      link.close();
      element.removeEventListener("pointermove", onHeld);
      element.removeEventListener("pointerdown", onDown, { capture: true });
      element.removeEventListener("pointerup", onUp, { capture: true });
      term.dispose();
    };
  }

  return (
    <>
      <div className="term-host" ref={host} />
      {arrived && (
        <Arrived
          file={arrived}
          watched={seen && !away}
          onOpen={() => {
            lookAt(arrived.path);
            setArrived(null);
          }}
          onClose={() => setArrived(null)}
        />
      )}
      {looking}
    </>
  );
}
