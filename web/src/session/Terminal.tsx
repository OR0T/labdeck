import { useRef, useState } from "react";
import { readPref } from "../prefs";
import { useWide } from "../shell/useWide";
import { strings } from "../strings";
import { PaneScreen, type PaneHandle } from "./PaneScreen";
import { TermTools } from "./TermTools";
import type { TermMode } from "./termSocket";
import { useTmuxKeys } from "./useTmuxKeys";
import "./terminal.css";

const t = strings.terminal;

/** One tmux pane, live. `mode` pins the size mode; without it the user can switch. */
export default function Terminal({ pane, mode: pinned, onTmux }: { pane: string; mode?: TermMode; onTmux?: (did: "ran" | "panes") => void }) {
  const screen = useRef<PaneHandle | null>(null);
  const [chosen, setChosen] = useState<TermMode>("fit");
  const mode = pinned ?? chosen;
  const [size, setSize] = useState<{ cols: number; rows: number } | null>(null);
  const [closed, setClosed] = useState(false);
  const [ctrl, setCtrl] = useState(false);
  const armed = useRef(ctrl);
  armed.current = ctrl;
  const tmux = useTmuxKeys(
    () => pane,
    (did) => onTmux?.(did),
  );

  // A wide screen is used with a keyboard, which types into the terminal itself: the keys a
  // touch keyboard lacks and the line to write in would only take room, unless they are asked for.
  const wide = useWide();
  const tools = !wide || readPref<string>("term.tools", "auto") === "show";

  return (
    <div className="term" data-testid="terminal" data-pane={pane} data-mode={mode} data-cols={size?.cols} data-rows={size?.rows}>
      <div className={`term-scroll ${mode}`} data-testid="terminal-scroll">
        <PaneScreen pane={pane} mode={mode} handle={screen} ctrl={() => armed.current} ctrlUsed={() => setCtrl(false)} onSize={setSize} onClosed={setClosed} onKey={tmux.keys.key} keyArmed={tmux.keys.armed} />
        {tmux.mark}
      </div>
      {closed && (
        <div className="term-note" role="status">
          {t.closed}
        </div>
      )}
      {tools && (
        <TermTools screen={() => screen.current} ctrl={ctrl} onCtrl={setCtrl} tmux={tmux}>
          {!pinned && (
            <button aria-label={t.native} title={t.native} aria-pressed={mode === "native"} onClick={() => setChosen(mode === "fit" ? "native" : "fit")}>
              ↔
            </button>
          )}
        </TermTools>
      )}
    </div>
  );
}
