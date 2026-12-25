import { useCallback, useEffect, useRef, useState } from "react";
import { api, ApiError } from "../api";
import { toolAddress, type Opened } from "../reviews/address";
import { strings } from "../strings";
import { retryIn } from "./state";

const t = strings.programs;
/** The way in from outside takes a while to come up. */
const OPENING_MS = 1500;
const OPENING_TRIES = 80;
/** A page in the frame that has not connected by now will not. */
const CONNECT_MS = 40_000;
/** A connection that held this long was a good one. */
const HELD_MS = 10_000;

export type Reach = "idle" | "asking" | "opening" | "loading" | "on" | "lost" | "taken" | "failed";

/**
 * The connection to a display. xpra shows it in one page at a time: the one opened last has it,
 * and another connects again only while nobody took it since, which the server knows.
 * `active` is whether it can be seen; it connects only then, and stays connected.
 */
export function useViewer(id: string, on: boolean, active: boolean, address: (base: string, attempt: number) => string) {
  const [viewer] = useState(() => Math.random().toString(36).slice(2) + Math.random().toString(36).slice(2));
  const [now, setNow] = useState<{ reach: Reach; why: string; url: string; attempt: number }>({ reach: "idle", why: "", url: "", attempt: 0 });
  const attempt = useRef(0);
  const failures = useRef(0);
  const due = useRef(0);
  const heldSince = useRef(0);
  const lost = useRef(0);
  const makeAddress = useRef(address);
  makeAddress.current = address;

  const lose = useCallback((mine: number) => {
    if (mine !== attempt.current || mine === lost.current) return;
    lost.current = mine;
    if (heldSince.current && Date.now() - heldSince.current > HELD_MS) failures.current = 0;
    heldSince.current = 0;
    due.current = Date.now() + retryIn(failures.current++);
    setNow((now) => ({ ...now, reach: "lost" }));
  }, []);

  const connect = useCallback(
    async (take: boolean) => {
      const mine = ++attempt.current;
      heldSince.current = 0;
      const set = (next: { reach: Reach; why?: string; url?: string }) => mine === attempt.current && setNow((now) => ({ ...now, why: "", attempt: mine, ...next }));
      set({ reach: "asking" });
      try {
        for (let left = OPENING_TRIES; mine === attempt.current; left--) {
          const opened = await api.post<Opened>(`/api/programs/workspaces/${encodeURIComponent(id)}/open`, { viewer, take });
          const base = toolAddress(opened, window.location.hostname, window.location.port, "/");
          if (base && base !== "wait") return void set({ reach: "loading", url: makeAddress.current(base, mine) });
          if (!base || !left) return void set({ reach: "failed", why: t.viewerFailed, url: "" });
          set({ reach: "opening" });
          await new Promise((done) => setTimeout(done, OPENING_MS));
        }
      } catch (error) {
        const { status, code, message } = error instanceof ApiError ? error : new ApiError(0, "", "");
        if (code === "taken") set({ reach: "taken", url: "" });
        // Out of reach, or the display is off for now: it is tried again.
        else if (status === 0 || status === 404 || status >= 500) lose(mine);
        else set({ reach: "failed", why: message, url: "" });
      }
    },
    [id, viewer, lose],
  );

  const { reach } = now;
  useEffect(() => {
    if (!on || !active) return;
    if (reach === "idle") void connect(true);
    if (reach !== "lost") return;
    const timer = setTimeout(() => void connect(false), Math.max(0, due.current - Date.now()));
    return () => clearTimeout(timer);
  }, [on, active, reach, now.attempt, connect]);
  useEffect(() => {
    if (reach !== "loading") return;
    const mine = attempt.current;
    const timer = setTimeout(() => lose(mine), CONNECT_MS);
    return () => clearTimeout(timer);
  }, [reach, now.attempt, lose]);
  useEffect(
    () => () => {
      attempt.current++;
    },
    [],
  );

  /** What the page in the frame says of its connection. */
  const told = useCallback(
    (from: string, connected: boolean) => {
      if (from !== String(attempt.current)) return;
      if (!connected) return lose(attempt.current);
      heldSince.current ||= Date.now();
      setNow((now) => (now.reach === "loading" ? { ...now, reach: "on" } : now));
    },
    [lose],
  );

  return { ...now, told, take: useCallback(() => void connect(true), [connect]) };
}
