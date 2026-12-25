// What both live connections share: noticing a dead socket and a session that is over.

import { UNAUTHORIZED, withKey } from "./api";

/** The server pings every 15 s. A socket this quiet is dead even if the browser has not noticed. */
export const SILENT_MS = 40_000;
/** How long the server has to answer a ping from the page, which it answers at once. */
export const ANSWER_MS = 3_000;
/** The close code the server uses when the device was signed out. */
export const SIGNED_OUT = 4401;

export function announceSignedOut() {
  window.dispatchEvent(new Event(UNAUTHORIZED));
}

/** After a connection is lost: a session that ran out looks the same as a server that is down. */
export async function askIfSignedOut() {
  try {
    const response = await fetch("/api/auth/state", { credentials: "same-origin", headers: withKey() });
    if (response.ok && (await response.json()).authed === false) announceSignedOut();
  } catch {
    // unreachable; the reconnect loop keeps trying
  }
}

export interface SilenceWatch {
  /** Call for every frame that arrives. */
  heard(): void;
  silent(): boolean;
  /** Sends a ping with `send` and calls `dead` if nothing arrives within `ANSWER_MS`. For a page
   *  shown again: the way to the server may have died while it was hidden, which the socket
   *  does not hear of. */
  ask(send: (text: string) => void): void;
  stop(): void;
}

/** Calls `dead` once the connection has said nothing for `SILENT_MS`, or has not answered a ping. */
export function silenceWatch(dead: () => void): SilenceWatch {
  let last = Date.now();
  let answered = true;
  let answer: ReturnType<typeof setTimeout> | null = null;
  const silent = () => Date.now() - last > SILENT_MS;
  const timer = setInterval(() => {
    if (silent()) dead();
  }, 5000);
  return {
    heard() {
      last = Date.now();
      answered = true;
    },
    silent,
    ask(send) {
      answered = false;
      send(JSON.stringify({ type: "ping" }));
      if (answer) clearTimeout(answer);
      answer = setTimeout(() => {
        answer = null;
        if (!answered) dead();
      }, ANSWER_MS);
    },
    stop() {
      clearInterval(timer);
      if (answer) clearTimeout(answer);
    },
  };
}
