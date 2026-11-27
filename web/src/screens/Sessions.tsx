import { useState, type FormEvent } from "react";
import { Link, useNavigate } from "react-router-dom";
import { api, ApiError, type Session } from "../api";
import { useEvents } from "../events-context";
import { WaitingDot } from "../session/Dot";
import { isWaiting, sessionPath } from "../session/select";
import { strings } from "../strings";
import { ago } from "../time";
import { Dialog } from "../ui/Dialog";
import "../session/session.css";
import "./screens.css";

const t = strings.sessions;

export function waitingAgent(session: Session) {
  for (const window of session.windows) for (const pane of window.panes) if (isWaiting(pane.agent)) return pane.agent;
  return null;
}

export function SessionRow({ session }: { session: Session }) {
  return (
    <Link className="dense-row" data-testid="session-row" to={sessionPath(session.name)}>
      <span className="name ellipsis">{session.name}</span>
      <WaitingDot agent={waitingAgent(session)} />
      <span className="num meta">{t.windows(session.windows.length)}</span>
      <span className="num meta when">{ago(session.activity)}</span>
    </Link>
  );
}

export default function Sessions() {
  const { snapshot } = useEvents();
  const [query, setQuery] = useState("");
  const [creating, setCreating] = useState(false);
  const sessions = snapshot?.sessions ?? [];
  const needle = query.trim().toLowerCase();
  const shown = sessions.filter((s) => s.name.toLowerCase().includes(needle)).sort((a, b) => b.activity - a.activity);
  // A new session most often belongs next to the one worked in last.
  const lastPath = [...sessions].sort((a, b) => b.activity - a.activity)[0]?.windows.find((w) => w.active)?.panes.find((p) => p.active)?.path ?? "";

  return (
    <div className="page">
      <header className="page-head">
        <h1>{t.title}</h1>
        <button className="btn primary" onClick={() => setCreating(true)}>
          {t.create}
        </button>
      </header>
      <input className="search" type="search" aria-label={t.search} placeholder={t.search} value={query} onChange={(e) => setQuery(e.target.value)} />
      {snapshot && shown.length === 0 ? (
        <p className="empty-note">{sessions.length === 0 ? t.none : t.noMatch}</p>
      ) : (
        <div className="group dense">
          {shown.map((session) => (
            <SessionRow key={session.id} session={session} />
          ))}
        </div>
      )}
      {creating && <NewSession path={lastPath} onClose={() => setCreating(false)} />}
    </div>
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
            required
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
