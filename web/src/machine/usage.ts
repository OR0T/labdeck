import { useEffect, useState, useSyncExternalStore } from "react";
import { api, UNAUTHORIZED, withKey } from "../api";

const USAGE_EVERY_MS = 30_000;

export interface Tool {
  name: string;
  plan: string;
  at: number;
  failed: boolean;
  windows: { window: string; used: number; resets_at: number | null }[];
}

// The desktop and all its machine windows share a reading until the last one leaves.
const readers = new Set<() => void>();
let tools: Tool[] = [];
let timer: ReturnType<typeof setInterval> | undefined;
let request: AbortController | undefined;

function show(next: Tool[]) {
  tools = next;
  for (const changed of readers) changed();
}

async function ask() {
  // api.get has no signal. The next tick also serves as the deadline for a stalled fetch.
  request?.abort();
  request = new AbortController();
  const { signal } = request;

  // Let Strict Mode finish its unsubscribe/resubscribe before sending anything.
  await Promise.resolve();
  if (signal.aborted) return;
  if (document.visibilityState !== "visible") return pause();

  const headers = withKey();
  let response: Response | undefined;
  let found: { tools: Tool[] } | undefined;
  try {
    response = await fetch("/api/usage", { credentials: "same-origin", headers, signal });
    if (response.ok && !signal.aborted) found = await response.json();
  } catch {
    // Keep the last reading when the network or the response fails.
  }
  if (signal.aborted) return;
  request = undefined;
  // Neither a reading nor a 401 belongs to a device that signed in meanwhile.
  if (headers["x-labdeck-key"] !== withKey()["x-labdeck-key"]) return show([]);
  if (response?.status === 401) window.dispatchEvent(new Event(UNAUTHORIZED));
  else if (Array.isArray(found?.tools)) show(found.tools);
}

function pause() {
  clearInterval(timer);
  timer = undefined;
  request?.abort();
  request = undefined;
}

function pace() {
  if (document.visibilityState !== "visible") return pause();
  if (timer !== undefined) return;
  void ask();
  timer = setInterval(ask, USAGE_EVERY_MS);
}

function stop() {
  pause();
  document.removeEventListener("visibilitychange", pace);
  window.removeEventListener(UNAUTHORIZED, stop);
  show([]);
}

function subscribe(changed: () => void) {
  readers.add(changed);
  if (readers.size === 1) {
    document.addEventListener("visibilitychange", pace);
    window.addEventListener(UNAUTHORIZED, stop);
    pace();
  }
  return () => {
    readers.delete(changed);
    if (!readers.size) stop();
  };
}

/** How much of the AI subscriptions is used; asked for again every half minute while the page can be seen. */
export function useUsage() {
  return useSyncExternalStore(subscribe, () => tools);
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
