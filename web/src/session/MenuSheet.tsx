import { useCallback, useEffect, useState, type KeyboardEvent } from "react";
import { api, ApiError, idPath } from "../api";
import { readPref, removePref, writePref } from "../prefs";
import { useWide } from "../shell/useWide";
import { strings } from "../strings";
import { useSeen } from "../shell/seen";
import { currentHeights, enterSends } from "./enter";

const t = strings.chat;
/** How often the menu is read again while it waits: Claude Code may redraw it on its own. */
const EVERY_MS = 2000;

export interface Choice {
  number: number;
  label: string;
  hint?: string;
  checked?: boolean;
  /** "Type something else": it is answered with a text. */
  typed: boolean;
}

export interface Menu {
  title: string;
  context: string[];
  choices: Choice[];
  next: boolean;
  /** What `next` does is hand the answer in. */
  last: boolean;
}

/** An answer being written, and the question it is for. */
interface Draft {
  title: string;
  text: string;
}

interface Props {
  pane: string;
  onOpenTerminal: () => void;
}

/** The choices Claude Code waits on, read off the terminal, to tap instead of typing a number there. */
export function MenuSheet({ pane, onOpenTerminal }: Props) {
  const [menu, setMenu] = useState<Menu | null>(null);
  const [busy, setBusy] = useState(false);
  const [note, setNote] = useState("");
  const url = `/api/panes/${idPath(pane)}/menu`;
  const wide = useWide();
  // Kept on this device until it is taken, as a message is.
  const key = `answer.${pane}`;
  const [draft, setDraft] = useState(() => readPref<Draft | null>(key, null));
  function write(next: Draft | null) {
    setDraft(next);
    if (next?.text) writePref(key, next);
    else removePref(key);
  }

  const read = useCallback(() => {
    if (document.visibilityState !== "visible") return;
    api.get<{ menu: Menu | null }>(url).then((now) => setMenu(now.menu), () => {});
  }, [url]);
  const seen = useSeen();
  useEffect(() => {
    if (!seen) return;
    read();
    const timer = setInterval(read, EVERY_MS);
    return () => clearInterval(timer);
  }, [read, seen]);

  async function take(shown: Menu, answer: { number: number; label: string; text?: string } | { next: true }) {
    // What it is an answer to: another prompt may be on the screen by now.
    const body = { title: shown.title, context: shown.context, ...answer };
    setBusy(true);
    setNote("");
    try {
      const after = await api.post<{ menu: Menu | null }>(url, body);
      setMenu(after.menu);
      if ("text" in body) write(null);
    } catch (error) {
      // The screen changed since it was read: show what is there now.
      setNote(error instanceof ApiError ? error.message : t.menuFailed);
      read();
    } finally {
      setBusy(false);
    }
  }

  const writing = menu && draft?.title === menu.title ? draft.text : null;
  function answer(choice: Choice) {
    if (menu && !busy && writing?.trim()) void take(menu, { number: choice.number, label: choice.label, text: writing });
  }
  function onKey(event: KeyboardEvent<HTMLTextAreaElement>, choice: Choice) {
    if (event.key !== "Enter" || event.shiftKey || !enterSends(wide, currentHeights())) return;
    // While a Hangul syllable is being composed, Enter only finishes it.
    if (event.nativeEvent.isComposing || event.keyCode === 229) return;
    event.preventDefault();
    answer(choice);
  }

  return (
    <div className="composer menu" role="group" aria-label={t.menuLabel}>
      {menu && (
        <>
          {menu.context.length > 0 && (
            <div className="menu-context">
              {menu.context.map((line, index) => (
                <div key={index}>{line}</div>
              ))}
            </div>
          )}
          <div className="menu-title">{menu.title}</div>
          <div className="menu-choices">
            {menu.choices.map((choice) => choice.typed ? (
              <div key={choice.number} className="menu-write">
                <button
                  type="button"
                  className="menu-choice"
                  disabled={busy}
                  aria-expanded={writing !== null}
                  onClick={() => {
                    // What is written is not thrown away by a second tap.
                    if (!writing) write(writing === null ? { title: menu.title, text: "" } : null);
                  }}
                >
                  <span className="menu-label">{t.menuWrite}</span>
                </button>
                {writing !== null && (
                  <div className="menu-field">
                    <textarea
                      autoFocus
                      rows={2}
                      maxLength={10_000}
                      aria-label={t.menuAnswer}
                      value={writing}
                      readOnly={busy}
                      onChange={(event) => write({ title: menu.title, text: event.target.value })}
                      onKeyDown={(event) => onKey(event, choice)}
                    />
                    <button type="button" className="btn primary" disabled={busy || !writing.trim()} onClick={() => answer(choice)}>
                      {choice.checked === undefined ? t.menuSubmit : t.menuPut}
                    </button>
                  </div>
                )}
              </div>
            ) : (
              <button
                key={choice.number}
                type="button"
                className="menu-choice"
                disabled={busy}
                {...(choice.checked === undefined ? {} : { role: "checkbox", "aria-checked": choice.checked })}
                onClick={() => void take(menu, { number: choice.number, label: choice.label })}
              >
                {choice.checked !== undefined && <span className="menu-box" aria-hidden="true">{choice.checked ? "✓" : ""}</span>}
                <span className="menu-text">
                  <span className="menu-label">{choice.label}</span>
                  {choice.hint && choice.hint !== choice.label && <span className="menu-hint">{choice.hint}</span>}
                </span>
              </button>
            ))}
          </div>
          {menu.next && (
            <button type="button" className="btn primary menu-next" disabled={busy} onClick={() => void take(menu, { next: true })}>
              {menu.last ? t.menuSubmit : t.menuNext}
            </button>
          )}
        </>
      )}
      {note && (
        <div className="notice bad" role="alert">
          {note}
        </div>
      )}
      <div className="menu-foot">
        <span>{menu ? "" : t.waitingNote}</span>
        <button className="btn" onClick={onOpenTerminal}>
          {t.answerInTerminal}
        </button>
      </div>
    </div>
  );
}
