import { useEffect, useRef, useState } from "react";
import { api } from "../api";
import { strings } from "../strings";
import type { Workspace } from "./types";
import { reason, type Change } from "./usePrograms";

const t = strings.programs;
const SLOW_MS = 3000;
/** An agent can think this long between two steps. */
const LATELY_S = 300;

/** Whether the agent's tools were used lately, by whomever: an agent may also run in the terminal,
 * or somewhere no window of labdeck shows. */
export function useLately(control: Workspace["control"]) {
  const [lately, setLately] = useState(false);
  useEffect(() => {
    const left = control.used === null ? 0 : LATELY_S - control.used;
    setLately(left > 0);
    if (left <= 0) return;
    const timer = setTimeout(() => setLately(false), left * 1000);
    return () => clearTimeout(timer);
  }, [control]);
  return lately;
}

/** 멈춤 and 계속 of one workspace. A press of 멈춤 is sent at once, whatever is on its way. */
export function useStop(workspace: string, change: Change) {
  /** What was asked for and not answered yet. */
  const [asked, setAsked] = useState<boolean | null>(null);
  const [slow, setSlow] = useState(false);
  const [error, setError] = useState("");
  const wish = useRef<boolean | null>(null);
  const last = useRef(0);

  async function pause(paused: boolean) {
    const mine = ++last.current;
    wish.current = paused;
    setAsked(paused);
    setSlow(false);
    setError("");
    const timer = setTimeout(() => mine === last.current && setSlow(paused), SLOW_MS);
    try {
      await change(() => api.post<Workspace>(`/api/programs/workspaces/${workspace}/control`, { paused }));
    } catch (e) {
      if (mine === last.current) setError(paused ? t.pauseFailed(reason(e)) : t.resumeFailed(reason(e)));
    }
    clearTimeout(timer);
    if (mine === last.current) {
      setAsked(null);
      setSlow(false);
    } else if (!paused && wish.current) {
      // The server may have heard of this 계속 after the 멈춤 that was pressed later.
      void pause(true);
    }
  }

  return { asked, slow, error, pause };
}
