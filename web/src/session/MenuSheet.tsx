import { useCallback, useEffect, useState } from "react";
import { api, ApiError, idPath } from "../api";
import { strings } from "../strings";

const t = strings.chat;
/** How often the menu is read again while it waits: Claude Code may redraw it on its own. */
const EVERY_MS = 2000;

export interface Choice {
  number: number;
  label: string;
  hint?: string;
  checked?: boolean;
  typed: boolean;
}

export interface Menu {
  title: string;
  context: string[];
  choices: Choice[];
  next: boolean;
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

  const read = useCallback(() => {
    if (document.visibilityState !== "visible") return;
    api.get<{ menu: Menu | null }>(url).then((now) => setMenu(now.menu), () => {});
  }, [url]);
  useEffect(() => {
    read();
    const timer = setInterval(read, EVERY_MS);
    return () => clearInterval(timer);
  }, [read]);

  async function take(body: { number: number; label: string } | { next: true }) {
    setBusy(true);
    setNote("");
    try {
      const after = await api.post<{ menu: Menu | null }>(url, body);
      setMenu(after.menu);
    } catch (error) {
      // The screen changed since it was read: show what is there now.
      setNote(error instanceof ApiError ? error.message : t.menuFailed);
      read();
    } finally {
      setBusy(false);
    }
  }

  const choices = menu?.choices.filter((choice) => !choice.typed) ?? [];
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
            {choices.map((choice) => (
              <button
                key={choice.number}
                type="button"
                className="menu-choice"
                disabled={busy}
                {...(choice.checked === undefined ? {} : { role: "checkbox", "aria-checked": choice.checked })}
                onClick={() => void take({ number: choice.number, label: choice.label })}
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
            <button type="button" className="btn primary menu-next" disabled={busy} onClick={() => void take({ next: true })}>
              {t.menuNext}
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
        <span>{menu ? (menu.choices.some((choice) => choice.typed) ? t.menuTyped : "") : t.waitingNote}</span>
        <button className="btn" onClick={onOpenTerminal}>
          {t.answerInTerminal}
        </button>
      </div>
    </div>
  );
}
