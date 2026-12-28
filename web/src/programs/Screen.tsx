import { useCallback, useEffect, useRef, useState, type FormEvent, type ReactNode } from "react";
import { useFront } from "../shell/seen";
import { copyText } from "../session/copy";
import { addTaker, settleKeyboard, typesUnasked } from "../session/keyboard";
import { strings } from "../strings";
import { isDarkTheme, THEME_CHANGED } from "../theme";
import { buildXpraUrl } from "./args";
import { useVisible } from "./usePrograms";
import { useViewer } from "./useViewer";
import "./programs.css";

const t = strings.programs;

interface BridgeWindow {
  wid: number;
  title: string;
  focused: boolean;
}

interface Props {
  workspace: string;
  /** The display is on. */
  on: boolean;
  /** Its side of the screen is not folded away or under another tab. */
  shown: boolean;
  /** What stands in its place while the display is not on. */
  off: ReactNode;
  /** What stands there while no window is open. */
  empty?: ReactNode;
  /** Between the bar and the screen. */
  strip?: ReactNode;
  /** At the end of the bar. */
  children?: ReactNode;
}

const isMac = () => /Mac|iPhone|iPad|iPod/i.test(navigator.platform || navigator.userAgent);
const isTouch = () => window.matchMedia("(pointer: coarse)").matches || navigator.maxTouchPoints > 0;
const scheme = () => (isDarkTheme(document.documentElement.dataset.theme) ? "dark" : "light");

/** The windows of the programs on one display, with their bar. */
export function Screen({ workspace, on, shown, off, empty, strip, children }: Props) {
  const stage = useRef<HTMLDivElement>(null);
  const frame = useRef<HTMLIFrameElement>(null);
  const [windows, setWindows] = useState<BridgeWindow[]>([]);
  const [layout, setLayout] = useState<"us" | "kr">("us");
  const [swapKeys, setSwapKeys] = useState<boolean>(isMac);
  const [hidpi, setHidpi] = useState<boolean>(false);
  const [clipOpen, setClipOpen] = useState(false);
  const [clipDraft, setClipDraft] = useState("");
  const clipSent = useRef({ text: "", at: 0 });
  const [clipFromX11, setClipFromX11] = useState("");
  const [clipCopied, setClipCopied] = useState(false);
  const [clipFailure, setClipFailure] = useState<string>();
  const [touch] = useState<boolean>(isTouch);

  const active = useVisible() && shown;
  const options = useRef({ layout, swapKeys, hidpi });
  options.current = { layout, swapKeys, hidpi };
  const { reach, why, url, attempt, told, take } = useViewer(workspace, on, active, (base, attempt) =>
    buildXpraUrl(base, {
      width: Math.round(stage.current?.clientWidth || window.innerWidth),
      dpr: options.current.hidpi ? window.devicePixelRatio || 1 : 1,
      swapKeys: options.current.swapKeys,
      layout: options.current.layout,
      attempt,
    }),
  );
  const framed = Boolean(url) && (on || reach === "on");

  const send = useCallback(
    (payload: Record<string, unknown>) => {
      if (url) frame.current?.contentWindow?.postMessage(payload, new URL(url).origin);
    },
    [url],
  );

  const syncTheme = useCallback(() => {
    const bg = getComputedStyle(document.documentElement).getPropertyValue("--bg").trim() || "#131c35";
    send({ type: "labdeck-scheme", dark: scheme() === "dark" });
    send({ type: "labdeck-xpra-theme", bg });
  }, [send]);
  useEffect(() => {
    window.addEventListener(THEME_CHANGED, syncTheme);
    return () => window.removeEventListener(THEME_CHANGED, syncTheme);
  }, [syncTheme]);

  useEffect(() => {
    if (!url) return setWindows([]);
    const origin = new URL(url).origin;
    const onMessage = (event: MessageEvent) => {
      if (event.origin !== origin || event.source !== frame.current?.contentWindow || typeof event.data?.type !== "string") return;
      const { type } = event.data;
      if (type === "labdeck-xpra-windows" && Array.isArray(event.data.windows)) setWindows(event.data.windows);
      else if (type === "labdeck-xpra-state") told(String(event.data.attempt), Boolean(event.data.connected));
      else if (type === "labdeck-xpra-closed") told(String(event.data.attempt), false);
      else if (type === "labdeck-xpra-paste-failed") {
        setClipFailure(url);
        // What was just sent from the box is there again, unless something else was written since.
        const { text, at } = clipSent.current;
        clipSent.current = { text: "", at: 0 };
        if (text && Date.now() - at < 5000) {
          setClipDraft((now) => now || text);
          setClipOpen(true);
        }
      } else if (type === "labdeck-xpra-clipboard" && typeof event.data.text === "string") {
        setClipFromX11(event.data.text);
        navigator.clipboard?.writeText(event.data.text).catch(() => {});
      }
    };
    window.addEventListener("message", onMessage);
    return () => window.removeEventListener("message", onMessage);
  }, [url, told]);

  // The keyboard is the programs' once they were clicked, until a terminal is. While they are away
  // (another device has them, the connection is lost) what is typed goes nowhere.
  const isFront = useFront();
  const wanted = useRef(false);
  wanted.current = isFront && shown;
  const focus = () => (frame.current ?? stage.current)?.focus({ preventScroll: true });
  useEffect(
    () =>
      addTaker(
        {
          get field() {
            return frame.current ?? stage.current ?? document.createElement("div");
          },
          wanted: () => wanted.current,
          take: focus,
          lead: () => undefined,
        },
        true,
      ),
    [],
  );
  useEffect(settleKeyboard, [isFront, shown, framed, attempt]);

  function toggleLayout() {
    const next = layout === "us" ? "kr" : "us";
    setLayout(next);
    send({ type: "labdeck-xpra-layout", layout: next });
    focus();
  }

  function toggleSwap() {
    const next = !swapKeys;
    setSwapKeys(next);
    send({ type: "labdeck-xpra-swap", swap: next });
    focus();
  }

  function sendClip(event: FormEvent, andPaste: boolean) {
    event.preventDefault();
    if (!clipDraft) return;
    setClipFailure(undefined);
    send({ type: "labdeck-xpra-paste", text: clipDraft, paste: andPaste });
    clipSent.current = { text: clipDraft, at: Date.now() };
    setClipDraft("");
    if (andPaste) setClipOpen(false);
  }

  async function copyFromX11() {
    if (!clipFromX11 || !(await copyText(clipFromX11))) return;
    setClipCopied(true);
    setTimeout(() => setClipCopied(false), 1500);
  }

  const button = (text: string) => (
    <button type="button" className="btn primary" onClick={take}>
      {text}
    </button>
  );
  /** What is said over the screen, or in its place. */
  const note =
    !on && reach !== "on" ? (
      off
    ) : reach === "taken" ? (
      <>
        <p>{t.screenTaken}</p>
        {button(t.screenTake)}
      </>
    ) : reach === "failed" ? (
      <>
        <p>{why || t.viewerFailed}</p>
        {button(t.viewerAgain)}
      </>
    ) : reach === "opening" ? (
      <p>{t.viewerOpening}</p>
    ) : reach !== "on" ? (
      <p>{attempt > 1 ? t.screenAgain : t.viewerConnecting}</p>
    ) : windows.length ? null : (
      empty
    );

  return (
    <div className="prog-viewer" data-reach={reach}>
      <header className="prog-viewer-bar">
        <div className="prog-viewer-tabs" role="group" aria-label={t.windows}>
          {framed &&
            windows.map((w) => (
              <button
                key={w.wid}
                type="button"
                className="prog-win-pill"
                aria-pressed={w.focused}
                title={w.title}
                onClick={() => {
                  send({ type: "labdeck-xpra-focus", wid: w.wid });
                  focus();
                }}
              >
                {w.title}
              </button>
            ))}
        </div>
        {framed && (
          <>
            <button type="button" className="tb-btn" aria-pressed={layout === "kr"} title={t.viewerLayoutTitle} onClick={toggleLayout}>
              {layout === "kr" ? t.viewerLayoutKo : t.viewerLayoutEn}
            </button>
            <button type="button" className="tb-btn" aria-pressed={swapKeys} title={t.viewerSwapTitle} onClick={toggleSwap}>
              {t.viewerSwap}
            </button>
            {(window.devicePixelRatio || 1) > 1 && (
              <button
                type="button"
                className="tb-btn"
                aria-pressed={hidpi}
                title={t.viewerHidpiTitle}
                onClick={() => {
                  options.current.hidpi = !hidpi;
                  setHidpi(!hidpi);
                  take();
                }}
              >
                {hidpi ? "2x" : "1x"}
              </button>
            )}
            <button type="button" className="tb-btn" aria-pressed={clipOpen} title={t.viewerClipTitle} onClick={() => setClipOpen((was) => !was)}>
              {t.viewerClip}
            </button>
            {(touch || !typesUnasked()) && (
              <button type="button" className="tb-btn icon" aria-label={t.viewerKeyboard} title={t.viewerKeyboard} onClick={() => send({ type: "labdeck-xpra-keyboard" })}>
                ⌨
              </button>
            )}
            <button type="button" className="tb-btn icon" aria-label={t.viewerAgain} title={t.viewerAgain} onClick={take}>
              ↻
            </button>
          </>
        )}
        {children}
      </header>

      {framed && clipFailure === url && (
        <div className="notice bad" role="alert">
          {t.viewerClipFailed}
          <button className="tb-btn" type="button" onClick={() => setClipFailure(undefined)}>{strings.notices.close}</button>
        </div>
      )}
      {clipOpen && framed && (
        <form className="prog-clip-bar" onSubmit={(e) => sendClip(e, true)}>
          <input
            aria-label={t.viewerClipPlaceholder}
            placeholder={t.viewerClipPlaceholder}
            value={clipDraft}
            onChange={(e) => setClipDraft(e.target.value)}
            autoFocus
          />
          <button type="submit" className="btn primary">
            {t.viewerClipSend}
          </button>
          <button type="button" className="btn" onClick={(e) => sendClip(e, false)}>
            {t.viewerClipCopy}
          </button>
          {clipFromX11 && (
            <div className="prog-clip-received">
              <span>{t.viewerClipFromX11}:</span>
              <code>{clipFromX11}</code>
              <button type="button" className="prog-mini-btn" onClick={copyFromX11}>
                {clipCopied ? t.copied : strings.chat.copy}
              </button>
            </div>
          )}
        </form>
      )}
      {strip}

      <div className="prog-viewer-stage" ref={stage} tabIndex={-1}>
        {framed && (
          <iframe
            // A new one each time: another address in the same frame would be a step of the browser's Back.
            key={attempt}
            ref={frame}
            name={`labdeck-${scheme()}`}
            title={t.viewerTitle}
            src={url}
            referrerPolicy="origin"
            allow="clipboard-read; clipboard-write; fullscreen"
            onLoad={syncTheme}
          />
        )}
        {note && (
          <div className={framed ? "prog-viewer-hint over" : "prog-viewer-hint"} role="status">
            <div className="prog-viewer-note">{note}</div>
          </div>
        )}
      </div>

      {touch && framed && <div className="prog-touch-note">{t.viewerTouchHint}</div>}
    </div>
  );
}
