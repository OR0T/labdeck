import { useRef, useState, type ReactNode } from "react";
import { Link } from "react-router-dom";
import { useEvents } from "../events-context";
import { WaitingDot } from "../session/Dot";
import { remembered } from "../session/remembered";
import { sessionPath } from "../session/select";
import { applyOrder, dragShiftFor, reorderList } from "../shell/spaces";
import { useRowReorder, useSavedOrder } from "../shell/useRowReorder";
import { strings } from "../strings";
import { NewSession, waitingAgent } from "./Sessions";

const t = strings.sessions;

/** Every session as a tab over the terminal, as a terminal application has them, after the way
 *  back to the list. What the line with the session's name had comes after the tabs. */
export function SessionTabs({ current, children }: { current: string; children?: ReactNode }) {
  const { snapshot } = useEvents();
  const [creating, setCreating] = useState(false);
  const links = useRef<(HTMLAnchorElement | null)[]>([]);
  const [savedOrder, saveOrder] = useSavedOrder("tab-order.sessions");
  const sorted = [...(snapshot?.sessions ?? [])].sort((a, b) => a.name.localeCompare(b.name));
  const sessions = applyOrder(sorted, (session) => session.name, savedOrder);
  // A tab is found as it was left: the window, the pane and the view it showed.
  const to = (name: string) => `${sessionPath(name)}${name === current ? "" : remembered(name)}`;
  // A new session most often belongs next to the one in front.
  const path = sessions.find((session) => session.name === current)?.windows.find((w) => w.active)?.panes.find((p) => p.active)?.path ?? "";

  const { drag, onItemPointerDown, consumeSuppressedClick } = useRowReorder({
    count: sessions.length,
    gap: 2,
    measure: () =>
      sessions.map((_, index) => {
        const rect = links.current[index]?.getBoundingClientRect();
        return rect ? { left: rect.left, width: rect.width } : { left: 0, width: 0 };
      }),
    onCommit: (from, toIndex) => saveOrder(reorderList(sessions.map((session) => session.name), from, toIndex)),
  });

  return (
    <>
    <header className="session-tabs">
      <Link className="head-btn" to="/sessions" aria-label={strings.session.toList} title={strings.session.toList}>
        ‹
      </Link>
      <div role="tablist" aria-label={t.title}>
        {sessions.map((session, index) => {
          const dragged = drag?.from === index;
          const shift = drag ? dragShiftFor(index, drag.from, drag.to, drag.step) : 0;
          return (
            <Link
              key={session.id}
              ref={(el) => {
                links.current[index] = el;
              }}
              role="tab"
              draggable={false}
              aria-selected={session.name === current}
              data-dragging={dragged || undefined}
              className="session-tab"
              to={to(session.name)}
              style={
                dragged
                  ? { transform: `translate3d(${drag!.dx}px, 0, 0)` }
                  : shift !== 0
                    ? { transform: `translate3d(${shift}px, 0, 0)` }
                    : undefined
              }
              onPointerDown={(event) => onItemPointerDown(index, event)}
              onClick={(event) => {
                if (consumeSuppressedClick()) event.preventDefault();
              }}
            >
              <span className="ellipsis">{session.name}</span>
              <WaitingDot agent={waitingAgent(session)} />
            </Link>
          );
        })}
        <button className="session-tab-new" aria-label={t.create} title={t.create} onClick={() => setCreating(true)}>
          +
        </button>
      </div>
      {children}
    </header>
    {/* Outside the row, which may be cut down to a thin edge with a mouse. */}
    {creating && <NewSession path={path} onClose={() => setCreating(false)} />}
    </>
  );
}
