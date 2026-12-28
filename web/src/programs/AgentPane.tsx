import { useState } from "react";
import { api } from "../api";
import { useEvents } from "../events-context";
import { strings } from "../strings";
import { Dialog } from "../ui/Dialog";
import { Alert } from "./parts";
import { placeIn } from "./state";
import type { ProgramsOverview, Workspace } from "./types";
import { reason, type Change } from "./usePrograms";
import { later } from "../later";

const Terminal = later(() => import("../session/Terminal"));
const Conversation = later(() => import("../session/Conversation"));

const t = strings.programs;

/** The agent of a workspace: what starts one, then its conversation or its terminal. */
export function AgentPane({ workspace, agents, change, onEnd }: { workspace: Workspace; agents: ProgramsOverview["agents"]; change: Change; onEnd: () => void }) {
  const { snapshot } = useEvents();
  const [starting, setStarting] = useState("");
  const [error, setError] = useState("");
  const [inTerminal, setInTerminal] = useState(false);
  const { agent } = workspace;
  const pane = placeIn(snapshot, agent)?.pane;
  const chat = Boolean(pane?.agent) && !inTerminal;

  async function start(kind: string) {
    setStarting(kind);
    setError("");
    try {
      await change(() => api.post<Workspace>(`/api/programs/workspaces/${workspace.id}/agent`, { kind }));
    } catch (e) {
      setError(reason(e));
    }
    setStarting("");
  }

  const installed = agents.filter((one) => one.available);
  const starters = (
    <>
      <div className="ws-starters">
        {installed.map(({ kind }) => (
          <button key={kind} className="btn primary" disabled={Boolean(starting) || !workspace.terminal} onClick={() => start(kind)}>
            {t.agentStart(kind)}
          </button>
        ))}
      </div>
      {starting && <p role="status">{t.agentStarting(starting)}</p>}
      <Alert text={error} />
    </>
  );

  if (!agent) {
    return (
      <div className="ws-note" data-testid="agent-start">
        <p>{t.agentWhat}</p>
        {installed.length ? starters : <p>{t.agentNone}</p>}
        {installed.length > 0 && <p className="muted">{t.agentFolder(workspace.folder)}</p>}
      </div>
    );
  }
  return (
    <div className="ws-agent" data-testid="agent">
      <div className="ws-bar">
        <b>{agent.kind}</b>
        {pane?.agent && (
          <div className="seg" role="group" aria-label={strings.session.view}>
            <button aria-pressed={chat} onClick={() => setInTerminal(false)}>
              {strings.session.chat}
            </button>
            <button aria-pressed={!chat} onClick={() => setInTerminal(true)}>
              {strings.session.terminal}
            </button>
          </div>
        )}
        <button className="tb-btn ws-end" onClick={onEnd}>
          {t.agentEnd}
        </button>
      </div>
      {!agent.alive && !starting && (
        <div className="ws-ended" role="status">
          <span>{t.agentEnded(agent.kind)}</span>
          {starters}
        </div>
      )}
      <div className="session-body">
        {chat ? (
          <Conversation key={agent.pane} pane={agent.pane} state={pane?.agent?.state ?? null} background={pane?.agent?.background ?? 0} onOpenTerminal={() => setInTerminal(true)} />
        ) : (
          <Terminal key={agent.pane} pane={agent.pane} agent={Boolean(pane?.agent)} />
        )}
      </div>
    </div>
  );
}

/** Asks before the agent is ended with its terminal. */
export function EndAgentDialog({ workspace, change, onClose }: { workspace: Workspace; change: Change; onClose: () => void }) {
  const [error, setError] = useState("");
  const kind = workspace.agent?.kind ?? "";
  async function end() {
    setError("");
    try {
      await change(() => api.del(`/api/programs/workspaces/${workspace.id}/agent`));
      onClose();
    } catch (e) {
      setError(reason(e));
    }
  }
  return (
    <Dialog title={t.agentEndTitle} onClose={onClose}>
      <p>{t.agentEndAsk(kind)}</p>
      <Alert text={error} />
      <div className="actions">
        <button className="btn" onClick={onClose}>
          {strings.common.cancel}
        </button>
        <button className="btn danger" onClick={end}>
          {t.agentEnd}
        </button>
      </div>
    </Dialog>
  );
}
