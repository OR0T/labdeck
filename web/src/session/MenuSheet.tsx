import { useCallback, useEffect, useState, type KeyboardEvent } from "react";
import { api, ApiError, idPath } from "../api";
import { readPref, removePref, writePref } from "../prefs";
import { useWide } from "../shell/useWide";
import { strings } from "../strings";
import { useSeen } from "../shell/seen";
import { currentHeights, enterSends } from "./enter";
import type { Target } from "./destination";

const t = strings.chat;
/** How often the menu is read again while it waits: Claude Code may redraw it on its own. */
const EVERY_MS = 2000;
/** How long a menu that just came up takes no tap: a second tap meant for the one before must not answer it. */
const SETTLE_MS = 400;
/** The choice that hands in the answers of several questions. */
const HAND_IN = "Submit answers";

export interface Choice {
  number: number;
  label: string;
  hint?: string;
  checked?: boolean;
  /** "Type something else": it is answered with a text. */
  typed: boolean;
  /** What a question was answered with before it was left. */
  chosen?: boolean;
}

export interface Menu {
  title: string;
  context: string[];
  choices: Choice[];
  next: boolean;
  /** What `next` does is hand the answer in. */
  last: boolean;
  /** A question's: which of how many is shown, from 1; one past them where they are handed in. */
  ask?: { at: number; of: number; answered: boolean };
}

type Answer = { number: number; label: string; text?: string } | { next: true } | { close: true } | { go: "back" | "forward" | "skip" };

/** An answer being written, and the question it is for. */
interface Draft {
  title: string;
  text: string;
}

interface Props {
  pane: string;
  mailbox?: string;
  target?: Target;
  onOpenTerminal: () => void;
}

/** The choices the agent waits on, read off the terminal, to tap instead of typing a number there. */
export function MenuSheet({ pane, mailbox, target, onOpenTerminal }: Props) {
  const name = strings.agentName[target?.kind ?? "claude"];
  const [menu, setMenu] = useState<Menu | null>(null);
  const [busy, setBusy] = useState(false);
  const [note, setNote] = useState("");
  const url = `/api/panes/${idPath(pane)}/menu`;
  const wide = useWide();
  // Kept on this device until it is taken, as a message is.
  const key = `answer.${mailbox ?? pane}`;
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

  // Claude marks answered tabs in place. In Codex even an unselected option can change the question.
  const codex = target?.kind === "codex";
  const which = menu ? JSON.stringify(codex
    ? [target.session_id, menu.title, menu.context, menu.choices]
    : [menu.title, menu.context.map((line) => line.replaceAll(" ✔", ""))]) : "";
  const [settled, setSettled] = useState("");
  useEffect(() => {
    // Gone, it is new again when it comes back, even with the same words.
    if (!which) return setSettled("");
    const timer = setTimeout(() => setSettled(which), SETTLE_MS);
    return () => clearTimeout(timer);
  }, [which]);
  const held = busy || settled !== which;

  async function take(shown: Menu, answer: Answer) {
    // What it is an answer to: another prompt may be on the screen by now.
    const body = { title: shown.title, context: shown.context, ...(codex && { choices: shown.choices }), ...answer, ...target };
    setBusy(true);
    setNote("");
    try {
      const after = await api.post<{ menu: Menu | null }>(url, body);
      setMenu(after.menu);
      if ("text" in body) write(null);
      return after.menu;
    } catch (error) {
      // The screen changed since it was read: show what is there now.
      setNote(error instanceof ApiError ? error.message : t.menuFailed);
      read();
    } finally {
      setBusy(false);
    }
  }

  const ask = menu?.ask;
  const several = !!ask && ask.of > 1;
  // Where the answers of several questions are handed in.
  const handIn = ask && ask.at > ask.of ? menu.choices.find((choice) => choice.label === HAND_IN) : undefined;
  const choices = handIn ? [] : (menu?.choices ?? []);
  const typed = choices.find((choice) => choice.typed);
  const writing = menu && draft?.title === menu.title ? draft.text : "";
  const written = !!typed && !!writing.trim();
  const ticked = choices.some((choice) => choice.checked || choice.chosen);
  // A question's last choice is the field for an own answer. With a text in it, closing would
  // leave the text in Claude Code's message box.
  const holds = !!ask && !handIn && menu.choices.at(-1)?.typed === false;
  /** What a question says about itself on the screen stands in the head of the card. */
  const titleFirst = ask || (target?.kind === "codex" && menu && menu.context[0] === menu.title);
  const lines = menu ? (handIn ? [...menu.context.slice(1), menu.title] : titleFirst ? menu.context.slice(1) : menu.context) : [];
  const skips = several && !handIn && ask.at <= ask.of && !ask.answered && !ticked;
  /** The button on the right does in the terminal what its name says, or it is not there. */
  const submits = !!menu && (!!handIn || menu.next || !!typed);
  const submitName = handIn || (menu?.next ? menu.last : !several) ? t.menuSubmit : t.menuNext;
  const ready = !!handIn || written || (!!menu?.next && ticked);

  function put(shown: Menu) {
    return take(shown, { number: typed!.number, label: typed!.label, text: writing });
  }
  async function submit() {
    if (!menu || held || !ready) return;
    if (handIn) return void take(menu, { number: handIn.number, label: handIn.label });
    if (!written) return void take(menu, { next: true });
    const after = await put(menu);
    // Among check boxes the text is one more tick, which is then handed on as the others are.
    if (menu.next && after?.next) await take(after, { next: true });
  }
  function onKey(event: KeyboardEvent<HTMLTextAreaElement>) {
    if (event.key !== "Enter" || event.shiftKey || !enterSends(wide, currentHeights())) return;
    // While a Hangul syllable is being composed, Enter only finishes it. The key code does not tell:
    // Safari gives the input method's (229) to an Enter that comes after the syllable is done.
    if (event.nativeEvent.isComposing) return;
    event.preventDefault();
    // Among check boxes Enter only puts the text in: others may still be ticked.
    if (menu && written && !held) void put(menu);
  }

  const title = menu && <div className="menu-title">{handIn ? t.menuReview : menu.title}</div>;
  const context = lines.length > 0 && (
    <div className="menu-context">
      {lines.map((line, index) => (
        <div key={index}>{line}</div>
      ))}
    </div>
  );

  return (
    <div className="composer menu" role="group" aria-label={t.menuLabel(name)}>
      <div className="menu-card">
        {menu && (
          <>
            <div className="menu-head">
              {several && (
                <div className="menu-pages">
                  <button type="button" aria-label={t.menuBack} disabled={held || ask.at <= 1} onClick={() => void take(menu, { go: "back" })}>
                    <Sign d="M14 6l-6 6 6 6" />
                  </button>
                  {!handIn && <span>{t.menuCount(ask.of, ask.at)}</span>}
                  <button type="button" aria-label={t.menuForward} disabled={held || ask.at > ask.of} onClick={() => void take(menu, { go: "forward" })}>
                    <Sign d="M10 6l6 6-6 6" />
                  </button>
                </div>
              )}
              {!holds && (
                <button type="button" className="menu-close" aria-label={t.menuClose} title={t.menuClose} disabled={held} onClick={() => void take(menu, { close: true })}>
                  <Sign d="M6 6l12 12M18 6L6 18" />
                </button>
              )}
            </div>
            <div className="menu-body">
              {titleFirst ? title : context}
              {titleFirst ? context : title}
              <div className="menu-choices">
                {choices.map((choice) => choice.typed ? (
                  <div key={choice.number} className="menu-write">
                    {choice.checked !== undefined && <Tick on={written} />}
                    <div className="menu-field" data-value={writing}>
                      <textarea
                        rows={1}
                        maxLength={10_000}
                        aria-label={t.menuAnswer}
                        // Under a plan it says what the text is for.
                        placeholder={choice.label.startsWith("Type something") ? t.menuWrite : choice.label}
                        value={writing}
                        readOnly={busy}
                        onChange={(event) => write({ title: menu.title, text: event.target.value })}
                        onKeyDown={onKey}
                      />
                    </div>
                  </div>
                ) : (
                  <button
                    key={choice.number}
                    type="button"
                    className="menu-choice"
                    disabled={held}
                    {...(choice.checked === undefined ? {} : { role: "checkbox", "aria-checked": choice.checked })}
                    {...(choice.chosen ? { "aria-current": true } : {})}
                    onClick={() => void take(menu, { number: choice.number, label: choice.label })}
                  >
                    {choice.checked !== undefined && <Tick on={choice.checked} />}
                    <span className="menu-text">
                      <span className="menu-label">{choice.label}</span>
                      {choice.hint && choice.hint !== choice.label && <span className="menu-hint">{choice.hint}</span>}
                    </span>
                    {choice.chosen && <Sign d="M5 13l4 4 10-10" />}
                  </button>
                ))}
              </div>
            </div>
          </>
        )}
        {!menu && <div className="menu-waiting">{t.waitingNote(name)}</div>}
        {note && (
          <div className="notice bad" role="alert">
            {note}
          </div>
        )}
        {(skips || submits) && (
          <div className="menu-actions">
            {skips && (
              <button type="button" className="menu-skip" disabled={held} onClick={() => void take(menu!, { go: "skip" })}>
                {t.menuSkip}
              </button>
            )}
            {submits && (
              <button type="button" className="menu-submit" disabled={held || !ready} onClick={() => void submit()}>
                {submitName}
              </button>
            )}
          </div>
        )}
        <button type="button" className="menu-terminal" onClick={onOpenTerminal}>
          {t.answerInTerminal}
        </button>
      </div>
    </div>
  );
}

function Sign({ d }: { d: string }) {
  return (
    <svg viewBox="0 0 24 24" aria-hidden="true">
      <path d={d} />
    </svg>
  );
}

/** A check box of a question, round as in the app. */
function Tick({ on }: { on: boolean }) {
  return (
    <span className="menu-box" data-on={on} aria-hidden="true">
      {on && <Sign d="M5 13l4 4 10-10" />}
    </span>
  );
}
