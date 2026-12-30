import { useEffect, useState, type ReactNode } from "react";
import { Link } from "react-router-dom";
import { api, ApiError } from "../api";
import { useEvents } from "../events-context";
import { agentPlaces, sessionPath } from "../session/select";
import { useSeen } from "../shell/seen";
import { strings } from "../strings";
import { ago } from "../time";
import { Tool } from "../ui/Tool";
import { around, GROUPS, groupOf, ordered, sameSession, type AgentSession, type Group, type Now, type Step, type Subagent } from "./view";
import "../screens/screens.css";
import "./agents.css";

const t = strings.agents;
const EVERY_MS = 2000;

const ICONS: Record<Group | "all", ReactNode> = {
  all: <path d="M5 4h14a2 2 0 0 1 2 2v2a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2zM5 14h14a2 2 0 0 1 2 2v2a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-2a2 2 0 0 1 2-2z" />,
  waiting: <path d="M4 5h16v11H9l-5 4z" />,
  working: <path d="M7 5l11 7-11 7z" />,
  resting: <path d="M4 12a8 8 0 1 0 16 0 8 8 0 1 0-16 0zM12 8v4l3 2" />,
};

/** What the sessions do, asked again every two seconds while the screen can be seen. */
function useSessions() {
  const [sessions, setSessions] = useState<AgentSession[] | null>(null);
  const [error, setError] = useState("");
  const seen = useSeen();
  useEffect(() => {
    if (!seen) return;
    let over = false;
    let asking = false;
    const ask = () => {
      if (asking || document.visibilityState !== "visible") return;
      asking = true;
      api
        .get<{ sessions: AgentSession[] }>("/api/agents")
        .then(
          (found) => {
            if (over) return;
            setSessions(ordered(found.sessions));
            setError("");
          },
          (e) => !over && setError(e instanceof ApiError ? e.message : t.unreachable),
        )
        .finally(() => {
          asking = false;
        });
    };
    ask();
    const timer = setInterval(ask, EVERY_MS);
    document.addEventListener("visibilitychange", ask);
    return () => {
      over = true;
      clearInterval(timer);
      document.removeEventListener("visibilitychange", ask);
    };
  }, [seen]);
  return { sessions, error };
}

function words(now: Now, running = 0): string {
  if (now.kind === "said") return now.text;
  if (now.kind === "tool") return t.tool(now.name, now.target);
  if (now.kind === "thinking") return t.thinking;
  if (now.text) return t.waitsFor(now.text);
  return running > 0 ? t.waitsForAgents(running) : t.waitsForBackground;
}

function question({ plan, state, question: asked }: AgentSession): string {
  if (plan) return t.asksPlan;
  if (state === "permission") return t.asksPermission(asked);
  return asked || t.asks;
}

function Steps({ steps }: { steps: Step[] }) {
  const { before, shown, after } = around(steps);
  return (
    <ol className="agent-steps">
      {before > 0 && (
        <li className="more completed" title={t.stepsBefore(before)}>
          <i />
          <span>{t.more(before)}</span>
        </li>
      )}
      {shown.map((step, index) => (
        <li key={before + index} className={step.status} aria-current={step.status === "in_progress" ? "step" : undefined} title={step.title}>
          <i />
          <span>{step.title}</span>
        </li>
      ))}
      {after > 0 && (
        <li className="more pending" title={t.stepsAfter(after)}>
          <i />
          <span>{t.more(after)}</span>
        </li>
      )}
    </ol>
  );
}

function Subagents({ agents: { shown, total, running } }: { agents: AgentSession["agents"] }) {
  const does = ({ state, now }: Subagent) => (state === "ended" ? t.ended : state === "stopped" ? t.stopped : now ? words(now) : "");
  return (
    <section className="agent-subs" aria-label={t.subagents(total, running)}>
      <p>{t.subagents(total, running)}</p>
      <ul>
        {shown.map((agent) => (
          <li key={agent.id} className={agent.state} title={`${agent.name}\n${does(agent)}`}>
            <i />
            <span className="ellipsis">{agent.name}</span>
            <span className="does ellipsis">{does(agent)}</span>
          </li>
        ))}
      </ul>
      {total > shown.length && (
        <p className="rest" title={t.moreEnded(total - shown.length)}>
          {t.more(total - shown.length)}
        </p>
      )}
    </section>
  );
}

function Card({ session, to }: { session: AgentSession; to: string | null }) {
  const group = groupOf(session);
  const { name, folder, goal, request, steps, now, agents, since } = session;
  const done = steps.filter((step) => step.status === "completed").length;
  return (
    <article className={`agent-card ${group}`} aria-label={name} data-testid="agent-session">
      <header>
        <span className="tag">{t.groups[group]}</span>
        <em>{strings.agentName[session.kind ?? "claude"]}</em>
        {to ? (
          <Link className="name ellipsis" to={to} title={name}>
            {name}
          </Link>
        ) : (
          <b className="name ellipsis" title={name}>
            {name}
          </b>
        )}
        <span className="folder ellipsis" title={folder}>
          {folder}
        </span>
        {!session.pane && <span className="outside">{t.outside}</span>}
        {group !== "working" && <span className="when">{group === "waiting" ? t.waited(Date.now() / 1000 - since) : ago(since)}</span>}
      </header>
      {group === "resting" ? (
        request && <p className="last ellipsis" title={request}>{request}</p>
      ) : (
        <>
          {goal ? (
            <p className="goal" title={goal}>
              <span>{goal}</span>
              {steps.length > 0 && <span className="num">{`${done}/${steps.length}`}</span>}
            </p>
          ) : (
            request && (
              <p className="line">
                <em>{t.lastRequest}</em>
                <span title={request}>{request}</span>
              </p>
            )
          )}
          {steps.length > 0 && <Steps steps={steps} />}
          {group === "waiting" && (
            <div className="question">
              <span>{question(session)}</span>
              {to && (
                <Link className="tb-btn primary" to={to}>
                  {t.answer}
                </Link>
              )}
            </div>
          )}
          {now && (
            <p className="line">
              <em>{t.now}</em>
              <span title={words(now, agents.running)}>{words(now, agents.running)}</span>
            </p>
          )}
          {agents.total > 0 && <Subagents agents={agents} />}
        </>
      )}
    </article>
  );
}

/** Every agent session at one look: what it is for, how far it is, and which waits for an answer. */
export default function Agents() {
  const { sessions, error } = useSessions();
  const { snapshot } = useEvents();
  const [only, setOnly] = useState<Group | "all">("all");
  const count = (group: Group | "all") => (group === "all" ? sessions?.length : sessions?.filter((session) => groupOf(session) === group).length) ?? 0;
  const places = new Map(agentPlaces(snapshot?.sessions ?? []).map((place) => [place.pane.id, place]));
  function destination(session: AgentSession) {
    const place = session.pane && places.get(session.pane);
    if (!place || !sameSession(session, place.agent)) return null;
    return sessionPath(place.session.name, place.window.id, place.pane.id);
  }
  const shown = sessions?.filter((session) => only === "all" || groupOf(session) === only);
  return (
    <Tool
      title={t.title}
      note={sessions && GROUPS.map((group) => `${t.groups[group]} ${count(group)}`).join(" · ")}
      className="agents"
      side={(["all", ...GROUPS] as const).map((group) => (
        <button key={group} type="button" className={group === only ? "sb-item active" : "sb-item"} aria-pressed={group === only} onClick={() => setOnly(group)}>
          <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
            {ICONS[group]}
          </svg>
          <span className="ellipsis">{group === "all" ? t.all : t.groups[group]}</span>
          <span className="count">{count(group)}</span>
        </button>
      ))}
    >
      {error && (
        <div className="notice bad" role="alert">
          {error}
        </div>
      )}
      {shown?.length === 0 && <p className="empty-note">{only === "all" ? t.none : t.noneHere}</p>}
      {shown?.map((session) => (
        <Card key={`${session.kind ?? "claude"}.${session.id}`} session={session} to={destination(session)} />
      ))}
    </Tool>
  );
}
