import { useEffect, useRef, useState, type FormEvent } from "react";
import { Link, useNavigate } from "react-router-dom";
import { api, ApiError, idPath, type Pane, type Snapshot, type TmuxWindow } from "../api";
import { useEvents } from "../events-context";
import { readPref, removePref, writePref } from "../prefs";
import { PinTabs, usePinnedTabs } from "./PinTabs";
import { PaneRows } from "./PaneRows";
import { askNumbers } from "./useTmuxKeys";
import { pick, showsWhole, type Wanted } from "./select";
import { useDesktop } from "../shell/layout";
import { useWide } from "../shell/useWide";
import { strings } from "../strings";
import { ActionSheet, Dialog } from "../ui/Dialog";
import { measured } from "../ui/measured";
import "./session.css";
import { SessionTabs } from "../screens/SessionTabs";

// The terminal emulator is the heaviest part of the app; fetch it when a terminal is first shown.
import { folderUrl } from "../files/format";
import { later } from "../later";

const topHeight = measured("--top-height");

const Terminal = later(() => import("./Terminal"));
const WindowTiles = later(() => import("./WindowTiles"));
const Conversation = later(() => import("./Conversation"));

const t = strings.session;
/** How long after a tmux key the column follows what tmux shows in front. */
const FOLLOW_MS = 2500;

type Asking =
  | { kind: "session-menu" }
  | { kind: "window-menu"; window: TmuxWindow }
  | { kind: "rename"; window: TmuxWindow }
  | { kind: "close"; window: TmuxWindow }
  | { kind: "rename-session" }
  | { kind: "remove" };

/** What one column shows. Empty parts fall back to what was shown last, then to tmux's own choice. */
export interface Target {
  session: string;
  window?: string | null;
  pane?: string | null;
  view?: string | null;
}

interface Props {
  target: Target;
  onChange: (next: Target) => void;
  /** The second column on a wide screen: closes instead of going back, and leaves the remembered pane alone. */
  beside?: { onClose: () => void; native: boolean };
  /** Opens this column's pane in the second column. Absent where there is no second column. */
  onOpenBeside?: (target: Target) => void;
  /** A wide screen: the sessions as tabs, in place of the line with this session's name. */
  tabs?: boolean;
}

/** The pane the column would show, by the same rule the column itself uses. */
export function chosen(snapshot: Snapshot | null, target: Target) {
  const session = snapshot?.sessions.find((s) => s.name === target.session);
  const choice = session ? pick(session, target, readPref<Wanted>(`last.${target.session}`, {})) : null;
  return session && choice ? { session, ...choice, view: choice.pane.agent && target.view !== "term" ? ("chat" as const) : ("term" as const) } : null;
}

export function SessionPanel({ target, onChange, beside, onOpenBeside, tabs }: Props) {
  const name = target.session;
  const { snapshot } = useEvents();
  const navigate = useNavigate();
  const [asking, setAsking] = useState<Asking | null>(null);
  const [error, setError] = useState("");
  // Pinned, the tabs stay down above the terminal instead of waiting as an edge.
  const [pinned, togglePinned] = usePinnedTabs("terminal");

  const prefKey = `last.${name}`;
  const choice = chosen(snapshot, target);
  const session = choice?.session;
  const windowId = choice?.window.id;
  const paneId = choice?.pane.id;
  const isBeside = Boolean(beside);
  const windowed = useDesktop();
  const wide = useWide() || windowed;
  // A split window is shown as tmux lays it out, unless one pane was asked for. A pane with
  // an agent still opens as its conversation first.
  const split = choice ? choice.window.panes.length > 1 : false;
  const whole =
    choice && !beside?.native && (target.view === "whole" || !choice.pane.agent)
      ? showsWhole(choice.window, target, readPref<Wanted>(prefKey, {}), wide)
      : false;

  // After a tmux key ran a command, the column goes where tmux itself is now: the session's
  // active window, whole when it is split.
  const follow = useRef(0);
  const front = session?.windows.find((w) => w.active);
  const frontId = front?.id;
  const frontSplit = (front?.panes.length ?? 0) > 1;
  useEffect(() => {
    if (!frontId || Date.now() > follow.current) return;
    if (frontId !== windowId || frontSplit !== whole) onChange({ session: name, window: frontId, pane: undefined, view: frontSplit ? "whole" : "term" });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [snapshot]);

  useEffect(() => {
    if (!windowId || !paneId || isBeside) return;
    // What a split window showed is remembered only while looking at a split window.
    const before = readPref<Wanted>(prefKey, {});
    writePref(prefKey, { window: windowId, pane: paneId, whole: split ? whole : before.whole });
  }, [prefKey, windowId, paneId, isBeside, split, whole]);

  if (!snapshot) return null;
  if (!session || !choice) {
    return (
      <div className="gone" data-testid="column">
        <p>{t.gone}</p>
        {beside ? (
          <button className="btn primary" onClick={beside.onClose}>
            {t.closeBeside}
          </button>
        ) : (
          <Link className="btn primary" to="/sessions">
            {t.toList}
          </Link>
        )}
      </div>
    );
  }

  const { window, pane, view } = choice;

  function show(next: { w?: string; p?: string; view?: string }) {
    onChange({
      session: name,
      window: "w" in next ? next.w : target.window,
      pane: "p" in next ? next.p : target.pane,
      view: "view" in next ? next.view : target.view,
    });
  }

  /** A tmux key did something this column has to follow. */
  const onTmux = (did: "ran" | "panes") => {
    if (beside?.native) return;
    if (did === "ran") follow.current = Date.now() + FOLLOW_MS;
    else if (!whole && split) {
      askNumbers();
      show({ p: undefined, view: "whole" });
    }
  };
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

  const newWindow = () => {
    setAsking(null);
    return run(async () => {
      const made = await api.post<{ id: string }>(`/api/tmux/sessions/${idPath(session.id)}/windows`, { from_pane: pane.id });
      show({ w: made.id, p: undefined, view: undefined });
    });
  };

  const rows = (
    <PaneRows
      session={session}
      window={window}
      pane={pane}
      whole={whole}
      onWhole={() => show({ p: undefined, view: "whole" })}
      onPick={onPick}
      onNewWindow={newWindow}
      onWindowMenu={(w) => setAsking({ kind: "window-menu", window: w })}
    />
  );

  return (
    <div className={tabs && !pinned ? "session tabs-by-edge" : "session"} data-testid="column" data-pane={pane?.id}>
      {tabs ? (
        <SessionTabs current={name}>
          <PinTabs pinned={pinned} toggle={togglePinned} />
          {pane.agent && (
            <div className="seg" role="group" aria-label={t.view}>
              <button aria-pressed={view === "chat" && !whole} onClick={() => show({ view: undefined })}>
                {t.chat}
              </button>
              <button aria-pressed={view === "term" && !whole} onClick={() => show({ view: "term" })}>
                {t.terminal}
              </button>
            </div>
          )}
          <button className="head-btn" aria-label={t.menu} onClick={() => setAsking({ kind: "session-menu" })}>
            ⋯
          </button>
        </SessionTabs>
      ) : (
        <div className="session-top" ref={topHeight}>
          <header className="session-head">
            {beside ? (
              <button className="head-btn" aria-label={t.closeBeside} onClick={beside.onClose}>
                ×
              </button>
            ) : (
              <Link className="head-btn" to="/sessions" aria-label={t.back}>
                ‹
              </Link>
            )}
            <h1 className="ellipsis">{session.name}</h1>
            {pane.agent && (
              <div className="seg" role="group" aria-label={t.view}>
                <button aria-pressed={view === "chat" && !whole} onClick={() => show({ view: undefined })}>
                  {t.chat}
                </button>
                <button aria-pressed={view === "term" && !whole} onClick={() => show({ view: "term" })}>
                  {t.terminal}
                </button>
              </div>
            )}
            <button className="head-btn" aria-label={t.menu} onClick={() => setAsking({ kind: "session-menu" })}>
              ⋯
            </button>
          </header>
          {rows}
        </div>
      )}
      {tabs && rows}
      <div className="session-body">
        {whole ? (
          <WindowTiles key={window.id} window={window} onTmux={onTmux} />
        ) : view === "chat" ? (
          <Conversation
            key={pane.id}
            background={pane.agent?.background ?? 0}
            pane={pane.id}
            kind={pane.agent?.kind}
            sessionId={pane.agent?.session_id}
            processId={pane.agent?.process_id}
            state={pane.agent?.state ?? null}
            onOpenTerminal={() => show({ view: "term" })}
          />
        ) : (
          <>
            {beside?.native && <div className="native-note">{t.nativeNote}</div>}
            <Terminal key={pane.id} pane={pane.id} agent={pane.agent?.kind === "claude"} mode={beside?.native ? "native" : undefined} onTmux={onTmux} />
          </>
        )}
      </div>

      {!asking && error && (
        <Dialog title={t.newWindow} onClose={close}>
          <Alert text={error} />
          <div className="actions">
            <button className="btn" onClick={close}>
              {strings.notices.close}
            </button>
          </div>
        </Dialog>
      )}
      {asking?.kind === "session-menu" && (
        <ActionSheet label={t.menu} onClose={close}>
          <div className="sheet-title">{session.name}</div>
          <button onClick={newWindow}>{t.newWindow}</button>
          <button
            onClick={() => {
              setAsking(null);
              navigate(folderUrl(pane.path));
            }}
          >
            {t.openFolder}
          </button>
          {onOpenBeside && (
            <button
              onClick={() => {
                onOpenBeside({ session: name, window: window.id, pane: pane.id, view: target.view });
                close();
              }}
            >
              {t.openBeside}
            </button>
          )}
          <button onClick={() => setAsking({ kind: "rename-session" })}>{t.renameSession}</button>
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
          title={t.rename}
          label={t.windowName}
          now={asking.window.name}
          error={error}
          onClose={close}
          onSave={(next) => run(() => api.patch(`/api/tmux/windows/${idPath(asking.window.id)}`, { name: next }))}
        />
      )}
      {asking?.kind === "rename-session" && (
        <RenameDialog
          title={t.renameSession}
          label={t.sessionName}
          now={session.name}
          error={error}
          onClose={close}
          onSave={(next) => run(() => api.patch(`/api/tmux/sessions/${idPath(session.id)}`, { name: next }))}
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
                  if (beside) beside.onClose();
                  else navigate("/sessions", { replace: true });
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

interface Renaming {
  title: string;
  label: string;
  now: string;
  error: string;
  onClose: () => void;
  onSave: (name: string) => void;
}

function RenameDialog({ title, label, now, error, onClose, onSave }: Renaming) {
  const [name, setName] = useState(now);
  const submit = (event: FormEvent) => {
    event.preventDefault();
    onSave(name);
  };
  return (
    <Dialog title={title} onClose={onClose}>
      <form onSubmit={submit}>
        <label className="field">
          <span>{label}</span>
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
