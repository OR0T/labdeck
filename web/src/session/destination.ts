import type { Agent } from "../api";
import { readPref, removePref, writePref } from "../prefs";

/** Claude follows its pane across context changes. Codex also checks the addressed conversation. */
export type Target = Pick<Agent, "kind" | "session_id" | "process_id">;

export const pendingCodex = (target: Target): target is Target & { kind: "codex"; session_id: string } =>
  target.kind === "codex" && !!target.session_id?.startsWith("pending-");

/** A pending id identifies a process, never a thread. Even an observed transition could be /resume.
 * Use a fresh local address on every visit, including after a gap in visibility or connection. */
export function mailbox(pane: string, target: Target): string {
  if (target.kind === "claude") return pane;
  if (!pendingCodex(target)) return `${pane}.${target.kind}.${target.session_id ?? ""}`;
  const process = target.session_id.slice("pending-".length);
  const nonce = crypto.getRandomValues(new Uint32Array(2)).join("-");
  return `${pane}.pending.${process}.${Date.now()}-${nonce}`;
}

// localStorage is shared. Only the sending tab may recover a request whose reply
// hasn't arrived. Its sessionStorage survives a reload in that tab.
export function deliveryTab(create = false): string | undefined {
  try {
    const key = "labdeck.delivery-tab";
    let tab = sessionStorage.getItem(key);
    // Opening a second window can copy the opener's sessionStorage. Detach
    // only that copy, leaving a reload of either window with its own identity.
    if (tab && window.opener && window.opener !== window) {
      try {
        if (window.opener.sessionStorage.getItem(key) === tab) {
          sessionStorage.removeItem(key);
          tab = null;
        }
      } catch {
        // The opener may already have left this origin.
      }
    }
    if (tab || !create) return tab ?? undefined;
    const id = crypto.getRandomValues(new Uint32Array(2)).join("-");
    sessionStorage.setItem(key, id);
    return id;
  } catch {
    return undefined;
  }
}

// Keep only writes that storage could not accept. In particular, a reply to a request
// that outlives its composer must still have somewhere to return the text.
const unsaved = new Map<string, string>();

function storedDraft(key: string): string {
  const draft = readPref<string | { tab: string; text: string } | null>(key, "");
  if (typeof draft === "string") return draft;
  return draft?.tab && draft.tab === deliveryTab() && typeof draft.text === "string" ? draft.text : "";
}

export function draftText(box: string): string {
  return unsaved.get(box) ?? storedDraft(`draft.${box}`);
}

/** A first POST has no stable conversation to return to. Check its tab-owned
 * copy before letting the editor clear the original, even on a storage failure. */
export function savePending(box: string, id: string, text: string, tab?: string): string | undefined {
  if (!tab) return;
  // A previous attempt may still be awaiting manual recovery in this visit.
  const key = draftText(`${box}.unconfirmed`) ? `${box}.${id}.unconfirmed` : `${box}.unconfirmed`;
  writePref(`draft.${key}`, { tab, text });
  if (storedDraft(`draft.${key}`) === text) return key;
}

export function saveDraft(box: string, text: string): boolean {
  const key = `draft.${box}`;
  const tab = text && box.endsWith(".unconfirmed") && deliveryTab(true);
  if (text) writePref(key, tab ? { tab, text } : text);
  else removePref(key);
  const saved = storedDraft(key) === text;
  if (saved) unsaved.delete(box);
  else unsaved.set(box, text);
  return saved;
}

/** Only offer text for explicit recovery on the same pane and process. Older pending
 * addresses are candidates too. A saved mailbox mapping cannot prove their ownership. */
export function previousDrafts(pane: string, process: string, current: string): string[] {
  const prefix = `${pane}.pending.${process}.`;
  const candidates = new Set([`${pane}.first.${process}`, `${pane}.codex.pending-${process}`]);
  for (const box of unsaved.keys()) if (box.startsWith(prefix)) candidates.add(box);
  try {
    const key = "labdeck.draft.";
    for (let i = 0; i < localStorage.length; i++) {
      const name = localStorage.key(i);
      if (name?.startsWith(key + prefix)) candidates.add(name.slice(key.length));
    }
  } catch {
    // Storage may be unavailable in a private window.
  }
  return [...candidates].filter((box) => box !== current && draftText(box).trim()).sort().reverse();
}
