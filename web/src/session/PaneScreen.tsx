import { FitAddon } from "@xterm/addon-fit";
import { Unicode11Addon } from "@xterm/addon-unicode11";
import { Terminal as Xterm } from "@xterm/xterm";
import "@xterm/xterm/css/xterm.css";
import "@fontsource/jetbrains-mono/400.css";
import "@fontsource/jetbrains-mono/700.css";
import { useEffect, useImperativeHandle, useRef, type Ref } from "react";
import { terminalFontSize } from "../prefs";
import { strings } from "../strings";
import { terminalColours, terminalFont, THEME_CHANGED } from "../theme";
import { api } from "../api";
import { bytes } from "./keys";
import { termSocket, type TermMode } from "./termSocket";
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
  /** The size of one character cell, once known. */
  onCell?: (width: number, height: number) => void;
}

/** One tmux pane's screen, live, with the keyboard when it is clicked. */
export function PaneScreen(props: Props) {
  const { pane, mode } = props;
  const host = useRef<HTMLDivElement>(null);
  const handle = useRef<PaneHandle | null>(null);
  const now = useRef(props);
  now.current = props;
  const leads = Boolean(props.fitTo);
  const current = useRef<((on: boolean) => void) | null>(null);
  const isCurrent = props.current ?? true;
  useEffect(() => current.current?.(isCurrent), [isCurrent]);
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
    // The cell width is measured once, when the terminal opens, so the font must be there first.
    const fonts = document.fonts
      ? Promise.race([document.fonts.load(`${fontSize}px "JetBrains Mono"`), new Promise((done) => setTimeout(done, FONT_WAIT_MS))])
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
      scrollback: 5000,
      cursorBlink: false,
      allowProposedApi: true,
      // Also the width of the scrollbar, which the fit calculation leaves free.
      overviewRuler: { width: 6 },
      theme: terminalColours(),
    });
    const fit = new FitAddon();
    term.loadAddon(fit);
    term.loadAddon(new Unicode11Addon());
    term.unicode.activeVersion = "11";
    term.open(element);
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
      term.scrollToBottom();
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
      capture.style.top = `${screen.offsetTop + (cursor.cursorY * screen.clientHeight) / term.rows}px`;
      capture.style.height = `${screen.clientHeight / term.rows}px`;
    };
    const moved = term.onCursorMove(place);
    const filled = () => capture.classList.toggle("filled", capture.value !== "");
    // The cursor is solid and blinks in the pane the keys go to, and is an outline elsewhere.
    // The emulator itself never has the keyboard, so it draws its "inactive" cursor always.
    const mark = (on: boolean) => {
      term.options.cursorInactiveStyle = on ? "block" : "outline";
      element.classList.toggle("current", on);
    };
    mark(now.current.current ?? true);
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
    // With a mouse there is a keyboard: typing works without a click first.
    if (mode !== "tile" && matchMedia("(pointer: fine)").matches && !document.activeElement?.matches("input, textarea")) toCapture();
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
    const wanted = () => (mode === "fit" ? (fit.proposeDimensions() ?? null) : mode === "tile" ? windowSize() : null);
    const tellCell = () => {
      const each = cell();
      if (each) now.current.onCell?.(each.w, each.h);
    };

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
        if (term.cols !== cols || term.rows !== rows) term.resize(cols, rows);
        term.reset();
        // The emulator draws a cursor only once its own field has had the keyboard, which
        // never happens here. Leaving the alternate screen, a no-op on the normal one, is
        // the other thing that starts it.
        term.write("\x1b[?1047l");
        now.current.onSize?.({ cols, rows });
        tellCell();
      },
      onData(data) {
        waiting.push(data);
        // A hidden tab gets no animation frames; write at once so nothing piles up.
        if (document.hidden) flush();
        else if (!frame) frame = requestAnimationFrame(flush);
      },
      onClosed: () => now.current.onClosed?.(true),
      onConnection() {},
    });
    handle.current = {
      send: say,
      flush: () => typing.flush(),
      applicationCursor: () => term.modes.applicationCursorKeysMode,
      focus: toCapture,
    };
    now.current.onReady?.();

    const recolour = () => {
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
    element.addEventListener("pointerdown", onDown, { capture: true });
    element.addEventListener("pointerup", onUp, { capture: true });

    const typed = term.onData((text) => link.send(bytes(text)));
    const binary = term.onBinary((text) => link.send(Uint8Array.from(text, (ch) => ch.charCodeAt(0))));

    let timer: ReturnType<typeof setTimeout> | null = null;
    let sent = "";
    const refit = () => {
      if (timer) clearTimeout(timer);
      timer = setTimeout(() => {
        const next = wanted();
        if (!next || !Number.isFinite(next.cols) || `${next.cols}x${next.rows}` === sent) return;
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
      typed.dispose();
      binary.dispose();
      moved.dispose();
      element.removeEventListener("click", toCapture);
      element.removeEventListener("wheel", onWheel, { capture: true });
      cancelAnimationFrame(rolling);
      element.removeEventListener("touchstart", onTouchStart);
      element.removeEventListener("touchmove", onTouchMove);
      element.removeEventListener("touchend", onTouchEnd);
      element.removeEventListener("touchcancel", onTouchEnd);
      typing.dispose();
      handle.current = null;
      current.current = null;
      link.close();
      element.removeEventListener("pointerdown", onDown, { capture: true });
      element.removeEventListener("pointerup", onUp, { capture: true });
      term.dispose();
    };
  }

  return <div className="term-host" ref={host} />;
}
