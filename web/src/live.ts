// What both live connections share: noticing a dead socket and a session that is over.

import { UNAUTHORIZED } from "./api";

/** The server pings every 15 s. A socket this quiet is dead even if the browser has not noticed. */
export const SILENT_MS = 40_000;
/** The close code the server uses when the device was signed out. */
export const SIGNED_OUT = 4401;

export function announceSignedOut() {
  window.dispatchEvent(new Event(UNAUTHORIZED));
}

/** After a connection is lost: a session that ran out looks the same as a server that is down. */
export async function askIfSignedOut() {
  try {
    const response = await fetch("/api/auth/state", { credentials: "same-origin" });
    if (response.ok && (await response.json()).authed === false) announceSignedOut();
  } catch {
    // unreachable; the reconnect loop keeps trying
  }
}

export interface SilenceWatch {
  /** Call for every frame that arrives. */
  heard(): void;
  silent(): boolean;
  stop(): void;
}

/** Calls `dead` once the connection has said nothing for `SILENT_MS`. */
export function silenceWatch(dead: () => void): SilenceWatch {
  let last = Date.now();
  const silent = () => Date.now() - last > SILENT_MS;
  const timer = setInterval(() => {
    if (silent()) dead();
  }, 5000);
  return {
    heard() {
      last = Date.now();
    },
    silent,
    stop() {
      clearInterval(timer);
    },
  };
}
