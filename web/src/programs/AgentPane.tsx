import { useEffect, useState } from "react";
import { api } from "../api";
import { useEvents } from "../events-context";
import { useSeen } from "../shell/seen";
import { strings } from "../strings";
import { Dialog } from "../ui/Dialog";
import { Alert } from "./parts";
import { openTitles, placeIn } from "./state";
import type { ProgramsOverview, Workspace } from "./types";
import { reason, type Change } from "./usePrograms";
import { later } from "../later";

const Terminal = later(() => import("../session/Terminal"));
const Conversation = later(() => import("../session/Conversation"));

const t = strings.programs;
const names: Record<string, string> = { claude: "Claude", codex: "Codex", agy: "Antigravity" };
const label = (kind: string) => names[kind] ?? kind;

interface Props {
  workspace: Workspace;
  agents: ProgramsOverview["agents"];
  change: Change;
}

/** The agent of a workspace: what starts one, then its conversation or its terminal. */
export function AgentPane({ workspace, agents, change, onAsk }: Props & { onAsk: (action: "end-agent" | "switch-agent") => void }) {
  const { snapshot } = useEvents();
  const seen = useSeen();
  const [starting, setStarting] = useState("");
  const [error, setError] = useState("");
  const [terminalFor, setTerminalFor] = useState<string>();
  const [opened, setOpened] = useState<string>();
  const { agent } = workspace;
  const instance = agent?.pane;
  // An agent started on another device need not load a hidden terminal or chat here.
  useEffect(() => {
    if (seen) setOpened(instance);
  }, [seen, instance]);
  const pane = placeIn(snapshot, agent)?.pane;
  // What runs in the pane counts, also when it was started there by hand.
  const ai = pane?.id === agent?.pane ? (pane?.agent ?? null) : null;
  const chat = Boolean(ai) && terminalFor !== instance;

  async function start(kind: string) {
    setStarting(kind);
    setError("");
    try {
      await change(() => api.post<Workspace>(`/api/programs/workspaces/${workspace.id}/agent`, { kind, expected: agent ? agent.version : "none" }));
      setTerminalFor(undefined);
    } catch (e) {
      setError(reason(e));
    }
    setStarting("");
  }

  const installed = agents.filter((one) => one.available);
  const starters = (
    <>
      <div className="ws-starters" role="group" aria-label="사용할 AI 선택">
        {installed.map(({ kind }) => (
          <button key={kind} className="btn" disabled={Boolean(starting) || !workspace.terminal} onClick={() => start(kind)}>
            {t.agentStart(label(kind))}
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
        <strong>이 작업 공간에 AI 연결</strong>
        {workspace.windows.length > 0 && <p className="ws-program-names">{openTitles(workspace.windows).join(" · ")}</p>}
        <p>{t.agentWhat}</p>
        {installed.length ? starters : <p>{t.agentNone}</p>}
        {installed.length > 0 && <p className="muted">{t.agentFolder(workspace.folder)}</p>}
      </div>
    );
  }
  return (
    <div className="ws-agent" data-testid="agent">
      <div className="ws-bar">
        {agent.version && agent.alive && workspace.terminal && installed.some((one) => one.kind !== agent.kind) ? (
          <button className="tb-btn" onClick={() => onAsk("switch-agent")} aria-label={`AI 변경, 현재 ${label(agent.kind)}`}>
            {label(agent.kind)} ▾
          </button>
        ) : (
          <b>{label(agent.kind)}</b>
        )}
        {ai && (
          <div className="seg" role="group" aria-label={strings.session.view}>
            <button aria-pressed={chat} onClick={() => setTerminalFor(undefined)}>
              {strings.session.chat}
            </button>
            <button aria-pressed={!chat} onClick={() => setTerminalFor(instance)}>
              {strings.session.terminal}
            </button>
          </div>
        )}
        <button className="tb-btn ws-end" disabled={Boolean(starting)} onClick={() => onAsk("end-agent")}>
          {t.agentEnd}
        </button>
      </div>
      {!agent.alive && (
        <div className="ws-ended" role="status">
          <span>{t.agentEnded(agent.kind)}</span>
          {starters}
        </div>
      )}
      <div className="session-body">
        {(seen || opened === instance) &&
          (chat && ai ? (
            <Conversation
              key={agent.pane}
              pane={agent.pane}
              kind={ai.kind}
              sessionId={ai.session_id}
              processId={ai.process_id}
              state={ai.state}
              background={ai.background ?? 0}
              onOpenTerminal={() => setTerminalFor(instance)}
            />
          ) : (
            <Terminal key={agent.pane} pane={agent.pane} agent={ai?.kind === "claude"} />
          ))}
      </div>
    </div>
  );
}

/** A live update must never retarget an open confirmation to a different process. */
export function AgentDialog({ workspace, agents, switching, change, onClose }: Props & { switching: boolean; onClose: () => void }) {
  const [original] = useState(workspace.agent);
  const others = agents.filter((one) => one.available && one.kind !== original?.kind);
  const [next, setNext] = useState(others[0]?.kind ?? "");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const expected = original?.version;
  const stale = !original || original.pane !== workspace.agent?.pane || expected !== workspace.agent?.version;
  const disabled = busy || stale || (switching && (!expected || !workspace.terminal || !others.some((one) => one.kind === next)));
  async function confirm() {
    if (disabled) return;
    setBusy(true);
    setError("");
    const path = `/api/programs/workspaces/${workspace.id}/agent`;
    try {
      if (switching) await change(() => api.post<Workspace>(path, { kind: next, replace: true, expected }));
      else await change(() => api.del(expected ? `${path}?expected=${encodeURIComponent(expected)}` : path));
      onClose();
    } catch (e) {
      setError(reason(e));
      setBusy(false);
    }
  }
  return (
    <Dialog title={switching ? "AI 변경" : t.agentEndTitle} onClose={() => !busy && onClose()}>
      {switching ? (
        <>
          <p>{label(original?.kind ?? "")} 작업을 끝내고 새 대화를 엽니다. 프로그램과 작업 터미널은 유지되며 이전 대화는 전달되지 않습니다.</p>
          <div className="ws-starters" role="group" aria-label="새 AI 선택">
            {others.map(({ kind }) => (
              <button key={kind} className="btn" aria-pressed={next === kind} disabled={busy || stale} onClick={() => setNext(kind)}>
                {label(kind)}
              </button>
            ))}
          </div>
        </>
      ) : (
        <p>{t.agentEndAsk(original?.kind ?? "")}</p>
      )}
      <Alert text={stale && !busy ? "연결된 AI가 바뀌었습니다. 현재 상태를 다시 확인해 주세요." : error} />
      <div className="actions">
        <button className="btn" disabled={busy} onClick={onClose}>
          {strings.common.cancel}
        </button>
        <button className="btn danger" disabled={disabled} onClick={confirm}>
          {busy ? strings.loading : switching ? "끝내고 변경" : t.agentEnd}
        </button>
      </div>
    </Dialog>
  );
}
