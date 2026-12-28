import type { Agent } from "../api";
import { readPref, writePref } from "../prefs";

/** A queued request always keeps the agent it was addressed to, even if tmux reuses the pane. */
export type Target = Pick<Agent, "kind" | "session_id">;

/** Codex has no rollout until the first message. Remember just that first assignment per
 *  pane so the draft and pending sends survive it, but never follow /new or /resume. */
export function mailbox(pane: string, target: Target, processId?: string): string {
  const { kind, session_id: id } = target;
  if (kind === "codex" && processId && id) {
    const first = readPref<{ process: string; id?: string } | null>(`first.${pane}`, null);
    const initial = first?.process === processId ? !first.id || first.id === id : id.startsWith("pending-");
    if (initial) return `${pane}.first.${processId}`;
  }
  return !id && kind === "claude" ? pane : `${pane}.${kind}.${id ?? ""}`;
}

/** Called after rendering, only when the active agent changes. */
export function rememberFirst(pane: string, target: Target, processId?: string) {
  if (target.kind !== "codex" || !processId || !target.session_id) return;
  const key = `first.${pane}`;
  const first = readPref<{ process: string; id?: string } | null>(key, null);
  if (target.session_id.startsWith("pending-")) {
    if (first?.process !== processId) writePref(key, { process: processId });
  } else if (first?.process === processId && !first.id) {
    writePref(key, { process: processId, id: target.session_id });
  }
}
