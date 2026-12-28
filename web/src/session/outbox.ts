// What has been sent to an agent and is not in the transcript yet. It is shown at the end of
// the talk meanwhile, and kept on this device, so that nothing typed is lost.
// The queue key identifies an agent session. Only the HTTP request addresses a tmux pane.

import { useSyncExternalStore } from "react";
import { api, ApiError, idPath, type Item } from "../api";
import { readPref, removePref, writePref } from "../prefs";
import { strings } from "../strings";
import type { Target } from "./destination";

export interface Sent {
  id: string;
  text: string;
  /** The last item of the talk when it was sent: the transcript can only have it after that one. */
  after: string | null;
  /** Items that equal messages sent before it have taken. */
  skip: string[];
  /** The server has taken it. */
  posted: boolean;
}

/** A message as the transcript gives it back may have other line ends and spaces, and Claude Code
 *  writes its own mark in place of a picture's path. */
const bare = (text: string) =>
  text
    .replace(/\[Image #\d+\]|\/\S+\.(?:png|jpe?g|gif|webp)\b/gi, "")
    .replace(/\s+/g, " ")
    .trim();

/** Which items of the talk are messages that were sent (item id → sent id), and which are still to come. */
export function match(entries: Sent[], items: Item[]): { left: Sent[]; claimed: Map<string, string> } {
  const claimed = new Map<string, string>();
  const left: Sent[] = [];
  for (const entry of entries) {
    const from = entry.after === null ? 0 : items.findIndex((item) => item.id === entry.after) + 1;
    const wanted = bare(entry.text);
    let found: string | undefined;
    for (let i = from; i < items.length && !found; i++) {
      const item = items[i];
      if (item.kind === "user" && !claimed.has(item.id) && !entry.skip.includes(item.id) && bare(item.text) === wanted) found = item.id;
    }
    if (found) claimed.set(found, entry.id);
    else left.push(entry);
  }
  return { left, claimed };
}

const NONE: Sent[] = [];
const lists = new Map<string, Sent[]>();
const errors = new Map<string, string>();
/** What this page is sending now. */
const onTheWay = new Set<string>();
/** Sent behind one that was refused: not to be sent at all. */
const called = new Set<string>();
const chains = new Map<string, Promise<void>>();
const boxes = new Map<string, Set<(text: string) => void>>();
const listeners = new Set<() => void>();
let count = 0;
/** A page that is reloaded or closed breaks its requests, which says nothing of what the server did. */
let leaving = false;
window.addEventListener("pagehide", () => (leaving = true));
window.addEventListener("pageshow", () => (leaving = false));

function subscribe(listener: () => void) {
  listeners.add(listener);
  return () => void listeners.delete(listener);
}

function list(pane: string): Sent[] {
  let kept = lists.get(pane);
  if (!kept) {
    const stored = readPref<Sent[]>(`sent.${pane}`, NONE);
    if (!Array.isArray(stored) || !stored.length) return NONE;
    lists.set(pane, (kept = stored));
  }
  return kept;
}

function keep(pane: string, next: Sent[]) {
  if (next.length) {
    lists.set(pane, next);
    writePref(`sent.${pane}`, next);
  } else {
    lists.delete(pane);
    removePref(`sent.${pane}`);
  }
  for (const listener of listeners) listener();
}

function say(pane: string, error: string) {
  errors.set(pane, error);
  for (const listener of listeners) listener();
}

/** Puts text back into the message box, in front of what was typed since. */
function giveBack(pane: string, texts: string[]) {
  const text = texts.join("\n");
  const open = boxes.get(pane);
  if (open?.size) for (const box of open) box(text);
  else {
    const draft = readPref(`draft.${pane}`, "");
    writePref(`draft.${pane}`, draft ? `${text}\n${draft}` : text);
  }
}

function send(pane: string, text: string, after: string | null, destination?: { pane: string; target: Target }) {
  const id = `sent:${Date.now().toString(36)}:${++count}`;
  onTheWay.add(id);
  errors.delete(pane);
  keep(pane, [...list(pane), { id, text, after, skip: [], posted: false }]);
  const post = async () => {
    if (called.delete(id)) return;
    try {
      await api.post(`/api/panes/${idPath(destination?.pane ?? pane)}/message`, { text, ...destination?.target });
      onTheWay.delete(id);
      keep(pane, list(pane).map((entry) => (entry.id === id ? { ...entry, posted: true } : entry)));
    } catch (e) {
      // No answer at all: WebKit breaks the requests of a page being reloaded just before it says
      // the page is going, so the page has a moment to go.
      if (e instanceof ApiError && e.status === 0) await new Promise((done) => setTimeout(done, 1000));
      onTheWay.delete(id);
      if (leaving && e instanceof ApiError && e.status === 0) return;
      // Those waiting behind it are not sent either: they would arrive without the one before.
      const behind = list(pane).filter((entry) => onTheWay.has(entry.id));
      for (const entry of behind) {
        called.add(entry.id);
        onTheWay.delete(entry.id);
      }
      const gone = new Set([id, ...behind.map((entry) => entry.id)]);
      keep(pane, list(pane).filter((entry) => !gone.has(entry.id)));
      giveBack(pane, [text, ...behind.map((entry) => entry.text)]);
      say(pane, e instanceof ApiError ? e.message : String(e));
    }
  };
  const queued = (chains.get(pane) ?? Promise.resolve()).then(post);
  chains.set(pane, queued);
  void queued.finally(() => {
    if (chains.get(pane) === queued) chains.delete(pane);
  });
}

/** The transcript has these now. */
function taken(pane: string, claimed: Map<string, string>) {
  const gone = new Set(claimed.values());
  if (!list(pane).some((entry) => gone.has(entry.id))) return;
  keep(
    pane,
    list(pane)
      .filter((entry) => !gone.has(entry.id))
      .map((entry) => ({ ...entry, skip: [...entry.skip, ...claimed.keys()] })),
  );
}

/** Ends the wait for what has not shown. What the server took is dropped; what a page that went
 *  away may or may not have sent goes back into the box. */
function expire(pane: string) {
  const over = list(pane).filter((entry) => !onTheWay.has(entry.id));
  if (!over.length) return;
  keep(pane, list(pane).filter((entry) => onTheWay.has(entry.id)));
  const unknown = over.filter((entry) => !entry.posted);
  if (!unknown.length) return;
  giveBack(pane, unknown.map((entry) => entry.text));
  say(pane, strings.chat.unconfirmed);
}

/** Too far back to be looked for: what the server took is no longer shown as on its way. */
function forget(pane: string, old: Sent[]) {
  const gone = new Set(old.filter((entry) => entry.posted).map((entry) => entry.id));
  if (gone.size) keep(pane, list(pane).filter((entry) => !gone.has(entry.id)));
}

/** A command such as /clear starts another session, whose transcript does not have it. */
function dropCommands(pane: string) {
  keep(pane, list(pane).filter((entry) => !entry.text.startsWith("/")));
}

export const outbox = {
  list,
  send,
  taken,
  expire,
  forget,
  dropCommands,
  giveBack,
  error: (pane: string) => errors.get(pane) ?? "",
  /** A message box of the pane, to take back what could not be sent. Returns the undo. */
  onBack(pane: string, box: (text: string) => void) {
    const open = boxes.get(pane) ?? new Set();
    boxes.set(pane, open.add(box));
    return () => {
      open.delete(box);
      if (!open.size) boxes.delete(pane);
    };
  },
};

export const useSent = (pane: string) => useSyncExternalStore(subscribe, () => list(pane));
export const useSendError = (pane: string) => useSyncExternalStore(subscribe, () => errors.get(pane) ?? "");
