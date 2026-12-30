import { useRef, useState, type FormEvent } from "react";
import { Link, useNavigate } from "react-router-dom";
import { api, ApiError, type Agent, type Session } from "../api";
import { useEvents } from "../events-context";
import { Welcome } from "../guide/Welcome";
import { WaitingDot } from "../session/Dot";
import { isWaiting, sessionPath } from "../session/select";
import { strings } from "../strings";
import { ago } from "../time";
import { Dialog } from "../ui/Dialog";
import { Tool } from "../ui/Tool";
import "../session/session.css";
import "./screens.css";

const t = strings.sessions;

function waitingPlace(session: Session) {
  for (const window of session.windows) for (const pane of window.panes) if (isWaiting(pane.agent)) return { window, pane };
  return null;
}

export function waitingAgent(session: Session) {
  return waitingPlace(session)?.pane.agent ?? null;
}

/** Which agent a session's row shows: one waiting first, else the one in the pane last looked at, else the latest. */
export function sessionAgent(session: Session, waiting = waitingPlace(session)): Agent | null {
  if (waiting) return waiting.pane.agent;
  const active = session.windows.find((w) => w.active)?.panes.find((p) => p.active)?.agent;
  if (active) return active;
  let latest: Agent | null = null;
  for (const window of session.windows) for (const pane of window.panes) if (pane.agent && (!latest || pane.agent.since > latest.since)) latest = pane.agent;
  return latest;
}

export function SessionRow({ session }: { session: Session }) {
  const waiting = waitingPlace(session);
  const agent = sessionAgent(session, waiting);
  const to = sessionPath(session.name, waiting?.window.id, waiting?.pane.id);
  return (
    <Link className={agent ? "dense-row with-agent" : "dense-row"} data-testid="session-row" to={to}>
      <span className="row-top">
        <span className="name ellipsis">{session.name}</span>
        <WaitingDot agent={agent} />
        {agent ? (
          <span className={`meta state ${agent.state}`}>{strings.agentName[agent.kind]} · {strings.state[agent.state]}</span>
        ) : (
          <span className="num meta">{t.windows(session.windows.length)}</span>
        )}
        <span className="num meta when">{ago(session.activity)}</span>
      </span>
      {agent?.summary && <span className="row-line ellipsis">{agent.summary}</span>}
    </Link>
  );
}

export default function Sessions() {
  const { snapshot } = useEvents();
  const newSession = useRef<HTMLButtonElement>(null);
  const [query, setQuery] = useState("");
  const [creating, setCreating] = useState(false);
  const sessions = snapshot?.sessions ?? [];
  const needle = query.trim().toLowerCase();
  const shown = sessions.filter((s) => s.name.toLowerCase().includes(needle)).sort((a, b) => b.activity - a.activity);
  // Reuse the sorted rows unless a filter hid the most recent session.
  const last = !needle ? shown[0] : sessions.reduce<Session | undefined>((a, b) => !a || b.activity > a.activity ? b : a, undefined);
  const lastPath = last?.windows.find((w) => w.active)?.panes.find((p) => p.active)?.path ?? "";

  return (
    <>
      <Tool
        title={t.title}
        actions={
          <>
            <input className="tool-search" type="search" aria-label={t.search} placeholder={t.search} value={query} onChange={(e) => setQuery(e.target.value)} />
            <button className="btn primary" ref={newSession} onClick={() => setCreating(true)}>
              {t.create}
            </button>
          </>
        }
      >
      {!needle && <Welcome after={newSession} />}
      {snapshot && shown.length === 0 ? (
        <p className="empty-note">{sessions.length === 0 ? t.none : t.noMatch}</p>
      ) : (
        <div className="group dense">
          {shown.map((session) => (
            <SessionRow key={session.id} session={session} />
          ))}
        </div>
      )}
      </Tool>
      {creating && <NewSession path={lastPath} onClose={() => setCreating(false)} />}
    </>
  );
}

export function NewSession({ path: startPath, onClose }: { path: string; onClose: () => void }) {
  const [name, setName] = useState("");
  const [path, setPath] = useState(startPath);
  const [error, setError] = useState("");
  const navigate = useNavigate();

  async function submit(event: FormEvent) {
    event.preventDefault();
    setError("");
    try {
      await api.post("/api/tmux/sessions", { name, path });
      onClose();
      navigate(sessionPath(name));
    } catch (e) {
      setError(e instanceof ApiError ? e.message : String(e));
    }
  }

  return (
    <Dialog title={t.create} onClose={onClose}>
      <form onSubmit={submit}>
        <label className="field">
          <span>{t.name}</span>
          <input value={name} onChange={(e) => setName(e.target.value)} autoFocus autoCapitalize="off" autoCorrect="off" spellCheck={false} required />
        </label>
        <label className="field">
          <span>{t.path}</span>
          <input
            className="num"
            value={path}
            onChange={(e) => setPath(e.target.value)}
            placeholder={t.pathHint}
            autoCapitalize="off"
            autoCorrect="off"
            spellCheck={false}
          />
        </label>
        {error && (
          <div className="notice bad" role="alert">
            {error}
          </div>
        )}
        <div className="actions">
          <button type="button" className="btn" onClick={onClose}>
            {strings.common.cancel}
          </button>
          <button className="btn primary">{t.make}</button>
        </div>
      </form>
    </Dialog>
  );
}
