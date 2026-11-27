import { useContext, useEffect, useRef, useState, type ReactNode } from "react";
import { Link, useNavigate } from "react-router-dom";
import { useEvents } from "../events-context";
import { WaitingDot } from "../session/Dot";
import { remembered } from "../session/remembered";
import { sessionPath } from "../session/select";
import { FrontContext, tabKey } from "../shell/front";
import { strings } from "../strings";
import { NewSession, waitingAgent } from "./Sessions";

const t = strings.sessions;

/** Every session as a tab over the terminal, as a terminal application has them. What the line
 *  with the session's name had comes after the tabs. */
export function SessionTabs({ current, children }: { current: string; children?: ReactNode }) {
  const { snapshot } = useEvents();
  const [creating, setCreating] = useState(false);
  const navigate = useNavigate();
  const front = useContext(FrontContext);
  const sessions = [...(snapshot?.sessions ?? [])].sort((a, b) => a.name.localeCompare(b.name));
  // A tab is found as it was left: the window, the pane and the view it showed.
  const to = (name: string) => `${sessionPath(name)}${name === current ? "" : remembered(name)}`;
  // A new session most often belongs next to the one in front.
  const path = sessions.find((session) => session.name === current)?.windows.find((w) => w.active)?.panes.find((p) => p.active)?.path ?? "";

  const names = useRef<string[]>([]);
  names.current = sessions.map((session) => session.name);
  useEffect(() => {
    if (!front) return;
    const key = (event: KeyboardEvent) => {
      const name = names.current[tabKey(event) - 1];
      if (!name) return;
      event.preventDefault();
      event.stopPropagation();
      navigate(`${sessionPath(name)}${remembered(name)}`);
    };
    window.addEventListener("keydown", key, true);
    return () => window.removeEventListener("keydown", key, true);
  }, [front, navigate]);

  return (
    <header className="session-tabs">
      <div role="tablist" aria-label={t.title}>
        {sessions.map((session, index) => (
          <Link key={session.id} role="tab" aria-selected={session.name === current} className="session-tab" title={index < 9 ? `⌘${index + 1}` : undefined} to={to(session.name)}>
            <span className="ellipsis">{session.name}</span>
            <WaitingDot agent={waitingAgent(session)} />
          </Link>
        ))}
        <button className="session-tab-new" aria-label={t.create} title={t.create} onClick={() => setCreating(true)}>
          +
        </button>
      </div>
      {children}
      {creating && <NewSession path={path} onClose={() => setCreating(false)} />}
    </header>
  );
}
