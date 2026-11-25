import { FitAddon } from "@xterm/addon-fit";
import { Unicode11Addon } from "@xterm/addon-unicode11";
import { Terminal as Xterm } from "@xterm/xterm";
import "@xterm/xterm/css/xterm.css";
import "@fontsource/jetbrains-mono/400.css";
import "@fontsource/jetbrains-mono/700.css";
import { useEffect, useRef, useState } from "react";
import { terminalFontSize } from "../prefs";
import { strings } from "../strings";
import { terminalColours, THEME_CHANGED } from "../theme";
import { KeyRow } from "./KeyRow";
import { arrowSequence, bytes, type Arrow } from "./keys";
import { SavedCommands } from "./SavedCommands";
import { termSocket, type TermMode, type TermSocket } from "./termSocket";
import { wireTyping, type Typing, type TypingHost } from "./typing";
import "./terminal.css";

const t = strings.terminal;
const RESIZE_WAIT_MS = 150;
const FONT_WAIT_MS = 1500;

/** One tmux pane, live. `mode` pins the size mode; without it the user can switch. */
export default function Terminal({ pane, mode: pinned }: { pane: string; mode?: TermMode }) {
  const host = useRef<HTMLDivElement>(null);
  const socket = useRef<TermSocket | null>(null);
  const xterm = useRef<Xterm | null>(null);
  const [chosen, setChosen] = useState<TermMode>("fit");
  const mode = pinned ?? chosen;
  const [size, setSize] = useState<{ cols: number; rows: number } | null>(null);
  const [closed, setClosed] = useState(false);
  const [ctrl, setCtrl] = useState(false);
  const [saving, setSaving] = useState(false);
  // Pagers, editors and menus want one key at a time, which a line sent with Enter cannot give.
  const [direct, setDirect] = useState(false);
  const line = useRef<HTMLInputElement>(null);
  // The two places that take typing: the line below, and the terminal itself.
  const typings = useRef<Typing[]>([]);
  const now = useRef({ ctrl, direct });
  now.current = { ctrl, direct };

  const send = (text: string) => socket.current?.send(bytes(text));
  const typingHost = (isDirect: () => boolean): TypingHost => ({
    direct: isDirect,
    send,
    ctrl: () => now.current.ctrl,
    ctrlUsed: () => setCtrl(false),
    applicationCursor: () => xterm.current?.modes.applicationCursorKeysMode ?? false,
    bracketedPaste: () => xterm.current?.modes.bracketedPasteMode ?? false,
  });

  useEffect(() => {
    const typing = wireTyping(line.current!, typingHost(() => now.current.direct));
    typings.current.push(typing);
    return () => {
      typing.dispose();
      typings.current = typings.current.filter((other) => other !== typing);
    };
  }, []);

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
  }, [pane, mode]);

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
    xterm.current = term;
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
    const typing = wireTyping(capture, typingHost(() => true));
    typings.current.push(typing);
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
    const active = (on: boolean) => () => (term.options.cursorInactiveStyle = on ? "block" : "outline");
    const onFocus = active(true);
    const onBlur = active(false);
    // A click, not a drag: selecting text or scrolling does not ask for the keyboard.
    const toCapture = () => {
      place();
      capture.focus({ preventScroll: true });
    };
    capture.addEventListener("input", filled);
    capture.addEventListener("compositionend", filled);
    capture.addEventListener("focus", onFocus);
    capture.addEventListener("blur", onBlur);
    element.addEventListener("click", toCapture);
    // With a mouse there is a keyboard: typing works without a click first.
    if (matchMedia("(pointer: fine)").matches && !document.activeElement?.matches("input, textarea")) toCapture();
    setClosed(false);
    setSize(null);

    const wanted = () => (mode === "fit" ? (fit.proposeDimensions() ?? null) : null);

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
        setSize({ cols, rows });
      },
      onData(data) {
        waiting.push(data);
        // A hidden tab gets no animation frames; write at once so nothing piles up.
        if (document.hidden) flush();
        else if (!frame) frame = requestAnimationFrame(flush);
      },
      onClosed: () => setClosed(true),
      onConnection() {},
    });
    socket.current = link;

    const recolour = () => (term.options.theme = terminalColours());
    window.addEventListener(THEME_CHANGED, recolour);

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

    return () => {
      observer.disconnect();
      window.removeEventListener(THEME_CHANGED, recolour);
      if (timer) clearTimeout(timer);
      if (frame) cancelAnimationFrame(frame);
      typed.dispose();
      binary.dispose();
      moved.dispose();
      element.removeEventListener("click", toCapture);
      typing.dispose();
      typings.current = typings.current.filter((other) => other !== typing);
      link.close();
      term.dispose();
      socket.current = null;
      xterm.current = null;
    };
  }

  /** A key from a button: what a field still holds goes first. */
  const press = (text: string) => {
    for (const typing of typings.current) typing.flush();
    send(text);
  };

  const onArrow = (arrow: Arrow) => press(arrowSequence(arrow, xterm.current?.modes.applicationCursorKeysMode ?? false));

  return (
    <div className="term" data-testid="terminal" data-pane={pane} data-mode={mode} data-cols={size?.cols} data-rows={size?.rows}>
      <div className={`term-scroll ${mode}`} data-testid="terminal-scroll">
        <div className="term-host" ref={host} />
      </div>
      {closed && (
        <div className="term-note" role="status">
          {t.closed}
        </div>
      )}
      <div className="term-tools">
        <SavedCommands saving={saving} draft={line.current?.value ?? ""} onSavingDone={() => setSaving(false)} onRun={(text) => send(`${text}\r`)} />
        <KeyRow
          ctrl={ctrl}
          onCtrl={() => setCtrl(!ctrl)}
          onText={press}
          onArrow={onArrow}
        />
        <div className="term-line">
          <input
            className="num"
            aria-label={t.input}
            placeholder={direct ? t.directHint : t.inputHint}
            ref={line}
            autoCapitalize="off"
            autoCorrect="off"
            autoComplete="off"
            spellCheck={false}
            enterKeyHint="send"
          />
          <button className="word" aria-label={t.direct} title={t.direct} aria-pressed={direct} onClick={() => setDirect(!direct)}>
            1키
          </button>
          {!pinned && (
            <button aria-label={t.native} title={t.native} aria-pressed={mode === "native"} onClick={() => setChosen(mode === "fit" ? "native" : "fit")}>
              ↔
            </button>
          )}
          <button aria-label={t.save} onClick={() => setSaving(true)}>
            +
          </button>
        </div>
      </div>
    </div>
  );
}
