import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type ChangeEvent, type KeyboardEvent } from "react";
import { flushSync } from "react-dom";
import { api, ApiError, idPath, withKey, type AgentState } from "../api";
import { useWide } from "../shell/useWide";
import { strings } from "../strings";
import { fitsAttachment } from "./attach";
import { draftText, pendingCodex, previousDrafts, saveDraft, type Target } from "./destination";
import { currentHeights, enterSends } from "./enter";
import { MenuSheet } from "./MenuSheet";
import { outbox, usePendingPost, useReturned, useSendError, useSent } from "./outbox";
import { complete, rank, slashToken, type SlashCommand, type SlashToken } from "./slash";
import { useSeen } from "../shell/seen";

const t = strings.chat;
const MAX_LINES = 8;

interface Props {
  pane: string;
  mailbox: string;
  target: Target;
  state: AgentState | null;
  processId?: string;
  ready?: boolean;
  pendingSent?: boolean;
  pendingFocus?: { held: boolean };
  /** False keeps the draft intact. An accepted request can still come back through the outbox. */
  onSend: (text: string) => boolean | void;
  onOpenTerminal: () => void;
}

/** What is typed stays on this device until sent, in the draft of this agent alone. */
export function Composer({ pane, mailbox, target, state, processId, ready = true, pendingSent, pendingFocus, onSend, onOpenTerminal }: Props) {
  const codex = target.kind === "codex";
  const [text, setText] = useState(() => draftText(mailbox));
  const [error, setError] = useState("");
  const [attaching, setAttaching] = useState("");
  const box = useRef<HTMLTextAreaElement>(null);
  const picker = useRef<HTMLInputElement>(null);
  useLayoutEffect(() => {
    if (!pendingFocus) return;
    const field = box.current;
    const held = pendingFocus.held;
    pendingFocus.held = false;
    if (!field) return;
    // A reset may replace the pending box before the first thread appears.
    const pending = pendingCodex(target);
    if (pending && target.session_id !== `pending-${target.process_id}`) return;
    if (held && target.session_id && document.activeElement === document.body) field.focus({ preventScroll: true });
    if (pending) return () => { pendingFocus.held = document.activeElement === field; };
  }, [pendingFocus, target]);
  // What is in the box now, for work that finishes after later keystrokes.
  const latest = useRef(text);
  latest.current = text;
  const refused = useSendError(mailbox);
  /** This box is no longer there: what comes for it goes to the one there is, or to the draft. */
  const left = useRef(false);
  useLayoutEffect(() => {
    left.current = false;
    return () => void (left.current = true);
  }, []);
  useLayoutEffect(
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
    latest.current = value;
    setText(value);
    return saveDraft(mailbox, value);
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
      } catch {
        setError(t.attachFailed(file.name));
        break;
      }
    }
    setAttaching("");
  }

  const posting = usePendingPost(pane, processId);
  const waiting = pendingCodex(target) && (!!posting || !!pendingSent);
  const disabled = !ready || waiting || !!attaching || !text.trim();
  function send() {
    if (disabled || onSend(text) === false) return;
    setError("");
    setOffer(null);
    change("");
  }

  async function key_(name: "escape" | "shift-tab") {
    if (!ready) return;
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

  // No pending visit can prove it owns another visit's draft. Include late attachments
  // and refusals, but never offer a request while it is still being posted.
  const returned = useReturned();
  const sent = useSent(mailbox);
  const canRestore = ready && seen && (!codex || !!target.session_id) && !text && !attaching && !waiting;
  const older = useMemo(() => {
    if (!canRestore) return [];
    const interrupted = outbox.interrupted(mailbox, sent);
    if (!codex || !processId) return interrupted;
    const drafts = previousDrafts(pane, processId, mailbox)
      .filter((box) => !posting || !box.startsWith(`${posting}.`))
      .map((box) => ({
        key: box, unconfirmed: box.endsWith(".unconfirmed"),
        read: () => draftText(box), clear: () => saveDraft(box, ""),
      }));
    return [...drafts, ...interrupted, ...outbox.interrupted(`${pane}.first.${processId}`),
      ...outbox.interrupted(`${pane}.codex.pending-${processId}`)];
  }, [canRestore, codex, pane, processId, mailbox, posting, returned, sent]);
  const [selected, select] = useState("");
  const source = older.find((item) => item.key === selected) ?? older[0];
  function restore() {
    const draft = source.read();
    if (!draft.trim()) return;
    const warning = source.unconfirmed ? "이미 전송됐을 수 있습니다. 대화 기록을 먼저 확인하세요." :
      "다른 Codex 대화에서 작성한 글일 수 있습니다.";
    const preview = draft.length > 160 ? draft.slice(0, 160) + "…" : draft;
    if (!window.confirm(`${warning}\n\n${preview}\n\n현재 입력창으로 옮길까요? 자동으로 전송되지 않습니다.`)) return;
    if (left.current || latest.current || draftText(mailbox) || source.read() !== draft) return;
    if (change(draft) && source.read() === draft) source.clear();
  }

  // Text pasted into a menu would be taken as an answer, so a waiting menu is answered by its choices.
  if (state === "question" || state === "permission") return <MenuSheet pane={pane} mailbox={mailbox} target={target} onOpenTerminal={onOpenTerminal} />;

  return (
    <div className="composer">
      {waiting && (
        <span className="composer-note" role="status">
          {text ? "다음 글은 초안입니다" : "대화 연결 중"}{" "}
          <button type="button" className="tb-btn" onClick={onOpenTerminal}>터미널에서 확인</button>
        </span>
      )}
      {older.length > 1 && (
        <select aria-label={codex ? "복구할 Codex 초안" : "복구할 전송 미확인 글"} value={source.key} onChange={(e) => select(e.target.value)}>
          {older.map((item, i) => <option key={item.key} value={item.key}>{i + 1}. {item.unconfirmed ? "전송 미확인" : "초안"} · {item.read().length}자</option>)}
        </select>
      )}
      {source && (
        <button type="button" className="tb-btn" onClick={restore}>{codex ? "이전 Codex 초안 불러오기" : "전송 미확인 글 불러오기"}</button>
      )}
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
            <button className="composer-mode" data-mode={mode} aria-label={t.modeNow(t.modes[mode])} disabled={!ready} onClick={() => key_("shift-tab")}>
              {t.modeChips[mode]}
            </button>
          ) : (
            <button className="composer-mode" aria-label={t.mode} disabled={!ready} onClick={() => key_("shift-tab")}>
              {t.modeShort}
            </button>
          )}
          <input ref={picker} className="visually-hidden" type="file" multiple aria-label={t.attachLabel} onChange={attach} />
          {/* Esc, while an agent works: as in the terminal, it stops the turn. */}
          {state === "working" && (
            <button className="composer-icon stop" aria-label={t.stop} disabled={!ready} onClick={() => key_("escape")}>
              <svg viewBox="0 0 24 24" aria-hidden="true">
                <rect x="7" y="7" width="10" height="10" rx="2" />
              </svg>
            </button>
          )}
          <button className="send" aria-label={t.send} disabled={disabled} onClick={send}>
            <svg viewBox="0 0 24 24" aria-hidden="true">
              <path d="M12 19V5M6 11l6-6 6 6" />
            </svg>
          </button>
        </div>
      </div>
    </div>
  );
}
