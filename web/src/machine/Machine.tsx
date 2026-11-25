import { useContext, useEffect, useState } from "react";
import { Link } from "react-router-dom";
import { api, ApiError } from "../api";
import { fileSize } from "../files/format";
import { HostContext } from "../host";
import { unwatch, watch, watched } from "../notices/jobs";
import { sessionPath } from "../session/select";
import { strings } from "../strings";
import { cores, lasted, percent, used } from "./format";
import "../screens/screens.css";
import "./machine.css";

const t = strings.machine;
const EVERY_MS = 5000;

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
  memory: { total: number; available: number };
  disks: { path: string; total: number; available: number }[];
  gpus: Gpu[];
  users: User[];
  jobs: Job[];
}

/** The latest sample, asked for again every few seconds while the page can be seen. */
function useSample() {
  const [sample, setSample] = useState<Sample | null>(null);
  const [error, setError] = useState("");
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
            setSample(found);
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
  return { sample, error };
}

function Meter({ id, label, share, detail }: { id: string; label: string; share: number | null; detail: string }) {
  const value = share === null ? undefined : Math.round(share * 100);
  return (
    <div className="meter" data-testid={`meter-${id}`}>
      <div className="meter-top">
        <span className="meter-label ellipsis">{label}</span>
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

export default function Machine() {
  const host = useContext(HostContext);
  const { sample, error } = useSample();
  const [watching, setWatching] = useState(() => watched().map((job) => job.id));

  function toggle(job: Job) {
    if (watching.includes(job.id)) unwatch(job.id);
    else watch({ id: job.id, command: job.command, pane: job.pane });
    setWatching(watched().map((known) => known.id));
  }

  const now = Date.now() / 1000;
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
              <Meter id="cpu" label="CPU" share={sample.cpu.busy} detail={t.cpuDetail(sample.cpu.cores, sample.cpu.load[0].toFixed(2))} />
              <Meter
                id="memory"
                label={t.memory}
                share={used(sample.memory.total, sample.memory.available)}
                detail={`${fileSize(sample.memory.total - sample.memory.available)} / ${fileSize(sample.memory.total)}`}
              />
              {sample.disks.map((disk) => (
                <Meter key={disk.path} id="disk" label={disk.path} share={used(disk.total, disk.available)} detail={t.left(fileSize(disk.available))} />
              ))}
            </div>
          </section>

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
              {sample.users.map((user) => (
                <div className={user.mine ? "user-row mine" : "user-row"} key={user.name}>
                  <span className="ellipsis">{user.name}</span>
                  <span className="num">{cores(user.cpu)}</span>
                  <span className="num">{fileSize(user.memory)}</span>
                  <span className="num">{user.gpu_memory > 0 ? fileSize(user.gpu_memory) : "–"}</span>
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
