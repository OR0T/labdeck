import { useCallback, useEffect, useRef, useState, useSyncExternalStore } from "react";
import { api, ApiError } from "../api";
import { useEvents, useEventsClient } from "../events-context";
import { useSeen } from "../shell/seen";
import type { ProgramsOverview, Workspace } from "./types";

/** The event stream tells of changes; this is for one that was missed. */
const POLL_MS = 5000;

const watchTab = (changed: () => void) => {
  document.addEventListener("visibilitychange", changed);
  return () => document.removeEventListener("visibilitychange", changed);
};
/** Whether this can be seen: its window, and the browser's tab. */
export function useVisible(): boolean {
  const tab = useSyncExternalStore(watchTab, () => document.visibilityState === "visible");
  return useSeen() && tab;
}

export const reason = (error: unknown) => (error instanceof ApiError ? error.message : String(error));

/** Changes something about the workspaces; what comes back of a workspace is shown at once. */
export type Change = <T>(work: () => Promise<T>) => Promise<T>;

/** The workspaces as the server has them, asked again when it says that something changed. */
export function usePrograms() {
  const client = useEventsClient();
  const { connected } = useEvents();
  const visible = useVisible();
  const [data, setData] = useState<ProgramsOverview | null>(null);
  const [failed, setFailed] = useState(false);
  const asking = useRef(false);
  const again = useRef(false);
  /** Counts the changes made here: an answer asked for before one of them is out of date. */
  const changes = useRef(0);

  const load = useCallback(async () => {
    again.current = true;
    if (asking.current) return;
    asking.current = true;
    while (again.current) {
      again.current = false;
      const at = changes.current;
      try {
        const found = await api.get<ProgramsOverview>("/api/programs");
        if (at !== changes.current) again.current = true;
        else setData(found);
        setFailed(false);
      } catch {
        setFailed(true);
      }
    }
    asking.current = false;
  }, []);

  useEffect(() => {
    if (!visible) return;
    void load();
    const timer = setInterval(() => void load(), POLL_MS);
    const drop = client.onPrograms(() => void load());
    return () => {
      clearInterval(timer);
      drop();
    };
  }, [client, load, visible, connected]);

  const change: Change = useCallback(
    async (work) => {
      try {
        const made = await work();
        changes.current++;
        const now = made as Partial<Workspace> | undefined;
        if (now?.id && now.control) {
          setData((data) => data && { ...data, workspaces: data.workspaces.map((one) => (one.id === now.id ? (now as Workspace) : one)) });
        }
        return made;
      } finally {
        void load();
      }
    },
    [load],
  );

  return { data, setData, failed, change };
}
