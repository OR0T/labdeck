import { useCallback, useEffect, useLayoutEffect, useRef, useState, type ChangeEvent, type KeyboardEvent } from "react";
import { flushSync } from "react-dom";
import { api, ApiError, idPath, withKey, type AgentState } from "../api";
import { readPref, removePref, writePref } from "../prefs";
import { useWide } from "../shell/useWide";
import { strings } from "../strings";
import { fitsAttachment } from "./attach";
import type { Target } from "./destination";
import { currentHeights, enterSends } from "./enter";
import { MenuSheet } from "./MenuSheet";
import { outbox, useSendError } from "./outbox";
import { complete, rank, slashToken, type SlashCommand, type SlashToken } from "./slash";
import { useSeen } from "../shell/seen";

const t = strings.chat;
const MAX_LINES = 8;

interface Props {
  pane: string;
  mailbox: string;
  target: Target;
  state: AgentState | null;
  /** Takes a message to send; what cannot be sent comes back through the outbox. */
  onSend: (text: string) => void;
  onOpenTerminal: () => void;
}

/** What is typed stays on this device until sent, in the draft of this agent alone. */
export function Composer({ pane, mailbox, target, state, onSend, onOpenTerminal }: Props) {
  const key = `draft.${mailbox}`;
  const codex = target.kind === "codex";
  const [text, setText] = useState(() => readPref(key, ""));
  const [error, setError] = useState("");
  const [attaching, setAttaching] = useState("");
  const box = useRef<HTMLTextAreaElement>(null);
  const picker = useRef<HTMLInputElement>(null);
  // What is in the box now, for work that finishes after later keystrokes.
  const latest = useRef(text);
  latest.current = text;
  const refused = useSendError(mailbox);
  /** This box is no longer there: what comes for it goes to the one there is, or to the draft. */
  const left = useRef(false);
  useEffect(() => {
    left.current = false;
    return () => void (left.current = true);
  }, []);
  useEffect(
    () =>
      outbox.onBack(mailbox, (back) => {
        latest.current = latest.current ? `${back}\n${latest.current}` : back;
        change(latest.current);
      }),
    [mailbox],
  );
  const wide = useWide();
  /** The mode Claude Code shows under its own input box: it can be changed there as well. */
  const [mode, setMode] = useState<string | null>(null);
  const readMode = useCallback(() => {
    if (document.visibilityState === "visible") api.get<{ mode: string | null }>(`/api/panes/${idPath(pane)}/mode`).then((now) => setMode(now.mode), () => {});
  }, [pane]);
  const seen = useSeen();
  useEffect(() => setMode(null), [readMode]);
  useEffect(() => {
    if (!seen || codex) return;
    readMode();
    const timer = setInterval(readMode, 3000);
    return () => clearInterval(timer);
  }, [readMode, seen, codex]);

  // Grows with the text, from one line up to eight, then scrolls inside.
  useLayoutEffect(() => {
    const el = box.current;
    if (!el) return;
    el.style.height = "auto";
    const style = getComputedStyle(el);
    const line = parseFloat(style.lineHeight);
    const padding = parseFloat(style.paddingTop) + parseFloat(style.paddingBottom);
    el.style.height = `${Math.min(el.scrollHeight, line * MAX_LINES + padding)}px`;
    // The mode's button takes from the text's width.
  }, [text, state, mode]);

  // Asked for once per pane, the first time a slash is typed.
  const commands = useRef<Promise<SlashCommand[]> | null>(null);
  const [offer, setOffer] = useState<{ token: SlashToken | null; list: SlashCommand[] } | null>(null);

  function suggest(value: string, caret: number, fromButton = false) {
    const token = slashToken(value, caret);
    if (!fromButton && (!token || (codex && token.start !== 0))) return setOffer(null);
    commands.current ??= api.get<SlashCommand[]>(`/api/panes/${idPath(pane)}/commands`).catch(() => {
      commands.current = null;
      return [];
    });
    void commands.current.then((all) => {
      // The box may have changed while the list was on its way.
      const el = box.current;
      if (fromButton && el?.value === value) {
        // Browsing commands never changes a draft. A selected command goes before it,
        // replacing only a leading command, never an attachment's absolute path.
        const prefix = /^\/([\w-]*)(?:\s|$)/.exec(value);
        return setOffer({ token: prefix ? { start: 0, query: prefix[1] } : null, list: rank(all, "") });
      }
      const now = el ? slashToken(el.value, el.selectionStart) : null;
      setOffer(now && (!codex || now.start === 0) ? { token: now, list: rank(all, now.query) } : null);
    });
  }

  function pick(name: string) {
    if (!offer) return;
    const next = offer.token ? complete(text, offer.token, name) : { text: `/${name} ${text}`, caret: name.length + 2 };
    // Drawn at once, so the caret is in place before the next key arrives.
    flushSync(() => {
      change(next.text);
      setOffer(null);
    });
    box.current?.focus();
    box.current?.setSelectionRange(next.caret, next.caret);
  }

  function change(value: string) {
    setText(value);
    if (value) writePref(key, value);
    else removePref(key);
  }

  /** Stores the picked files on the server and writes where they are into the message. */
  async function attach(event: ChangeEvent<HTMLInputElement>) {
    const files = [...(event.target.files ?? [])];
    event.target.value = ""; // so the same file can be picked again
    setError("");
    for (const file of files) {
      if (!fitsAttachment(file.size)) {
        setError(t.attachTooLarge(file.name));
        break;
      }
      setAttaching(file.name);
      try {
        const response = await fetch(`/api/files/attach?name=${encodeURIComponent(file.name)}`, { method: "POST", body: file, credentials: "same-origin", headers: withKey() });
        if (!response.ok) throw new Error();
        const { path } = (await response.json()) as { path: string };
        if (left.current) {
          outbox.giveBack(mailbox, [path]);
          continue;
        }
        const now = latest.current;
        change(now && !now.endsWith("\n") ? `${now}\n${path}` : `${now}${path}`);
        latest.current = now && !now.endsWith("\n") ? `${now}\n${path}` : `${now}${path}`;
      } catch {
        setError(t.attachFailed(file.name));
        break;
      }
    }
    setAttaching("");
  }

  function send() {
    if (attaching || !text.trim()) return;
    setError("");
    setOffer(null);
    onSend(text);
    change("");
  }

  async function key_(name: "escape" | "shift-tab") {
    setError("");
    try {
      await api.post(`/api/panes/${idPath(pane)}/keys`, { key: name, ...target });
      // Claude Code redraws its line a moment after the key.
      if (name === "shift-tab") for (const wait of [250, 800]) setTimeout(readMode, wait);
    } catch (e) {
      setError(e instanceof ApiError ? e.message : String(e));
    }
  }

  function onKey(event: KeyboardEvent<HTMLTextAreaElement>) {
    // On a phone, and on a tablet typing on its screen, Enter is a new line and the button sends.
    if (event.key !== "Enter" || event.shiftKey || !enterSends(wide, currentHeights())) return;
    // While a Hangul syllable is being composed, Enter only finishes it. The key code does not tell:
    // Safari gives the input method's (229) to an Enter that comes after the syllable is done.
    if (event.nativeEvent.isComposing) return;
    event.preventDefault();
    send();
  }

  // Text pasted into a menu would be taken as an answer, so a waiting menu is answered by its choices.
  if (state === "question" || state === "permission") return <MenuSheet pane={pane} mailbox={mailbox} target={target} onOpenTerminal={onOpenTerminal} />;

  return (
    <div className="composer">
      {(error || refused) && (
        <div className="notice bad" role="alert">
          {error || refused}
          {codex && <button className="tb-btn" onClick={onOpenTerminal}>{strings.session.terminal}</button>}
        </div>
      )}
      {offer && offer.list.length > 0 && (
        <div className="slash-list" role="listbox" aria-label={t.suggestions}>
          {offer.list.map((command) => (
            // Chosen on pointer down, before the box loses focus and the list closes.
            <button key={command.name} role="option" aria-selected={false} onPointerDown={(e) => e.preventDefault()} onClick={() => pick(command.name)}>
              <span className="num">/{command.name}</span>
              <span className="ellipsis">{command.description}</span>
            </button>
          ))}
        </div>
      )}
      {attaching && (
        <span className="composer-note" role="status">
          {t.attaching(attaching)}
        </span>
      )}
      <div className="composer-field" data-testid="composer-field">
        <button className="composer-icon" aria-label={t.attach} disabled={!!attaching} onClick={() => picker.current?.click()}>
          <svg viewBox="0 0 24 24" aria-hidden="true">
            <path d="M12 5v14M5 12h14" />
          </svg>
        </button>
        <textarea
          ref={box}
          rows={1}
          aria-label={t.message}
          placeholder={codex ? t.codexHint : t.messageHint}
          value={text}
          onChange={(e) => {
            change(e.target.value);
            suggest(e.target.value, e.target.selectionStart);
          }}
          onKeyDown={onKey}
          onBlur={() => setTimeout(() => setOffer(null), 150)}
        />
        <div className="composer-bar">
          {codex ? (
            <button
              className="composer-mode"
              aria-label={t.codexCommands}
              title={t.codexCommands}
              onPointerDown={(e) => e.preventDefault()}
              onClick={() => {
                box.current?.focus();
                if (offer?.list.length) setOffer(null);
                else suggest(text, 0, true);
              }}
            >
              / Codex
            </button>
          ) : mode && t.modes[mode] ? (
            <button className="composer-mode" data-mode={mode} aria-label={t.modeNow(t.modes[mode])} onClick={() => key_("shift-tab")}>
              {t.modeChips[mode]}
            </button>
          ) : (
            <button className="composer-mode" aria-label={t.mode} onClick={() => key_("shift-tab")}>
              {t.modeShort}
            </button>
          )}
          <input ref={picker} className="visually-hidden" type="file" multiple aria-label={t.attachLabel} onChange={attach} />
          {/* Esc, while an agent works: as in the terminal, it stops the turn. */}
          {state === "working" && (
            <button className="composer-icon stop" aria-label={t.stop} onClick={() => key_("escape")}>
              <svg viewBox="0 0 24 24" aria-hidden="true">
                <rect x="7" y="7" width="10" height="10" rx="2" />
              </svg>
            </button>
          )}
          <button className="send" aria-label={t.send} disabled={!!attaching || !text.trim()} onClick={send}>
            <svg viewBox="0 0 24 24" aria-hidden="true">
              <path d="M12 19V5M6 11l6-6 6 6" />
            </svg>
          </button>
        </div>
      </div>
    </div>
  );
}
