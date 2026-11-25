import type { Pane, Session, TmuxWindow } from "../api";
import { strings } from "../strings";
import { useLongPress } from "../ui/useLongPress";
import { WaitingDot } from "./Dot";
import { isWaiting } from "./select";
import "./session.css";

const t = strings.session;

interface Props {
  session: Session;
  window: TmuxWindow;
  pane: Pane;
  /** The split window is shown whole, not one pane of it. */
  whole: boolean;
  onWhole: () => void;
  onPick: (window: TmuxWindow, pane?: Pane) => void;
  onNewWindow: () => void;
  onWindowMenu: (window: TmuxWindow) => void;
}

/** The window row and the pane row. A row with a single entry is not drawn. */
export function PaneRows({ session, window, pane, whole, onWhole, onPick, onNewWindow, onWindowMenu }: Props) {
  return (
    <>
      {session.windows.length > 1 && (
        <div className="tabrow">
          <div className="tabs" role="tablist" aria-label={t.windows}>
            {session.windows.map((w) => (
              <WindowTab key={w.id} window={w} selected={w.id === window.id} onPick={() => onPick(w)} onMenu={() => onWindowMenu(w)} />
            ))}
          </div>
          <button className="tab-add" aria-label={t.newWindow} onClick={onNewWindow}>
            +
          </button>
        </div>
      )}
      {window.panes.length > 1 && (
        <div className="tabrow sub">
          <div className="tabs" role="tablist" aria-label={t.panes}>
            <button role="tab" aria-selected={whole} className="tab" onClick={onWhole}>
              {t.whole}
            </button>
            {window.panes.map((p) => (
              <button key={p.id} role="tab" aria-selected={!whole && p.id === pane.id} className="tab" onClick={() => onPick(window, p)}>
                <span className="num idx">{p.index}</span>
                {p.agent ? p.agent.kind : p.command}
                <WaitingDot agent={p.agent} />
              </button>
            ))}
          </div>
        </div>
      )}
    </>
  );
}

function WindowTab({ window, selected, onPick, onMenu }: { window: TmuxWindow; selected: boolean; onPick: () => void; onMenu: () => void }) {
  const press = useLongPress(onMenu);
  const waiting = window.panes.find((p) => isWaiting(p.agent));
  return (
    <button role="tab" aria-selected={selected} className="tab" onClick={onPick} {...press}>
      <span className="num idx">{window.index}</span>
      {window.name}
      <WaitingDot agent={waiting?.agent} />
    </button>
  );
}
