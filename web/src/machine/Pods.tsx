import { useEffect, useState } from "react";
import { api } from "../api";
import { fileSize } from "../files/format";
import { strings } from "../strings";
import { cores, lasted } from "./format";
import { Meter, Part } from "./Machine";
import { useSeen } from "../shell/seen";

const t = strings.machine;
const EVERY_MS = 3000;
/** A scan older than this says how old it is. */
const OLD = 60;

interface Pod {
  name: string;
  connected: boolean;
  at: number;
  cpu: { used: number; total: number } | null;
  memory: { used: number; total: number } | null;
  gpus: { index: number; busy: number; used: number; total: number; temp: number | null; owners: string[] }[];
  users: { name: string; cpu: number; memory: number; gpu_memory: number; gpus: number }[];
}

/** "140 / 150 GB": the unit once where both have the same. */
function of(used: number, total: number): string {
  const [a, b] = [fileSize(used), fileSize(total)];
  const unit = b.split(" ")[1];
  return a.endsWith(` ${unit}`) ? `${a.split(" ")[0]} / ${b}` : `${a} / ${b}`;
}

const share = (used: number, total: number) => (total > 0 ? Math.min(1, used / total) : null);

/** The cloud pods the lab shares, as the lab's monitor last scanned them. Nothing where there is no monitor. */
export function Pods() {
  const [pods, setPods] = useState<Pod[]>([]);
  const [title, setTitle] = useState("");
  const seen = useSeen();
  useEffect(() => {
    if (!seen) return;
    let over = false;
    const ask = () => document.visibilityState === "visible" && void api.get<{ name: string; pods: Pod[] }>("/api/pods").then((found) => !over && (setPods(found.pods), setTitle(found.name)), () => undefined);
    ask();
    const timer = setInterval(ask, EVERY_MS);
    return () => {
      over = true;
      clearInterval(timer);
    };
  }, [seen]);
  const now = Date.now() / 1000;
  return (
    <>
      {pods.map((pod) => {
        const gpuTotal = pod.gpus.reduce((sum, gpu) => sum + gpu.total, 0);
        return (
          <section aria-label={t.pod(title, pod.name)} key={pod.name}>
            <p className="group-label">
              {t.pod(title, pod.name)}
              {(!pod.connected || now - pod.at > OLD) && (
                <span className="pod-note">
                  {!pod.connected && t.podOff}
                  {now - pod.at > OLD && ` ${t.podOld(lasted(now - pod.at))}`}
                </span>
              )}
            </p>
            {pod.cpu && pod.memory && (
              <div className="group">
                <Meter id="pod-cpu" label="CPU" share={share(pod.cpu.used, pod.cpu.total)} detail={t.podCores(cores(pod.cpu.used), cores(pod.cpu.total))} />
                <Meter id="pod-memory" label={t.memory} share={share(pod.memory.used, pod.memory.total)} detail={`${fileSize(pod.memory.used)} / ${fileSize(pod.memory.total)}`} />
              </div>
            )}
            {pod.gpus.length > 0 && (
              <div className="group">
                {pod.gpus.map((gpu) => (
                  <div className="pod-gpu" data-testid="pod-gpu" key={gpu.index}>
                    <span className="num">GPU {gpu.index}</span>
                    <Part label={t.gpuBusy} share={gpu.busy / 100} text={`${Math.round(gpu.busy)}%`} />
                    <Part label={t.memory} share={share(gpu.used, gpu.total) ?? 0} text={of(gpu.used, gpu.total)} />
                    <span className="num">{gpu.temp !== null && `${gpu.temp}°C`}</span>
                    <span className="pod-owners ellipsis">{gpu.owners.join(", ")}</span>
                  </div>
                ))}
              </div>
            )}
            {pod.users.length > 0 && pod.cpu && pod.memory && (
              <div className="group">
                <div className="user-row head">
                  <span>{t.user}</span>
                  <span>CPU</span>
                  <span>{t.memory}</span>
                  <span>GPU</span>
                </div>
                {pod.users.map((user) => (
                  <div className="user-row" data-testid="pod-user" key={user.name}>
                    <span className="ellipsis">{user.name}</span>
                    <Part label="CPU" share={share(user.cpu, pod.cpu!.total) ?? 0} text={cores(user.cpu)} />
                    <Part label={t.memory} share={share(user.memory, pod.memory!.total) ?? 0} text={fileSize(user.memory)} />
                    {gpuTotal > 0 ? <Part label="GPU" share={user.gpu_memory / gpuTotal} text={user.gpu_memory > 0 ? fileSize(user.gpu_memory) : "–"} /> : <span className="num">–</span>}
                  </div>
                ))}
              </div>
            )}
          </section>
        );
      })}
    </>
  );
}
