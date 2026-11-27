import { readPref, writePref } from "../prefs";

const KEY = "sessions.seen";

/** How a session was last looked at (its window, pane and view), as the query of its address. */
export function remembered(session: string): string {
  const query = readPref<Record<string, string>>(KEY, {})[session];
  return query ? `?${query}` : "";
}

export function remember(session: string, params: URLSearchParams) {
  const query = new URLSearchParams(params);
  // The column beside it is not the session's own.
  query.delete("r");
  const all = readPref<Record<string, string>>(KEY, {});
  if ((all[session] ?? "") === query.toString()) return;
  writePref(KEY, { ...all, [session]: query.toString() });
}
