// Which panes have just begun to wait for the user's answer.

import type { Snapshot } from "../api";
import { agentPlaces, isWaiting, type AgentPlace } from "../session/select";

const waiting = (snapshot: Snapshot) => agentPlaces(snapshot.sessions).filter((place) => isWaiting(place.agent));

/** Panes waiting in `next` that were not waiting in `previous`. Nothing on the first listing. */
export function newlyWaiting(previous: Snapshot | null, next: Snapshot): AgentPlace[] {
  if (!previous) return [];
  const before = new Set(waiting(previous).map((place) => place.pane.id));
  return waiting(next).filter((place) => !before.has(place.pane.id));
}

export const waitingCount = (snapshot: Snapshot | null) => (snapshot ? waiting(snapshot).length : 0);
