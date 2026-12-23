// Outside, a tool is reached through a tunnel of its own that takes some seconds to come up.
// It is asked for when the tool is listed, so it is there by the time the tool is opened.

import { api } from "../api";
import { relays } from "./address";

/** Asks for the tunnel of every port it is given, once each. */
export function warmer(hostname: string, start: (port: number) => void): (ports: number[]) => void {
  const asked = new Set<number>();
  return (ports) => {
    if (relays(hostname)) return;
    for (const port of ports) {
      if (asked.has(port)) continue;
      asked.add(port);
      start(port);
    }
  };
}

export const warm = warmer(window.location.hostname, (port) => void api.post("/api/relay/open", { port, ahead: true }).catch(() => undefined));
