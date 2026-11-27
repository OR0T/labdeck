import { useEffect, useState } from "react";
import { api } from "../api";

const USAGE_EVERY_MS = 30_000;

export interface Tool {
  name: string;
  plan: string;
  at: number;
  failed: boolean;
  windows: { window: string; used: number; resets_at: number | null }[];
}

/** How much of the AI subscriptions is used; asked for again every half minute while the page can be seen. */
export function useUsage() {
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

/** How busy the server is, in the few numbers a status line has room for. */
export interface Load {
  cpu: { cores: number; busy: number | null; load: [number, number, number] };
  memory: { total: number; available: number };
  disks: { path: string; total: number; available: number }[];
  gpus: { index: number; busy: number | null; memory_used: number; memory_total: number }[];
}

const LOAD_EVERY_MS = 10_000;

/** Asked for again every ten seconds while the page can be seen. */
export function useLoad(): Load | null {
  const [load, setLoad] = useState<Load | null>(null);
  useEffect(() => {
    let timer: ReturnType<typeof setInterval> | undefined;
    let over = false;
    let busy: number | null = null;
    const ask = () =>
      void api.get<Load>("/api/machine").then(
        (found) => {
          if (over) return;
          // A reading with no machine time since the last one tells nothing new about the CPU.
          busy = found.cpu.busy ?? busy;
          setLoad({ ...found, cpu: { ...found.cpu, busy } });
        },
        () => undefined,
      );
    const pace = () => {
      clearInterval(timer);
      timer = undefined;
      if (document.visibilityState !== "visible") return;
      ask();
      timer = setInterval(ask, LOAD_EVERY_MS);
    };
    pace();
    document.addEventListener("visibilitychange", pace);
    return () => {
      over = true;
      clearInterval(timer);
      document.removeEventListener("visibilitychange", pace);
    };
  }, []);
  return load;
}
