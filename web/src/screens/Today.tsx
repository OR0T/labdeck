import { useContext } from "react";
import { Link } from "react-router-dom";
import { useEvents } from "../events-context";
import { HostContext } from "../host";
import { WaitingDot } from "../session/Dot";
import { agentPlaces, isWaiting, sessionPath, type AgentPlace } from "../session/select";
import { useWide } from "../shell/useWide";
import { strings } from "../strings";
import { ago } from "../time";
import { SessionRow } from "./Sessions";
import "../session/session.css";
import "./screens.css";

const t = strings.today;
const DAY = 86400;

export default function Today() {
  // On wide screens the sidebar already has the settings link.
  const wide = useWide();
  const host = useContext(HostContext);
  const { snapshot } = useEvents();
  const sessions = snapshot?.sessions ?? [];
  const now = Date.now() / 1000;
  const places = agentPlaces(sessions).sort((a, b) => b.agent.since - a.agent.since);
  const waiting = places.filter((p) => isWaiting(p.agent));
  const finished = places.filter((p) => p.agent.state === "done" && now - p.agent.since < DAY);
  const recent = [...sessions].sort((a, b) => b.activity - a.activity).slice(0, 5);
  const today = new Date();
  const date = t.date(today.getMonth() + 1, today.getDate(), t.weekdays[today.getDay()]);

  return (
    <div className="page">
      <header className="page-head">
        <div>
          <div className="eyebrow">{host ? `${date} · ${host}` : date}</div>
          <h1>{t.title}</h1>
        </div>
        {!wide && (
          <Link className="btn" to="/settings">
            {strings.nav.settings}
          </Link>
        )}
      </header>

      {waiting.length > 0 && (
        <section aria-label={t.waiting}>
          <p className="group-label">{t.waiting}</p>
          <div className="group">
            {waiting.map((place) => (
              <AgentCard key={place.pane.id} place={place} action />
            ))}
          </div>
        </section>
      )}
      {finished.length > 0 && (
        <section aria-label={t.finished}>
          <p className="group-label">{t.finished}</p>
          <div className="group">
            {finished.map((place) => (
              <AgentCard key={place.pane.id} place={place} />
            ))}
          </div>
        </section>
      )}
      {recent.length > 0 && (
        <section aria-label={t.recent}>
          <p className="group-label">{t.recent}</p>
          <div className="group dense">
            {recent.map((session) => (
              <SessionRow key={session.id} session={session} />
            ))}
          </div>
        </section>
      )}
      {snapshot && waiting.length + finished.length + recent.length === 0 && (
        <div className="empty-state">
          <p>{t.empty}</p>
          <Link className="btn primary" to="/sessions">
            {t.toSessions}
          </Link>
        </div>
      )}
    </div>
  );
}

function AgentCard({ place, action }: { place: AgentPlace; action?: boolean }) {
  const { session, window, pane, agent } = place;
  return (
    <Link className="agent-card" to={sessionPath(session.name, window.id, pane.id)}>
      <div className="top">
        <WaitingDot agent={agent} />
        <span className="title ellipsis">{session.name}</span>
        {session.windows.length > 1 && <span className="muted ellipsis">{window.name}</span>}
        <span className="num meta when">{ago(agent.since)}</span>
      </div>
      {agent.summary && <div className="summary">{agent.summary}</div>}
      {action && (
        <div className="foot">
          <span className="btn primary">{t.answer}</span>
        </div>
      )}
    </Link>
  );
}
