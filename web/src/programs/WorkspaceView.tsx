import { useEffect, useLayoutEffect, useRef, useState, type FormEvent, type KeyboardEvent, type PointerEvent, type ReactNode } from "react";
import { useNavigate, useParams, useSearchParams } from "react-router-dom";
import { api } from "../api";
import { useEvents } from "../events-context";
import { Icon } from "../files/icons";
import { readPref, writePref } from "../prefs";
import { sessionPath } from "../session/select";
import { typesUnasked } from "../session/keyboard";
import { Front, Seen, useFront, useSeen } from "../shell/seen";
import { strings } from "../strings";
import { ActionSheet, Dialog } from "../ui/Dialog";
import { Tool } from "../ui/Tool";
import { AgentPane, AgentDialog } from "./AgentPane";
import { Alert, Back, CloseDialog, FavouriteDialog } from "./parts";
import { Screen } from "./Screen";
import { contents, DIVIDER_PX, doing, leftWidth, marked, placeIn, WIDE_PX, workspacePath, type Tab } from "./state";
import type { ProgramFavourite, ProgramsOverview, Workspace } from "./types";
import { reason, usePrograms, type Change } from "./usePrograms";
import { useLately, useStop } from "./useStop";
import { later } from "../later";
import "../session/session.css";
import "../shell/split.css";
import "./programs.css";

const Terminal = later(() => import("../session/Terminal"));
const WindowTiles = later(() => import("../session/WindowTiles"));

const t = strings.programs;
const TABS: Tab[] = ["terminal", "tool", "agent"];

/** One workspace: a terminal, the windows of the programs started in it, and an agent on both. */
export default function WorkspaceView() {
  const { id = "" } = useParams();
  const [params] = useSearchParams();
  const { data, failed, change } = usePrograms();
  const navigate = useNavigate();
  const workspace = data?.workspaces.find((one) => one.id === id);
  const name = params.get("name") ?? "";

  // The window is called by the name in its address.
  useEffect(() => {
    if (workspace && workspace.name !== name) navigate(workspacePath(workspace), { replace: true });
  }, [workspace, name, navigate]);

  if (data && workspace) return <Opened key={id} workspace={workspace} data={data} failed={failed} change={change} />;
  return (
    <Tool className="ws" title={name || t.title} lead={<Back />}>
      <div className="ws-note" role="status">
        <p>{data ? t.gone : failed ? t.unreachable : strings.loading}</p>
      </div>
    </Tool>
  );
}

/** How the screen of the workspace opened last was left, on this device. */
interface Left {
  id: string;
  tab: Tab;
  side: "terminal" | "agent";
  folded: "side" | "tool" | null;
}

type Asking = "menu" | "rename" | "close" | "end-agent" | "switch-agent" | "favourites" | "add-favourite";

function Opened({ workspace, data, failed, change }: { workspace: Workspace; data: ProgramsOverview; failed: boolean; change: Change }) {
  const { snapshot } = useEvents();
  const navigate = useNavigate();
  const front = useFront();
  const seen = useSeen();
  const address = `/api/programs/workspaces/${workspace.id}`;
  const [asking, setAsking] = useState<Asking | null>(null);

  const [left, setLeft] = useState<Left>(() => {
    const kept = readPref<Left | null>("programs.left", null);
    return kept?.id === workspace.id ? kept : { id: workspace.id, tab: "terminal", side: "terminal", folded: null };
  });
  const [stacked, setStacked] = useState(() => readPref("programs.stacked", false));
  const [ratio, setRatio] = useState(() => readPref("programs.ratio", 0.42));
  const leave = (next: Partial<Left>) => {
    const now = { ...left, ...next };
    setLeft(now);
    writePref("programs.left", now);
  };

  const body = useRef<HTMLDivElement>(null);
  const [width, setWidth] = useState(0);
  useLayoutEffect(() => {
    const element = body.current!;
    // A window put away has no width: it stays as it was, and nothing in it is told of a new size.
    const measure = () => element.clientWidth && setWidth(element.clientWidth);
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    return () => observer.disconnect();
  }, []);

  const wide = width >= WIDE_PX;
  const { folded } = left;
  const side = wide && folded !== "side";
  const both = wide && stacked;
  const shown: Record<Tab, boolean> = {
    terminal: wide ? side && (both || left.side === "terminal") : left.tab === "terminal",
    agent: wide ? side && (both || left.side === "agent") : left.tab === "agent",
    tool: wide ? folded !== "tool" : left.tab === "tool",
  };

  const now = contents(workspace, snapshot);
  const lastSeen = useRef<Partial<Record<Tab, string>>>({});
  const { seen: nowSeen, dots } = marked(lastSeen.current, now, seen ? shown : { terminal: false, tool: false, agent: false });
  useEffect(() => {
    lastSeen.current = nowSeen;
  });

  function show(tab: Tab) {
    if (!wide) return leave({ tab });
    if (tab === "tool") return leave({ folded: null });
    leave({ side: tab, folded: folded === "side" ? null : folded });
  }

  /** The terminal is where the owner goes on typing. */
  const terminal = useRef<HTMLDivElement>(null);
  function toTerminal() {
    show("terminal");
    if (typesUnasked()) setTimeout(() => terminal.current?.querySelector<HTMLElement>(".term-capture")?.focus({ preventScroll: true }));
  }

  const [problem, setProblem] = useState<{ at: "terminal" | "display"; text: string } | null>(null);
  const [starting, setStarting] = useState(false);
  async function act(at: "terminal" | "display") {
    if (starting) return;
    setStarting(true);
    setProblem(null);
    try {
      await change(() => api.post<Workspace>(`${address}/${at}`));
      if (at === "terminal") toTerminal();
    } catch (e) {
      setProblem({ at, text: reason(e) });
    } finally {
      setStarting(false);
    }
  }
  const newTerminal = (
    <button className="btn primary" disabled={starting} onClick={() => act("terminal")}>
      {t.newTerminal}
    </button>
  );

  const dot = (tab: Tab) => dots[tab] && <span className="dot ws-new" role="img" aria-label={t.changed} />;
  const names: Record<Tab, string> = { terminal: t.terminal, tool: t.tool, agent: t.agent };
  const tabs = wide ? TABS.filter((tab) => tab !== "tool") : TABS;
  const selected = wide ? left.side : left.tab;
  function moveTab(event: KeyboardEvent<HTMLDivElement>) {
    const step = event.key === "ArrowLeft" ? -1 : event.key === "ArrowRight" ? 1 : 0;
    if (!step && event.key !== "Home" && event.key !== "End") return;
    event.preventDefault();
    const index = event.key === "Home" ? 0 : event.key === "End" ? tabs.length - 1 : (tabs.indexOf(selected) + step + tabs.length) % tabs.length;
    show(tabs[index]);
    event.currentTarget.querySelectorAll("button")[index]?.focus();
  }
  const fold = (which: "side" | "tool", label: string) => (
    <button className="tb-btn icon" aria-label={label} title={label} data-fold={which} onClick={() => leave({ folded: which })}>
      <Icon.sidebar />
    </button>
  );

  const stop = useStop(workspace.id, change);
  const lately = useLately(workspace.control);
  const strip = (workspace.agent?.alive || workspace.control.paused || workspace.control.state !== "idle" || lately) && <Strip control={workspace.control} stop={stop} />;
  const stripOverTool = wide && shown.tool;

  const place = placeIn(snapshot, workspace.terminal);
  const { state, why } = workspace.display;
  const needsTerminal = state === "failed" && workspace.display.needs_terminal;
  const leftPx = leftWidth(ratio, width);

  return (
    <>
      <Tool
        className="ws"
        title={workspace.name}
        lead={<Back />}
        note={failed ? strings.reconnecting : workspace.folder}
        actions={
          <>
            {!shown.agent && !workspace.agent && workspace.terminal && (
              <button className="tb-btn" onClick={() => show("agent")} title="이 작업 공간에서 사용할 AI 선택">
                AI 연결
              </button>
            )}
            <button className="tb-btn" aria-label={t.favourites} title={t.favourites} onClick={() => setAsking("favourites")}>
              <Icon.star />
              <span className="ws-word">{t.favourites}</span>
            </button>
            <button className="tb-btn icon" aria-label={t.menu} title={t.menu} onClick={() => setAsking("menu")}>
              <Icon.more />
            </button>
          </>
        }
      >
        <div
          className="ws-body"
          ref={body}
          data-testid="workspace"
          data-wide={wide}
          data-folded={(wide && folded) || undefined}
          style={wide ? { gridTemplateColumns: folded === "side" ? "0 0 1fr" : folded === "tool" ? "1fr 0 0" : `${leftPx}px ${DIVIDER_PX}px 1fr` } : undefined}
        >
          <div className="ws-head" hidden={wide && !side}>
            {both ? (
              <b className="ws-title">{t.terminal}</b>
            ) : (
              <div className="ws-tabs" role="tablist" aria-label={workspace.name} onKeyDown={moveTab}>
                {tabs.map((tab) => (
                  <button key={tab} className="tab" role="tab" tabIndex={selected === tab ? 0 : -1} aria-selected={selected === tab} onClick={() => show(tab)}>
                    {names[tab]}
                    {dot(tab)}
                  </button>
                ))}
              </div>
            )}
            {wide && (
              <>
                <button
                  className="tb-btn icon"
                  aria-label={t.stack}
                  title={t.stack}
                  aria-pressed={stacked}
                  onClick={() => {
                    setStacked(!stacked);
                    writePref("programs.stacked", !stacked);
                  }}
                >
                  <Icon.rows />
                </button>
                {folded === "tool" ? (
                  <button className="tb-btn" title={t.showTool} onClick={() => leave({ folded: null })}>
                    <Icon.window />
                    {t.tool}
                    {dot("tool")}
                  </button>
                ) : (
                  fold("side", t.foldSide)
                )}
              </>
            )}
          </div>

          {strip && !stripOverTool && <div className="ws-strip-row">{strip}</div>}

          <div className="ws-side" data-stacked={both || undefined} hidden={!shown.terminal && !shown.agent}>
            <Part shown={shown.terminal} front={front} seen={seen}>
              <div className="ws-terminal" ref={terminal} data-testid="workspace-terminal">
                {workspace.terminal && state === "on" && why && (
                  <div className="ws-ended" role="status">
                    <span>{why}</span>
                    {newTerminal}
                    {problem?.at === "terminal" && <Alert text={problem.text} />}
                  </div>
                )}
                {workspace.terminal ? (
                  place && place.window.panes.length > 1 ? (
                    <WindowTiles key={place.window.id} window={place.window} />
                  ) : (
                    <Terminal key={workspace.terminal.pane} pane={workspace.terminal.pane} />
                  )
                ) : (
                  <div className="ws-note" role="status">
                    <p>{t.terminalClosed}</p>
                    <div className="ws-starters">
                      {newTerminal}
                      <button className="btn" onClick={() => setAsking("close")}>
                        {t.closeTitle}
                      </button>
                    </div>
                    {problem?.at === "terminal" && <Alert text={problem.text} />}
                  </div>
                )}
              </div>
            </Part>
            <Part shown={shown.agent} front={front} seen={seen}>
              <AgentPane workspace={workspace} agents={data.agents} change={change} onAsk={setAsking} onShow={show} />
            </Part>
          </div>

          <Divider hidden={!wide || folded !== null} at={leftPx} width={width} onMove={setRatio} />

          <div className="ws-tool" data-shown={shown.tool} style={wide && folded === "tool" ? { width: width - leftPx - DIVIDER_PX } : undefined}>
            <Screen
              workspace={workspace.id}
              on={state === "on"}
              shown={shown.tool}
              strip={stripOverTool && strip}
              off={
                state === "starting" ? (
                  <p>{t.displayStarting}</p>
                ) : (
                  <>
                    <p>{state === "failed" ? t.displayFailed : t.displayOff}</p>
                    {why && <p>{why}</p>}
                    {!data.xpra.available && data.xpra.install_hint && <p>{data.xpra.install_hint}</p>}
                    {data.xpra.available && (needsTerminal ? newTerminal : (
                      <button className="btn primary" disabled={starting} onClick={() => act("display")}>
                        {t.startDisplay}
                      </button>
                    ))}
                    {problem?.at === (needsTerminal ? "terminal" : "display") && problem.text !== why && <Alert text={problem.text} />}
                  </>
                )
              }
              empty={
                <>
                  <p>{t.emptyTool}</p>
                  {data.favourites.length > 0 && <Favourites address={address} favourites={data.favourites} change={change} onPut={toTerminal} />}
                </>
              }
            >
              {wide && folded === "side" && (
                <button className="tb-btn" title={t.showSide} onClick={() => leave({ folded: null })}>
                  <Icon.terminal />
                  {t.terminal}
                  {dot("terminal") || dot("agent")}
                </button>
              )}
              {wide && folded !== "side" && fold("tool", t.foldTool)}
            </Screen>
          </div>
        </div>
      </Tool>

      {asking === "menu" && (
        <ActionSheet label={t.menu} onClose={() => setAsking(null)}>
          <div className="sheet-title">{workspace.name}</div>
          <button onClick={() => setAsking("rename")}>{t.rename}</button>
          <TerminalAppButton workspace={workspace} onGo={() => setAsking(null)} />
          <button className="danger" onClick={() => setAsking("close")}>
            {t.closeTitle}
          </button>
        </ActionSheet>
      )}
      {asking === "rename" && <RenameDialog workspace={workspace} change={change} onClose={() => setAsking(null)} />}
      {(asking === "end-agent" || asking === "switch-agent") && (
        <AgentDialog workspace={workspace} agents={data.agents} switching={asking === "switch-agent"} change={change} onClose={() => setAsking(null)} />
      )}
      {asking === "close" && (
        <CloseDialog
          id={workspace.id}
          name={workspace.name}
          windows={workspace.windows}
          change={change}
          onClose={() => setAsking(null)}
          onClosed={() => navigate("/programs", { replace: true })}
        />
      )}
      {asking === "favourites" && (
        <Dialog title={t.favourites} onClose={() => setAsking(null)}>
          <p>{data.favourites.length ? t.putHint : t.noFavourites}</p>
          <Favourites
            address={address}
            favourites={data.favourites}
            change={change}
            removable
            onPut={() => {
              setAsking(null);
              toTerminal();
            }}
          />
          <div className="actions">
            <button className="btn" onClick={() => setAsking("add-favourite")}>
              {t.addFavourite}
            </button>
            <button className="btn" onClick={() => setAsking(null)}>
              {t.close}
            </button>
          </div>
        </Dialog>
      )}
      {asking === "add-favourite" && <FavouriteDialog favourite={{ id: null, name: "", line: "" }} change={change} onClose={() => setAsking("favourites")} />}
    </>
  );
}

/** One of the parts at the left. Out of sight it keeps its connection and leaves the keyboard alone. */
function Part({ shown, front, seen, children }: { shown: boolean; front: boolean; seen: boolean; children: ReactNode }) {
  return (
    <div className="ws-part" hidden={!shown}>
      <Front.Provider value={front && shown}>
        <Seen.Provider value={seen && shown}>{children}</Seen.Provider>
      </Front.Provider>
    </div>
  );
}

/** The line between the two sides. Only the line moves while it is dragged: the terminal and the
 *  programs take their new size once, when it is let go. */
function Divider({ hidden, at, width, onMove }: { hidden: boolean; at: number; width: number; onMove: (ratio: number) => void }) {
  const [drag, setDrag] = useState<{ from: number; to: number } | null>(null);
  const room = width - DIVIDER_PX;
  const move = (px: number) => {
    const ratio = leftWidth(px / room, width) / room;
    onMove(ratio);
    writePref("programs.ratio", ratio);
  };
  const by = drag ? leftWidth((at + drag.to - drag.from) / room, width) - at : 0;
  return (
    <div
      className="split-divider ws-divider"
      role="separator"
      aria-orientation="vertical"
      aria-label={t.divider}
      aria-valuenow={room > 0 ? Math.round((at / room) * 100) : 50}
      tabIndex={0}
      hidden={hidden}
      data-dragging={drag ? true : undefined}
      style={by ? { transform: `translateX(${by}px)` } : undefined}
      onPointerDown={(event: PointerEvent<HTMLDivElement>) => {
        event.currentTarget.setPointerCapture(event.pointerId);
        setDrag({ from: event.clientX, to: event.clientX });
      }}
      onPointerMove={(event) => drag && setDrag({ ...drag, to: event.clientX })}
      onPointerUp={() => {
        if (by) move(at + by);
        setDrag(null);
      }}
      onPointerCancel={() => setDrag(null)}
      onKeyDown={(event: KeyboardEvent) => {
        const step = event.key === "ArrowLeft" ? -0.02 : event.key === "ArrowRight" ? 0.02 : 0;
        if (step) move(at + step * room);
      }}
    />
  );
}

/** What the agent does with the programs, and the button that stops it. It stands there for as
 *  long as there is an agent, so that it is always at the same place. */
function Strip({ control, stop }: { control: Workspace["control"]; stop: ReturnType<typeof useStop> }) {
  const { asked, slow, error, pause } = stop;
  const text = error || (slow ? t.pauseSlow : asked === true && !control.paused ? t.pausing : asked === false && control.paused ? t.resuming : doing(control));
  return (
    <div className="ws-strip" data-state={control.paused ? "paused" : control.state} data-testid="agent-strip">
      <span role={error || slow ? "alert" : "status"} className={error || slow ? "bad" : undefined}>
        {text}
      </span>
      {control.paused && (
        <button className="btn" onClick={() => pause(false)}>
          {t.resume}
        </button>
      )}
      {(!control.paused || asked === false) && (
        <button className="btn ws-stop" onClick={() => pause(true)}>
          {t.pause}
        </button>
      )}
    </div>
  );
}

/** The favourites as buttons: each puts its line at the terminal's prompt, for the owner to send. */
function Favourites({ address, favourites, change, removable, onPut }: { address: string; favourites: ProgramFavourite[]; change: Change; removable?: boolean; onPut: () => void }) {
  const [problem, setProblem] = useState<{ id: number; text: string } | null>(null);
  // Pressed twice, a line would stand at the prompt twice.
  const [busy, setBusy] = useState(false);
  async function run(id: number, work: () => Promise<void>, done?: () => void) {
    setProblem(null);
    setBusy(true);
    try {
      await work();
      done?.();
    } catch (e) {
      setProblem({ id, text: reason(e) });
    }
    setBusy(false);
  }
  return (
    <ul className="ws-favourites">
      {favourites.map(({ id, name, line }) => (
        <li key={id}>
          <button className="btn" disabled={busy} title={line} aria-label={`${name} ${t.putHere}`} onClick={() => run(id, () => api.post(`${address}/line`, { line }), onPut)}>
            <b className="ellipsis">{name}</b>
            <span className="num ellipsis">{line}</span>
          </button>
          {removable && (
            <button className="btn icon" disabled={busy} aria-label={`${name} ${t.remove}`} title={t.remove} onClick={() => run(id, () => change(() => api.del(`/api/programs/favourites/${id}`)))}>
              <Icon.trash />
            </button>
          )}
          {problem?.id === id && <Alert text={problem.text} />}
        </li>
      ))}
    </ul>
  );
}

function TerminalAppButton({ workspace, onGo }: { workspace: Workspace; onGo: () => void }) {
  const navigate = useNavigate();
  const session = useEvents().snapshot?.sessions.find((one) => one.id === workspace.terminal?.session);
  if (!session) return null;
  return (
    <button
      onClick={() => {
        onGo();
        navigate(sessionPath(session.name));
      }}
    >
      {t.inTerminalApp}
    </button>
  );
}

function RenameDialog({ workspace, change, onClose }: { workspace: Workspace; change: Change; onClose: () => void }) {
  const [name, setName] = useState(workspace.name);
  const [error, setError] = useState("");
  async function save(event: FormEvent) {
    event.preventDefault();
    setError("");
    try {
      await change(() => api.patch<Workspace>(`/api/programs/workspaces/${workspace.id}`, { name: name.trim() }));
      onClose();
    } catch (e) {
      setError(reason(e));
    }
  }
  return (
    <Dialog title={t.rename} onClose={onClose}>
      <form onSubmit={save}>
        <label className="field">
          <span>{t.name}</span>
          <input value={name} onChange={(e) => setName(e.target.value)} autoFocus maxLength={64} required />
        </label>
        <Alert text={error} />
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
