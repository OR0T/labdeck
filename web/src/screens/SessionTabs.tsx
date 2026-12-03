import { useState, type ReactNode } from "react";
import { Link } from "react-router-dom";
import { useEvents } from "../events-context";
import { WaitingDot } from "../session/Dot";
import { remembered } from "../session/remembered";
import { sessionPath } from "../session/select";
import { strings } from "../strings";
import { NewSession, waitingAgent } from "./Sessions";

const t = strings.sessions;

/** Every session as a tab over the terminal, as a terminal application has them, after the way
 *  back to the list. What the line with the session's name had comes after the tabs. */
export function SessionTabs({ current, children }: { current: string; children?: ReactNode }) {
  const { snapshot } = useEvents();
  const [creating, setCreating] = useState(false);
  const sessions = [...(snapshot?.sessions ?? [])].sort((a, b) => a.name.localeCompare(b.name));
  // A tab is found as it was left: the window, the pane and the view it showed.
  const to = (name: string) => `${sessionPath(name)}${name === current ? "" : remembered(name)}`;
  // A new session most often belongs next to the one in front.
  const path = sessions.find((session) => session.name === current)?.windows.find((w) => w.active)?.panes.find((p) => p.active)?.path ?? "";

  return (
    <>
    <header className="session-tabs">
      <Link className="head-btn" to="/sessions" aria-label={strings.session.toList} title={strings.session.toList}>
        ‹
      </Link>
      <div role="tablist" aria-label={t.title}>
        {sessions.map((session) => (
          <Link key={session.id} role="tab" aria-selected={session.name === current} className="session-tab" to={to(session.name)}>
            <span className="ellipsis">{session.name}</span>
            <WaitingDot agent={waitingAgent(session)} />
          </Link>
        ))}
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
