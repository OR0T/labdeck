import { useEffect, useId, useState } from "react";
import { api } from "../api";
import { useEvents } from "../events-context";
import { useSeen } from "../shell/seen";
import { strings } from "../strings";
import { Dialog } from "../ui/Dialog";
import { Alert } from "./parts";
import { agentName as label, openTitles } from "./state";
import type { ProgramsOverview, Workspace } from "./types";
import { reason, type Change } from "./usePrograms";
import { later } from "../later";

const Terminal = later(() => import("../session/Terminal"));
const Conversation = later(() => import("../session/Conversation"));

const t = strings.programs;
const refresh = "연결된 AI를 확인할 수 없습니다. 페이지를 새로고침해 주세요. 계속되면 서버 업데이트가 필요합니다.";
const needTerminal = "AI를 연결하거나 변경하려면 터미널 탭에서 ‘새 터미널’을 여세요.";

function displayHint({ state, why }: Workspace["display"]) {
  if (state === "on") return why;
  if (state === "starting") return t.displayStarting;
  return `${state === "failed" ? t.displayFailed : t.displayOff} AI와 대화할 수 있지만 화면이 켜질 때까지 툴 창을 보거나 조작할 수 없습니다.`;
}

interface Props {
  workspace: Workspace;
  agents: ProgramsOverview["agents"];
  change: Change;
}

interface PaneProps extends Props {
  onAsk: (action: "end-agent" | "switch-agent") => void;
  onShow?: (tab: "terminal" | "tool") => void;
}

/** A chat started by hand belongs to this exact pane. The saved launch may describe a different job. */
function usePaneAgent(agent: Workspace["agent"]) {
  const { snapshot } = useEvents();
  const ai = agent && snapshot?.sessions.find((s) => s.id === agent.session)
    ?.windows.find((w) => w.id === agent.window)
    ?.panes.find((p) => p.id === agent.pane)?.agent;
  return { ai, mismatch: !!ai && (!agent?.alive || ai.kind !== agent.kind) };
}

/** The agent of a workspace: what starts one, then its conversation or its terminal. */
export function AgentPane({ workspace, agents, change, onAsk, onShow }: PaneProps) {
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
  const { ai, mismatch } = usePaneAgent(agent);
  const chat = Boolean(ai) && terminalFor !== instance;
  const unversioned = Boolean(agent && !agent.version);
  const hint = unversioned ? refresh : !workspace.terminal ? needTerminal : displayHint(workspace.display);
  const tab = !workspace.terminal || workspace.display.state === "on" ? "terminal" : "tool";
  const help = hint && (
    <>
      <p role="status">{hint}</p>
      {onShow && !unversioned && (tab === "terminal" || workspace.display.state !== "starting") && (
        <button className="btn" onClick={() => onShow(tab)}>{tab === "terminal" ? "터미널로 이동" : "툴 창으로 이동"}</button>
      )}
    </>
  );

  async function start(kind: string) {
    setStarting(kind);
    setError("");
    try {
      const body = { kind, folder: workspace.folder, expected: agent ? agent.version : "none" };
      await change(() => api.post<Workspace>(`/api/programs/workspaces/${workspace.id}/agent`, body));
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
          <button key={kind} className="btn" disabled={Boolean(starting) || !workspace.terminal || unversioned} onClick={() => start(kind)}>
            {t.agentStart(label(kind))}
          </button>
        ))}
      </div>
      {starting && <p role="status">{t.agentStarting(label(starting))}</p>}
      <Alert text={error} />
    </>
  );

  if (!agent) {
    return (
      <div className="ws-note" data-testid="agent-start">
        <strong>이 작업 공간에 AI 연결</strong>
        {workspace.windows.length > 0 && <p className="ws-program-names">{openTitles(workspace.windows).join(" · ")}</p>}
        {help || <p>{t.agentWhat}</p>}
        {installed.length ? starters : <p>{t.agentNone}</p>}
        {installed.length > 0 && workspace.terminal && <p className="muted">{t.agentFolder(workspace.folder)}</p>}
      </div>
    );
  }
  const ended = !agent.alive && !ai;
  return (
    <div className="ws-agent" data-testid="agent">
      <div className="ws-bar">
        {agent.version && agent.alive && !mismatch && workspace.terminal && installed.some((one) => one.kind !== agent.kind) ? (
          <button className="tb-btn" onClick={() => onAsk("switch-agent")} aria-haspopup="dialog" aria-label={`AI 변경, 현재 ${label(agent.kind)}`}>
            {label(agent.kind)} 변경 ▾
          </button>
        ) : (
          <b>{label(ai?.kind ?? agent.kind)}</b>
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
        <button className="tb-btn ws-end" aria-haspopup="dialog" disabled={Boolean(starting) || unversioned || mismatch} onClick={() => onAsk("end-agent")}>
          {t.agentEnd}
        </button>
      </div>
      {(ended || help) && (
        <div className="ws-ended">
          {ended && <span role="status">{t.agentEnded(label(agent.kind))}</span>}
          {help}
          {ended && (installed.length ? starters : <p>{t.agentNone}</p>)}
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
  const warning = useId();
  const [original] = useState(workspace.agent);
  const [folder] = useState(workspace.folder);
  const others = agents.filter((one) => one.available && one.kind !== original?.kind);
  const [next, setNext] = useState(others[0]?.kind ?? "");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const expected = original?.version;
  const current = workspace.agent;
  const { ai, mismatch } = usePaneAgent(current);
  // The pane snapshot can change before the workspace refresh. Codex keeps its process across the first turn.
  const identity = ai?.process_id ?? ai?.session_id ?? ai?.kind;
  const [initialIdentity] = useState(identity);
  const stale = mismatch || initialIdentity !== identity || !original || !current
    || original.session !== current.session || original.window !== current.window || original.pane !== current.pane || expected !== current.version
    || original.kind !== current.kind || original.alive !== current.alive || (switching && !original.alive);
  const hint = workspace.terminal && displayHint(workspace.display);
  let problem = "";
  if (stale) problem = "연결된 AI가 바뀌었습니다. 현재 상태를 다시 확인해 주세요.";
  else if (switching && folder !== workspace.folder) problem = "작업 폴더가 바뀌었습니다. 폴더를 확인한 뒤 다시 선택하세요.";
  else if (!expected) problem = refresh;
  else if (switching && !workspace.terminal) problem = needTerminal;
  else if (switching && !others.some((one) => one.kind === next)) problem = "선택한 AI를 지금 사용할 수 없습니다. 설치 상태를 확인하거나 다른 AI를 선택하세요.";
  async function confirm() {
    if (busy || problem || !expected) return;
    setBusy(true);
    setError("");
    const path = `/api/programs/workspaces/${workspace.id}/agent`;
    try {
      if (switching) await change(() => api.post<Workspace>(path, { kind: next, folder, replace: true, expected }));
      else await change(() => api.del(`${path}?expected=${encodeURIComponent(expected)}`));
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
          <p id={warning}>
            <strong>{label(next) || "새 AI"} 실행이 확인되면 {label(original?.kind ?? "")} 터미널을 닫습니다. 저장하지 않은 작업은 사라질 수 있습니다.</strong>
            {" "}작업 터미널과 거기서 연 프로그램은 그대로 유지됩니다. 이전 대화는 새 AI에 전달되지 않습니다.
          </p>
          <div className="ws-starters" role="group" aria-label="새 AI 선택">
            {others.map(({ kind }) => (
              <button key={kind} className="btn" aria-pressed={next === kind} disabled={busy || stale} onClick={() => setNext(kind)}>
                {label(kind)}
              </button>
            ))}
          </div>
          <p className="muted">{t.agentFolder(folder)}</p>
          {hint && <p role="status">{hint}</p>}
        </>
      ) : (
        <p id={warning}>{t.agentEndAsk(label(original?.kind ?? ""))}</p>
      )}
      <Alert text={busy ? "" : problem || error} />
      <div className="actions ws-agent-actions">
        <button className="btn" autoFocus disabled={busy} onClick={onClose}>
          {strings.common.cancel}
        </button>
        <button className="btn danger" aria-describedby={warning} disabled={busy || Boolean(problem)} onClick={confirm}>
          {busy ? strings.loading : switching ? "끝내고 변경" : t.agentEnd}
        </button>
      </div>
    </Dialog>
  );
}
