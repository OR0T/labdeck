import { lazy, Suspense, useEffect, useState, type FormEvent } from "react";
import { Link, useNavigate, useParams, useSearchParams } from "react-router-dom";
import { api, ApiError, idPath, type Pane, type TmuxWindow } from "../api";
import { useEvents } from "../events-context";
import { readPref, removePref, writePref } from "../prefs";
import { PaneRows } from "../session/PaneRows";
import { pick, type Wanted } from "../session/select";
import { strings } from "../strings";
import { ActionSheet, Dialog } from "../ui/Dialog";
import "../session/session.css";

// The terminal emulator is the heaviest part of the app; fetch it when a terminal is first shown.
const Terminal = lazy(() => import("../session/Terminal"));
const Conversation = lazy(() => import("../session/Conversation"));

const t = strings.session;

type Asking =
  | { kind: "session-menu" }
  | { kind: "window-menu"; window: TmuxWindow }
  | { kind: "rename"; window: TmuxWindow }
  | { kind: "close"; window: TmuxWindow }
  | { kind: "remove" };

export default function SessionView() {
  const { session: name = "" } = useParams();
  const [params, setParams] = useSearchParams();
  const { snapshot } = useEvents();
  const navigate = useNavigate();
  const [asking, setAsking] = useState<Asking | null>(null);
  const [error, setError] = useState("");

  const session = snapshot?.sessions.find((s) => s.name === name);
  const prefKey = `last.${name}`;
  const choice = session ? pick(session, { window: params.get("w"), pane: params.get("p") }, readPref<Wanted>(prefKey, {})) : null;
  const windowId = choice?.window.id;
  const paneId = choice?.pane.id;

  useEffect(() => {
    if (windowId && paneId) writePref(prefKey, { window: windowId, pane: paneId });
  }, [prefKey, windowId, paneId]);

  if (!snapshot) return null;
  if (!session || !choice) {
    return (
      <div className="gone">
        <p>{t.gone}</p>
        <Link className="btn primary" to="/sessions">
          {t.toList}
        </Link>
      </div>
    );
  }

  const { window, pane } = choice;
  const view = pane.agent && params.get("view") !== "term" ? "chat" : "term";

  function show(next: { w?: string; p?: string; view?: string }) {
    const query = new URLSearchParams(params);
    for (const [key, value] of Object.entries(next)) {
      if (value) query.set(key, value);
      else query.delete(key);
    }
    setParams(query, { replace: true });
  }

  const onPick = (w: TmuxWindow, p?: Pane) => show({ w: w.id, p: p?.id, view: undefined });
  const close = () => {
    setAsking(null);
    setError("");
  };

  async function run(action: () => Promise<void>) {
    try {
      await action();
      close();
    } catch (e) {
      setError(e instanceof ApiError ? e.message : String(e));
    }
  }

  const newWindow = () =>
    run(async () => {
      const made = await api.post<{ id: string }>(`/api/tmux/sessions/${idPath(session.id)}/windows`, { from_pane: pane.id });
      show({ w: made.id, p: undefined, view: undefined });
    });

  return (
    <div className="session">
      <header className="session-head">
        <Link className="head-btn" to="/sessions" aria-label={t.back}>
          ‹
        </Link>
        <h1 className="ellipsis">{session.name}</h1>
        {pane.agent && (
          <div className="seg" role="group" aria-label={t.view}>
            <button aria-pressed={view === "chat"} onClick={() => show({ view: undefined })}>
              {t.chat}
            </button>
            <button aria-pressed={view === "term"} onClick={() => show({ view: "term" })}>
              {t.terminal}
            </button>
          </div>
        )}
        <button className="head-btn" aria-label={t.menu} onClick={() => setAsking({ kind: "session-menu" })}>
          ⋯
        </button>
      </header>
      <PaneRows
        session={session}
        window={window}
        pane={pane}
        onPick={onPick}
        onNewWindow={newWindow}
        onWindowMenu={(w) => setAsking({ kind: "window-menu", window: w })}
      />
      <div className="session-body">
        {view === "chat" ? (
          <Suspense fallback={null}>
            <Conversation key={pane.id} pane={pane.id} state={pane.agent?.state ?? null} onOpenTerminal={() => show({ view: "term" })} />
          </Suspense>
        ) : (
          <Suspense fallback={null}>
            <Terminal key={pane.id} pane={pane.id} />
          </Suspense>
        )}
      </div>

      {asking?.kind === "session-menu" && (
        <ActionSheet label={t.menu} onClose={close}>
          <div className="sheet-title">{session.name}</div>
          <button onClick={newWindow}>{t.newWindow}</button>
          <button className="danger" onClick={() => setAsking({ kind: "remove" })}>
            {t.remove}
          </button>
        </ActionSheet>
      )}
      {asking?.kind === "window-menu" && (
        <ActionSheet label={asking.window.name} onClose={close}>
          <div className="sheet-title">{asking.window.name}</div>
          <button onClick={() => setAsking({ kind: "rename", window: asking.window })}>{t.rename}</button>
          <button className="danger" onClick={() => setAsking({ kind: "close", window: asking.window })}>
            {t.close}
          </button>
        </ActionSheet>
      )}
      {asking?.kind === "rename" && (
        <RenameDialog
          window={asking.window}
          error={error}
          onClose={close}
          onSave={(next) => run(() => api.patch(`/api/tmux/windows/${idPath(asking.window.id)}`, { name: next }))}
        />
      )}
      {asking?.kind === "close" && (
        <Dialog title={t.close} onClose={close}>
          <p>{t.closeAsk(asking.window.name)}</p>
          {error && <Alert text={error} />}
          <div className="actions">
            <button className="btn" onClick={close}>
              {strings.common.cancel}
            </button>
            <button className="btn danger" onClick={() => run(() => api.del(`/api/tmux/windows/${idPath(asking.window.id)}`))}>
              {t.close}
            </button>
          </div>
        </Dialog>
      )}
      {asking?.kind === "remove" && (
        <Dialog title={t.remove} onClose={close}>
          <p>{t.removeAsk(session.name)}</p>
          {error && <Alert text={error} />}
          <div className="actions">
            <button className="btn" onClick={close}>
              {strings.common.cancel}
            </button>
            <button
              className="btn danger"
              onClick={() =>
                run(async () => {
                  await api.del(`/api/tmux/sessions/${idPath(session.id)}`);
                  removePref(prefKey);
                  navigate("/sessions", { replace: true });
                })
              }
            >
              {t.removeYes}
            </button>
          </div>
        </Dialog>
      )}
    </div>
  );
}

function Alert({ text }: { text: string }) {
  return (
    <div className="notice bad" role="alert">
      {text}
    </div>
  );
}

function RenameDialog({ window, error, onClose, onSave }: { window: TmuxWindow; error: string; onClose: () => void; onSave: (name: string) => void }) {
  const [name, setName] = useState(window.name);
  const submit = (event: FormEvent) => {
    event.preventDefault();
    onSave(name);
  };
  return (
    <Dialog title={t.rename} onClose={onClose}>
      <form onSubmit={submit}>
        <label className="field">
          <span>{t.windowName}</span>
          <input value={name} onChange={(e) => setName(e.target.value)} autoFocus autoCapitalize="off" autoCorrect="off" spellCheck={false} />
        </label>
        {error && <Alert text={error} />}
        <div className="actions">
          <button type="button" className="btn" onClick={onClose}>
            {strings.common.cancel}
          </button>
          <button className="btn primary">{strings.common.save}</button>
        </div>
      </form>
    </Dialog>
  );
}
