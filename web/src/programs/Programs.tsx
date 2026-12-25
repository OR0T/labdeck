import { useState } from "react";
import { useNavigate } from "react-router-dom";
import { api } from "../api";
import { useEvents } from "../events-context";
import { Icon } from "../files/icons";
import { strings } from "../strings";
import { ago } from "../time";
import { Tool } from "../ui/Tool";
import { formatMemory } from "./args";
import { Alert, CloseDialog, FavouriteDialog, type Draft } from "./parts";
import { agentState, openTitles, workspacePath } from "./state";
import type { WindowInfo, Workspace } from "./types";
import { reason, usePrograms } from "./usePrograms";
import "./programs.css";

const t = strings.programs;
const PARTS = [
  { id: "running", label: t.workspaces, icon: <Icon.window /> },
  { id: "favourites", label: t.favourites, icon: <Icon.star /> },
];

const titles = (windows: WindowInfo[]) => openTitles(windows).join(" · ") || t.noWindows;

/** The workspaces there are, a button for a new one, and the favourites that start one. */
export default function Programs() {
  const navigate = useNavigate();
  const { snapshot } = useEvents();
  const { data, setData, failed, change } = usePrograms();
  /** What went wrong, and at which button: the new workspace's, or a favourite's. */
  const [problem, setProblem] = useState<{ at: number | null; text: string } | null>(null);
  const [making, setMaking] = useState(false);
  const [closing, setClosing] = useState<{ id: string; name: string; windows: WindowInfo[] } | null>(null);
  const [editing, setEditing] = useState<Draft | null>(null);

  async function run(at: number | null, work: () => Promise<unknown>) {
    setProblem(null);
    try {
      await work();
    } catch (e) {
      setProblem({ at, text: reason(e) });
    }
  }

  const make = (at: number | null, line?: string) =>
    run(at, async () => {
      setMaking(true);
      try {
        navigate(workspacePath(await change(() => api.post<Workspace>("/api/programs/workspaces", { line }))));
      } finally {
        setMaking(false);
      }
    });

  function moveFavourite(index: number, delta: -1 | 1) {
    if (!data) return;
    const list = [...data.favourites];
    const target = index + delta;
    if (target < 0 || target >= list.length) return;
    [list[index], list[target]] = [list[target], list[index]];
    setData({ ...data, favourites: list });
    void run(list[target].id, () => change(() => api.post("/api/programs/favourites/reorder", { ids: list.map((f) => f.id) })));
  }

  const old = data?.old_session;

  return (
    <>
      <Tool
        title={t.title}
        parts={PARTS}
        actions={
          data && (
            <button className="btn primary" disabled={making} onClick={() => make(null)}>
              {making ? t.making : t.newWorkspace}
            </button>
          )
        }
      >
        {failed && <Alert text={t.unreachable} />}
        {problem?.at === null && <Alert text={problem.text} />}

        {data && !data.xpra.available && (
          <>
            <p className="group-label">{t.unavailableTitle}</p>
            <div className="group prog-unavailable" role="alert" data-testid="xpra-unavailable">
              <strong>{data.xpra.reason}</strong>
              {data.xpra.install_hint && <span className="muted">{data.xpra.install_hint}</span>}
              <code>{"micromamba create -n xpra -c conda-forge xpra=6.2.2\n# ~/.config/labdeck/config.toml\nxpra = \"~/workspace/tools/micromamba/envs/xpra/bin/xpra\""}</code>
            </div>
          </>
        )}

        {data && (
          <>
            <p className="group-label" data-part="running">
              {t.workspaces}
            </p>
            <div className="group">
              {data.workspaces.length === 0 && (
                <div className="row">
                  <span className="muted">{t.noWorkspaces}</span>
                </div>
              )}
              {data.workspaces.map((workspace) => {
                const { state, why } = workspace.display;
                return (
                  <div className="row prog-row-stack" key={workspace.id} data-testid="workspace-row">
                    <button className="prog-row-open" aria-label={`${workspace.name} ${t.open}`} onClick={() => navigate(workspacePath(workspace))}>
                      <div className="prog-row-title">
                        <span className="ellipsis">{workspace.name}</span>
                        <span className="muted ellipsis">{titles(workspace.windows)}</span>
                      </div>
                      <div className="prog-row-meta num">
                        <span>{ago(workspace.created_at)}</span>
                        <span>{formatMemory(workspace.memory_bytes)}</span>
                        {workspace.agent && <span>{agentState(workspace, snapshot)}</span>}
                        <span className="ellipsis">{workspace.folder}</span>
                      </div>
                      {!workspace.terminal && <div className="muted">{t.terminalClosed}</div>}
                      {(why || state !== "on") && <div className="muted">{why ?? (state === "starting" ? t.displayStarting : t.displayOff)}</div>}
                    </button>
                    <div className="prog-actions">
                      <button className="btn danger" onClick={() => setClosing(workspace)}>
                        {t.close}
                      </button>
                    </div>
                  </div>
                );
              })}
              {old && (
                <div className="row prog-row-stack" data-testid="old-session-row">
                  <button className="prog-row-open" aria-label={`${t.oldSession} ${t.open}`} onClick={() => navigate("/programs/view?w=old")}>
                    <div className="prog-row-title">
                      <span className="ellipsis">{t.oldSession}</span>
                      <span className="muted ellipsis">{titles(old.windows)}</span>
                    </div>
                    <div className="muted">{t.oldSessionHint}</div>
                  </button>
                  <div className="prog-actions">
                    <button className="btn danger" onClick={() => setClosing({ id: "old", name: t.oldSession, windows: old.windows })}>
                      {t.close}
                    </button>
                  </div>
                </div>
              )}
            </div>

            <div className="group-label prog-head" data-part="favourites">
              <span>{t.favourites}</span>
              <button className="prog-add" onClick={() => setEditing({ id: null, name: "", line: "" })}>
                + {t.addFavourite}
              </button>
            </div>
            <div className="group" data-testid="program-favourites">
              {data.favourites.length === 0 && (
                <div className="row">
                  <span className="muted">{t.noFavourites}</span>
                </div>
              )}
              {data.favourites.map((fav, index) => (
                <div className="row prog-row-stack" key={fav.id} data-testid="favourite-row">
                  <div className="grow">
                    <div className="prog-row-title">
                      <span className="ellipsis">{fav.name}</span>
                    </div>
                    <div className="prog-row-meta num">
                      <span className="ellipsis">{fav.line}</span>
                    </div>
                    {problem?.at === fav.id && <Alert text={problem.text} />}
                  </div>
                  <div className="prog-fav-btns">
                    <button className="btn" disabled={making} onClick={() => make(fav.id, fav.line)}>
                      {t.put}
                    </button>
                    <button className="prog-mini-btn" aria-label={`${fav.name} ${t.moveUp}`} title={t.moveUp} disabled={index === 0} onClick={() => moveFavourite(index, -1)}>
                      ↑
                    </button>
                    <button
                      className="prog-mini-btn"
                      aria-label={`${fav.name} ${t.moveDown}`}
                      title={t.moveDown}
                      disabled={index === data.favourites.length - 1}
                      onClick={() => moveFavourite(index, 1)}
                    >
                      ↓
                    </button>
                    <button className="prog-mini-btn" aria-label={`${fav.name} ${t.edit}`} title={t.edit} onClick={() => setEditing(fav)}>
                      {t.edit}
                    </button>
                    <button
                      className="prog-mini-btn danger"
                      aria-label={`${fav.name} ${t.remove}`}
                      title={t.remove}
                      onClick={() => run(fav.id, () => change(() => api.del(`/api/programs/favourites/${fav.id}`)))}
                    >
                      ×
                    </button>
                  </div>
                </div>
              ))}
            </div>
          </>
        )}
      </Tool>

      {closing && <CloseDialog {...closing} change={change} onClose={() => setClosing(null)} />}
      {editing && <FavouriteDialog favourite={editing} change={change} onClose={() => setEditing(null)} />}
    </>
  );
}
