import { useContext, useEffect, useRef, useState } from "react";
import { Link } from "react-router-dom";
import { api, ApiError } from "../api";
import { fileSize } from "../files/format";
import { HostContext } from "../host";
import { unwatch, watch, watched } from "../notices/jobs";
import { sessionPath } from "../session/select";
import { strings } from "../strings";
import { cores, lasted, percent, points, ranked, used } from "./format";
import "../screens/screens.css";
import "./machine.css";

const t = strings.machine;
const EVERY_MS = 1000;
const USAGE_EVERY_MS = 30_000;
/** Numbers older than this say how old they are. */
const USAGE_OLD = 600;
/** How many samples the history lines go back. */
const HISTORY = 60;
const RANK_EVERY_MS = 10_000;
const LINE = { width: 120, height: 24 };

interface Past {
  cpu: (number | null)[];
  memory: (number | null)[];
  swap: (number | null)[];
}

interface PaneRef {
  session: string;
  window: string;
  pane: string;
}
interface Gpu {
  index: number;
  name: string;
  busy: number | null;
  memory_used: number;
  memory_total: number;
  temperature: number | null;
  users: { name: string; mine: boolean; memory: number }[];
}
interface User {
  name: string;
  mine: boolean;
  cpu: number;
  memory: number;
  gpu_memory: number;
}
interface Job {
  id: string;
  pid: number;
  started: number;
  command: string;
  cpu: number;
  memory: number;
  gpu_memory: number;
  processes: number;
  foreground: boolean;
  pane: PaneRef | null;
}
interface Sample {
  at: number;
  cpu: { cores: number; busy: number | null; load: [number, number, number] };
  memory: { total: number; available: number; swap_total: number; swap_free: number };
  disks: { path: string; total: number; available: number }[];
  gpus: Gpu[];
  users: User[];
  jobs: Job[];
}

interface Tool {
  name: string;
  plan: string;
  at: number;
  failed: boolean;
  windows: { window: string; used: number; resets_at: number | null }[];
}

/** How much of the AI subscriptions is used; asked for again every half minute while the page can be seen. */
function useUsage() {
  const [tools, setTools] = useState<Tool[]>([]);
  useEffect(() => {
    let timer: ReturnType<typeof setInterval> | undefined;
    let over = false;
    // What was shown stays when an answer does not come: these numbers change slowly.
    const ask = () => void api.get<{ tools: Tool[] }>("/api/usage").then((found) => !over && setTools(found.tools), () => undefined);
    const pace = () => {
      clearInterval(timer);
      timer = undefined;
      if (document.visibilityState !== "visible") return;
      ask();
      timer = setInterval(ask, USAGE_EVERY_MS);
    };
    pace();
    document.addEventListener("visibilitychange", pace);
    return () => {
      over = true;
      clearInterval(timer);
      document.removeEventListener("visibilitychange", pace);
    };
  }, []);
  return tools;
}

/** The latest sample, asked for again every second while the page can be seen, and how it went before. */
function useSample() {
  const [sample, setSample] = useState<Sample | null>(null);
  const [past, setPast] = useState<Past>({ cpu: [], memory: [], swap: [] });
  const [error, setError] = useState("");
  const busy = useRef<number | null>(null);
  useEffect(() => {
    let timer: ReturnType<typeof setInterval> | undefined;
    let over = false;
    // A slow answer is waited for; asking again would only queue up behind it.
    let asking = false;
    const ask = () => {
      if (asking) return;
      asking = true;
      api
        .get<Sample>("/api/machine")
        .then(
          (found) => {
            if (over) return;
            // Two readings with no machine time between them say nothing new about the CPU.
            busy.current = found.cpu.busy ?? busy.current;
            const now = { ...found, cpu: { ...found.cpu, busy: busy.current } };
            setSample(now);
            setPast((before) => ({
              cpu: [...before.cpu, now.cpu.busy].slice(-HISTORY),
              memory: [...before.memory, used(now.memory.total, now.memory.available)].slice(-HISTORY),
              swap: [...before.swap, used(now.memory.swap_total, now.memory.swap_free)].slice(-HISTORY),
            }));
            setError("");
          },
          (e) => {
            if (!over) setError(e instanceof ApiError ? e.message : t.unreachable);
          },
        )
        .finally(() => {
          asking = false;
        });
    };
    const pace = () => {
      clearInterval(timer);
      timer = undefined;
      if (document.visibilityState !== "visible") return;
      ask();
      timer = setInterval(ask, EVERY_MS);
    };
    pace();
    document.addEventListener("visibilitychange", pace);
    return () => {
      over = true;
      clearInterval(timer);
      document.removeEventListener("visibilitychange", pace);
    };
  }, []);
  return { sample, past, error };
}

function Meter({ id, label, share, detail, history }: { id: string; label: string; share: number | null; detail: string; history?: (number | null)[] }) {
  const line = history ? points(history, LINE.width, LINE.height) : "";
  const value = share === null ? undefined : Math.round(share * 100);
  return (
    <div className="meter" data-testid={`meter-${id}`}>
      <div className="meter-top">
        <span className="meter-label ellipsis">{label}</span>
        {line && (
          <svg className="history" data-testid="history" viewBox={`0 0 ${LINE.width} ${LINE.height}`} preserveAspectRatio="none" aria-hidden="true">
            <polyline points={line} />
          </svg>
        )}
        <span className="meter-value">
          {percent(share)} <span className="meter-detail">{detail}</span>
        </span>
      </div>
      <div className={share !== null && share >= 0.8 ? "bar high" : "bar"} role="progressbar" aria-label={label} aria-valuemin={0} aria-valuemax={100} aria-valuenow={value}>
        <div style={{ width: `${value ?? 0}%` }} />
      </div>
    </div>
  );
}

/** A number with a thin bar under it: one user's part of the whole machine. */
function Part({ label, share, text }: { label: string; share: number; text: string }) {
  const value = Math.round(Math.min(1, Math.max(0, share)) * 100);
  return (
    <span className="part">
      <span className="num">{text}</span>
      <span className="bar" role="progressbar" aria-label={label} aria-valuemin={0} aria-valuemax={100} aria-valuenow={value}>
        <span style={{ width: `${value}%` }} />
      </span>
    </span>
  );
}

export default function Machine() {
  const host = useContext(HostContext);
  const { sample, past, error } = useSample();
  const order = useRef<{ names: string[]; at: number }>({ names: [], at: 0 });
  const [watching, setWatching] = useState(() => watched().map((job) => job.id));

  function toggle(job: Job) {
    if (watching.includes(job.id)) unwatch(job.id);
    else watch({ id: job.id, command: job.command, pane: job.pane });
    setWatching(watched().map((known) => known.id));
  }

  const now = Date.now() / 1000;
  const names = sample?.users.map((user) => user.name) ?? [];
  const settle = Date.now() - order.current.at >= RANK_EVERY_MS;
  order.current = { names: ranked(order.current.names, names, settle), at: settle ? Date.now() : order.current.at };
  const users = order.current.names.flatMap((name) => sample?.users.find((user) => user.name === name) ?? []);
  const tools = useUsage();
  const gpuTotal = sample?.gpus.reduce((sum, gpu) => sum + gpu.memory_total, 0) ?? 0;
  return (
    <div className="page machine">
      <header className="page-head">
        <div>
          {host && <div className="eyebrow">{host}</div>}
          <h1>{t.title}</h1>
        </div>
      </header>
      {error && (
        <div className="notice bad" role="alert">
          {error}
        </div>
      )}
      {sample && (
        <div className={error ? "stale" : undefined}>
          <section aria-label={t.use}>
            <p className="group-label">{t.use}</p>
            <div className="group">
              <Meter id="cpu" label="CPU" share={sample.cpu.busy} detail={t.cpuDetail(sample.cpu.cores, sample.cpu.load[0].toFixed(2))} history={past.cpu} />
              <Meter
                id="memory"
                label={t.memory}
                share={used(sample.memory.total, sample.memory.available)}
                detail={`${fileSize(sample.memory.total - sample.memory.available)} / ${fileSize(sample.memory.total)}`}
                history={past.memory}
              />
              {sample.memory.swap_total > 0 && (
                <Meter
                  id="swap"
                  label={t.swap}
                  share={used(sample.memory.swap_total, sample.memory.swap_free)}
                  detail={`${fileSize(sample.memory.swap_total - sample.memory.swap_free)} / ${fileSize(sample.memory.swap_total)}`}
                  history={past.swap}
                />
              )}
              {sample.disks.map((disk) => (
                <Meter key={disk.path} id="disk" label={disk.path} share={used(disk.total, disk.available)} detail={t.left(fileSize(disk.available))} />
              ))}
            </div>
          </section>

          {tools.length > 0 && (
            <section aria-label={t.usage}>
              <p className="group-label">{t.usage}</p>
              <div className="group">
                {tools.map((tool) => (
                  <div className="gpu" key={`${tool.plan} ${tool.name}`}>
                    <div className="gpu-head">
                      <span className="gpu-name ellipsis">{tool.name}</span>
                      <span className="num">
                        {tool.plan}
                        {tool.failed ? ` · ${t.usageFailed}` : now - tool.at > USAGE_OLD && ` · ${t.usageOld(lasted(now - tool.at))}`}
                      </span>
                    </div>
                    {tool.windows.map((one) => (
                      <Meter
                        key={one.window}
                        id="usage"
                        label={t.windows[one.window] ?? one.window}
                        share={Math.min(1, one.used / 100)}
                        detail={one.resets_at ? t.resets(lasted(one.resets_at - now)) : ""}
                      />
                    ))}
                  </div>
                ))}
              </div>
            </section>
          )}

          {sample.gpus.length > 0 && (
            <section aria-label="GPU">
              <p className="group-label">GPU</p>
              <div className="group">
                {sample.gpus.map((gpu) => (
                  <div className="gpu" key={gpu.index}>
                    <div className="gpu-head">
                      <span className="gpu-name ellipsis">
                        {gpu.index} · {gpu.name}
                      </span>
                      {gpu.temperature !== null && <span className="num">{gpu.temperature}°C</span>}
                    </div>
                    <Meter id="gpu-busy" label={t.gpuBusy} share={gpu.busy} detail="" />
                    <Meter id="gpu-memory" label={t.memory} share={used(gpu.memory_total, gpu.memory_total - gpu.memory_used)} detail={`${fileSize(gpu.memory_used)} / ${fileSize(gpu.memory_total)}`} />
                    {gpu.users.length > 0 && (
                      <div className="gpu-users">
                        {gpu.users.map((user) => (
                          <span className={user.mine ? "chip mine" : "chip"} key={user.name}>
                            {user.name} <span className="num">{fileSize(user.memory)}</span>
                          </span>
                        ))}
                      </div>
                    )}
                  </div>
                ))}
              </div>
            </section>
          )}

          <section aria-label={t.users}>
            <p className="group-label">{t.users}</p>
            <div className="group">
              <div className="user-row head">
                <span>{t.user}</span>
                <span>CPU</span>
                <span>{t.memory}</span>
                <span>GPU</span>
              </div>
              {users.map((user) => (
                <div className={user.mine ? "user-row mine" : "user-row"} key={user.name}>
                  <span className="ellipsis">{user.name}</span>
                  <Part label="CPU" share={sample.cpu.cores > 0 ? user.cpu / sample.cpu.cores : 0} text={cores(user.cpu)} />
                  <Part label={t.memory} share={sample.memory.total > 0 ? user.memory / sample.memory.total : 0} text={fileSize(user.memory)} />
                  {gpuTotal > 0 ? <Part label="GPU" share={user.gpu_memory / gpuTotal} text={user.gpu_memory > 0 ? fileSize(user.gpu_memory) : "–"} /> : <span className="num">–</span>}
                </div>
              ))}
            </div>
          </section>

          <section aria-label={t.jobs}>
            <p className="group-label">{t.jobs}</p>
            {sample.jobs.length === 0 ? (
              <p className="empty-note">{t.noJobs}</p>
            ) : (
              <div className="group">
                {sample.jobs.map((job) => {
                  const body = (
                    <>
                      <span className="job-command ellipsis">{job.command}</span>
                      <span className="job-meta">
                        {job.pane ? job.pane.session : t.outside} · CPU {cores(job.cpu)} · {fileSize(job.memory)}
                        {job.gpu_memory > 0 && ` · GPU ${fileSize(job.gpu_memory)}`} · {lasted(now - job.started)}
                        {job.processes > 1 && ` · ${t.processes(job.processes)}`}
                      </span>
                    </>
                  );
                  return (
                    <div className="job" data-testid="job" key={job.id}>
                      {job.pane ? (
                        <Link className="job-body" to={sessionPath(job.pane.session, job.pane.window, job.pane.pane)}>
                          {body}
                        </Link>
                      ) : (
                        <div className="job-body">{body}</div>
                      )}
                      <button className={watching.includes(job.id) ? "watch on" : "watch"} aria-pressed={watching.includes(job.id)} aria-label={t.tellWhenDone} title={t.tellWhenDone} onClick={() => toggle(job)}>
                        {watching.includes(job.id) ? t.watching : t.watch}
                      </button>
                    </div>
                  );
                })}
              </div>
            )}
          </section>
        </div>
      )}
    </div>
  );
}
