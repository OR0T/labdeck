import type { Snapshot } from "../api";
import { readPref, removePref, writePref } from "../prefs";
import { saveOrder } from "../shell/useRowReorder";

/** The tmux id of every session shown, by the name it had: a name changes, the id does not. */
const ids = new Map<string, string>();

/** What a session shown under this name is called now. A name nothing is known of stays as it is. */
export function nameNow(snapshot: Snapshot | null, name: string): string {
  const sessions = snapshot?.sessions ?? [];
  // A tmux that is gone: the next one counts its ids from the start.
  if (snapshot && !sessions.length) ids.clear();
  const named = sessions.find((session) => session.name === name);
  if (named) ids.set(name, named.id);
  const id = ids.get(name);
  return named ? name : (sessions.find((session) => session.id === id)?.name ?? name);
}

/** What this device remembers under a session's name goes on under its new one. */
export function moveRemembered(from: string, to: string) {
  const last = readPref<unknown>(`last.${from}`, null);
  if (last) writePref(`last.${to}`, last);
  removePref(`last.${from}`);
  const { [from]: seen, ...others } = readPref<Record<string, string>>("sessions.seen", {});
  if (seen !== undefined) writePref("sessions.seen", { ...others, [to]: seen });
  const order = readPref<string[]>("tab-order.sessions", []);
  if (order.includes(from)) saveOrder("tab-order.sessions", order.filter((name) => name !== to).map((name) => (name === from ? to : name)));
}
