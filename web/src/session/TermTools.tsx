import { useEffect, useRef, useState, type ReactNode } from "react";
import { readPref } from "../prefs";
import { useWide } from "../shell/useWide";
import { strings } from "../strings";
import { KeyRow } from "./KeyRow";
import { arrowSequence, type Arrow } from "./keys";
import type { PaneHandle } from "./PaneScreen";
import { SavedCommands } from "./SavedCommands";
import { wireTyping, type Typing } from "./typing";
import type { TmuxKeys } from "./useTmuxKeys";

const t = strings.terminal;

/** Whether the keys and the line go under a terminal: a wide screen has a keyboard, unless settings say otherwise. */
export function useTermTools(): boolean {
  const wide = useWide();
  return !wide || readPref<string>("term.tools", "auto") === "show";
}

interface Props {
  /** The screen the keys go to. */
  screen: () => PaneHandle | null;
  ctrl: boolean;
  onCtrl: (armed: boolean) => void;
  /** tmux's prefix keys: every key is offered to them first. */
  tmux: TmuxKeys;
  /** Buttons that belong to the screen above, shown at the end of the line. */
  children?: ReactNode;
}

/** The keys a touch keyboard lacks, saved commands, and a line to write a command in. */
export function TermTools({ screen, ctrl, onCtrl, tmux, children }: Props) {
  const [saving, setSaving] = useState(false);
  // Pagers, editors and menus want one key at a time, which a line sent with Enter cannot give.
  const [direct, setDirect] = useState(false);
  const line = useRef<HTMLInputElement>(null);
  const typing = useRef<Typing | null>(null);
  const now = useRef({ ctrl, direct, screen, onCtrl, tmux });
  now.current = { ctrl, direct, screen, onCtrl, tmux };

  useEffect(() => {
    const wired = wireTyping(line.current!, {
      direct: () => now.current.direct,
      send: (text) => now.current.screen()?.send(text),
      ctrl: () => now.current.ctrl,
      ctrlUsed: () => now.current.onCtrl(false),
      applicationCursor: () => now.current.screen()?.applicationCursor() ?? false,
      bracketedPaste: () => false,
      key: (name) => now.current.tmux.keys.key(name),
      armed: () => now.current.tmux.keys.armed(),
    });
    typing.current = wired;
    return () => wired.dispose();
  }, []);

  /** A key from a button: what a field still holds goes first. */
  const press = (text: string) => {
    typing.current?.flush();
    screen()?.flush();
    screen()?.send(text);
  };
  const onArrow = (arrow: Arrow) => press(arrowSequence(arrow, screen()?.applicationCursor() ?? false));

  return (
    <div className="term-tools">
      <SavedCommands saving={saving} draft={line.current?.value ?? ""} onSavingDone={() => setSaving(false)} onRun={(text) => press(`${text}\r`)} />
      <KeyRow ctrl={ctrl} onCtrl={() => onCtrl(!ctrl)} prefix={tmux.armed} onPrefix={() => tmux.keys.arm()} onText={(text) => (text === "\t" ? typing.current?.tab() : press(text))} onArrow={onArrow} />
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
        {children}
        <button aria-label={t.save} onClick={() => setSaving(true)}>
          +
        </button>
      </div>
    </div>
  );
}
