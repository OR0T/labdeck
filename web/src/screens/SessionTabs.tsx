import { useState } from "react";
import { Link } from "react-router-dom";
import { useEvents } from "../events-context";
import { WaitingDot } from "../session/Dot";
import { sessionPath } from "../session/select";
import { strings } from "../strings";
import { NewSession, waitingAgent } from "./Sessions";

const t = strings.sessions;

/** Every session as a tab over the terminal, as a terminal application has them. */
export function SessionTabs({ current }: { current: string }) {
  const { snapshot } = useEvents();
  const [creating, setCreating] = useState(false);
  const sessions = [...(snapshot?.sessions ?? [])].sort((a, b) => a.name.localeCompare(b.name));
  // A new session most often belongs next to the one in front.
  const path = sessions.find((session) => session.name === current)?.windows.find((w) => w.active)?.panes.find((p) => p.active)?.path ?? "";
  return (
    <div className="session-tabs">
      <div role="tablist" aria-label={t.title}>
        {sessions.map((session) => (
          <Link key={session.id} role="tab" aria-selected={session.name === current} className="session-tab" to={sessionPath(session.name)}>
            <span className="ellipsis">{session.name}</span>
            <WaitingDot agent={waitingAgent(session)} />
          </Link>
        ))}
        <button className="session-tab-new" aria-label={t.create} title={t.create} onClick={() => setCreating(true)}>
          +
        </button>
      </div>
      {creating && <NewSession path={path} onClose={() => setCreating(false)} />}
    </div>
  );
}
