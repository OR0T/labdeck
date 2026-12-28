// What has been sent to an agent and is not in the transcript yet. It is shown at the end of
// the talk meanwhile, and kept on this device, so that nothing typed is lost.
// A queue belongs to a Claude pane or a Codex conversation.

import { useSyncExternalStore } from "react";
import { api, ApiError, idPath, type Item } from "../api";
import { readPref, removePref, writePref } from "../prefs";
import { deliveryTab, draftText, pendingCodex, saveDraft, savePending, type Target } from "./destination";

export interface Sent {
  id: string;
  tab?: string;
  text: string;
  /** The last item of the talk when it was sent: the transcript can only have it after that one. */
  after: string | null;
  /** Items that equal messages sent before it have taken. */
  skip: string[];
  /** The request left this tab. A reload can interrupt its response. */
  dispatched?: boolean;
  /** Stop showing the row as sending, but keep the original for manual recovery. */
  expired?: boolean;
  /** The server has taken it. */
  posted: boolean;
}

const inFlight = new Set<string>();
const recoverable = (entry: Sent) => entry.posted || !entry.tab || entry.tab === deliveryTab();

/** A restored message can be reconciled by the transcript, never by sending it again.
 * While this page still has the request, wait for its actual response. */
export const canMatch = (entry: Sent) => entry.posted || (entry.dispatched === true && !inFlight.has(entry.id) && recoverable(entry));

const compact = (text: string) => text.replace(/\s+/g, " ").trim();

/** Claude can replace a picture's full path with a numbered mark. Preserve
 * literal paths in the transcript and never treat part of a URL as a path. */
function confirms(sent: string, received: string) {
  const text = compact(received);
  if (text === sent) return true;
  if (!text.includes("[Image #")) return false;
  return text.replace(/\[Image #\d+\]/g, "[Image]") ===
    sent.replace(/(^| )\/\S+\.(?:png|jpe?g|gif|webp)(?= |$)/gi, "$1[Image]");
}

/** Which items of the talk are messages that were sent (item id → sent id), and which are still to come. */
export function match(entries: Sent[], items: Item[]): { left: Sent[]; claimed: Map<string, string> } {
  const claimed = new Map<string, string>();
  const left: Sent[] = [];
  for (const entry of entries) {
    if (entry.expired) continue;
    const from = entry.after === null ? 0 : items.findIndex((item) => item.id === entry.after) + 1;
    // Waiting behind another POST, or still missing the page with the boundary:
    // an older identical user message is not evidence that this one was sent.
    if (!canMatch(entry) || (entry.after !== null && from === 0)) {
      left.push(entry);
      continue;
    }
    // Without an acknowledgement, a fuzzy match could discard the only copy.
    let wanted: string | undefined;
    let found: string | undefined;
    for (let i = from; i < items.length && !found; i++) {
      const item = items[i];
      if (item.kind !== "user" || claimed.has(item.id) || entry.skip.includes(item.id)) continue;
      if (item.text === entry.text || (entry.posted && confirms(wanted ??= compact(entry.text), item.text))) found = item.id;
    }
    if (found) claimed.set(found, entry.id);
    else left.push(entry);
  }
  return { left, claimed };
}

const NONE: Sent[] = [];
const lists = new Map<string, Sent[]>();
const errors = new Map<string, string>();
// The head may already be at the server. Everything behind it is still cancellable.
interface Job {
  entry: Sent;
  destination?: Destination;
  recovery?: string;
  started?: boolean;
  unlisten?: () => void;
}
const queues = new Map<string, Job[]>();
// Several views can be looking at one process. A pending address has no safe second recipient.
const pendingPosts = new Map<string, string>();
const boxes = new Map<string, Set<(text: string) => void>>();
const listeners = new Set<() => void>();
let returned = 0;
let count = 0;
/** A page that is reloaded or closed breaks its requests, which says nothing of what the server did. */
let leaving = false;
window.addEventListener("pagehide", () => {
  leaving = true;
  for (const [box, queue] of queues) withdraw(box, queue, queue[0]?.started ? 1 : 0, stopped);
});
window.addEventListener("pageshow", () => (leaving = false));

function subscribe(listener: () => void) {
  listeners.add(listener);
  return () => void listeners.delete(listener);
}

function notify() {
  for (const listener of listeners) listener();
}

function stored(pane: string): Sent[] {
  const entries = readPref<Sent[]>(`sent.${pane}`, NONE);
  return Array.isArray(entries) ? entries : NONE;
}

function list(pane: string): Sent[] {
  let kept = lists.get(pane);
  if (!kept) {
    // Cache even an empty snapshot. A later write in another tab is not a reload here.
    kept = stored(pane).filter(recoverable);
    lists.set(pane, kept);
  }
  return kept;
}

const isPending = (box: string) => box.split(".")[1] === "pending";
// A message beginning with an attachment path is not a slash command.
const keepAfterReset = (entry: Sent) => !entry.posted || !/^\/[\w-]+(?:\s|$)/.test(entry.text);

function keep(pane: string, next: Sent[]) {
  const previous = lists.get(pane) ?? NONE;
  lists.set(pane, next);
  if (errors.get(pane) === uncertain && next.every((entry) => entry.posted)) errors.delete(pane);
  // A pending visit has its own recovery copy, made before enqueueing.
  if (!isPending(pane)) {
    // Replace only our snapshot. Other tabs may have added entries since we opened.
    const known = new Set(previous.map((entry) => entry.id));
    const others = stored(pane).filter((entry) => !known.has(entry.id));
    if (next.length || others.length) writePref(`sent.${pane}`, [...others, ...next]);
    else removePref(`sent.${pane}`);
  }
  notify();
}

/** Keep undelivered text if storage failed. A detached list backed by storage can be read again. */
function release(pane: string) {
  if (boxes.has(pane) || queues.has(pane)) return;
  errors.delete(pane);
  if (isPending(pane)) {
    lists.delete(pane);
    for (const [key, owner] of pendingPosts) {
      if (owner === pane) {
        pendingPosts.delete(key);
        notify();
      }
    }
    return;
  }
  const entries = lists.get(pane);
  if (!entries) return;
  const remaining = entries.filter(keepAfterReset);
  if (remaining.length !== entries.length) keep(pane, remaining);
  if (JSON.stringify(stored(pane).filter(recoverable)) === JSON.stringify(remaining)) lists.delete(pane);
}

function say(pane: string, error: string) {
  errors.set(pane, error);
  notify();
}

/** Puts text back into the message box, in front of what was typed since. */
function giveBack(pane: string, texts: string[]) {
  const text = texts.join("\n");
  const open = boxes.get(pane);
  if (open?.size) for (const box of open) box(text);
  else {
    const draft = draftText(pane);
    saveDraft(pane, draft ? `${text}\n${draft}` : text);
    returned++;
    notify();
  }
}

interface Destination {
  pane: string;
  target: Target;
  signal?: AbortSignal;
  /** Recheck the transcript boundary when a queued request actually starts. */
  lastItem?: { readonly current: string | null };
}

const stopped = "현재 대화를 확인할 수 없어 대기 중인 글을 보내지 않았습니다.";
const uncertain = "전송 여부를 확인하지 못했습니다. 다시 보내기 전에 대화 기록을 확인하세요.";

/** A missing message also invalidates the ones waiting behind it. Return them in order,
 * even if a request ahead of them has not received a response yet. */
function withdraw(box: string, queue: Job[], from: number, reason: string) {
  if (from < 0) return;
  const back = queue.splice(from);
  if (!back.length) return;
  for (const job of back) job.unlisten?.();
  const gone = new Set(back.map(({ entry }) => entry.id));
  keep(box, list(box).filter((entry) => !gone.has(entry.id)));
  giveBack(box, back.map(({ entry }) => entry.text));
  // A refusal can arrive after the editor closes or storage fills up. Keep
  // the first POST's durable copy until the returned draft is on disk.
  const recovery = back[0].recovery;
  if (recovery && readPref<string | null>(`draft.${box}`, null) === draftText(box)) saveDraft(recovery, "");
  say(box, reason);
}

async function drain(box: string, queue: Job[], pending: string | null) {
  let accepted = false;
  while (queue.length) {
    const { entry, destination, unlisten, recovery } = queue[0];
    unlisten?.();
    if (leaving || destination?.signal?.aborted || document.visibilityState !== "visible") {
      withdraw(box, queue, 0, stopped);
      break;
    }
    queue[0].started = true;
    const after = destination?.lastItem ? destination.lastItem.current : entry.after;
    let lost = false;
    inFlight.add(entry.id);
    try {
      // Persist the boundary at dispatch. The rest of the queue has not been sent.
      if (!pending) keep(box, list(box).map((item) => item.id === entry.id ? { ...item, after, dispatched: true } : item));
      // Once posted, only the server can say whether the request was taken.
      await api.post(`/api/panes/${idPath(destination?.pane ?? box)}/message`, { text: entry.text, ...destination?.target });
    } catch (e) {
      // Reading or decoding the response can also fail after a successful POST.
      lost = e instanceof ApiError ? e.status === 0 || e.status === 408 || e.status >= 500
        : e instanceof TypeError || e instanceof SyntaxError || (e instanceof DOMException && e.name === "AbortError");
      if (!lost) {
        withdraw(box, queue, 0, e instanceof ApiError ? e.message : String(e));
        break;
      }
    } finally {
      inFlight.delete(entry.id);
    }
    queue.shift();
    if (!lost) {
      accepted = true;
      if (recovery) saveDraft(recovery, "");
      keep(box, list(box).map((item) => item.id === entry.id ? { ...item, after, posted: true } : item));
    } else if (queue.length) {
      // Losing the response is not a refusal. Return only the unsent tail.
      withdraw(box, queue, 0, uncertain);
    } else {
      // Refresh the snapshot for an echo received before the failure. A pending
      // address has no transcript and keeps only its private recovery copy.
      lists.set(box, pending ? [] : [...list(box)]);
      say(box, uncertain);
    }
  }
  queues.delete(box);
  if (pending && !accepted) {
    pendingPosts.delete(pending);
    notify();
  }
  release(box);
}

/** False leaves the submitted text in the editor. Never enqueue a second pending request. */
function send(box: string, text: string, after: string | null, destination?: Destination): boolean {
  const pending = destination && pendingCodex(destination.target) ? `${destination.pane}.${destination.target.session_id}` : null;
  const signal = destination?.signal;
  if (leaving || signal?.aborted || document.visibilityState !== "visible") return false;
  if (pending && (pendingPosts.has(pending) || list(box).length)) return false;
  const tab = deliveryTab(true);
  const id = `sent:${tab ?? ""}:${Date.now().toString(36)}:${++count}`;
  const entry: Sent = { id, tab, text, after, skip: [], posted: false };
  const job: Job = { entry, destination };
  if (pending) {
    job.recovery = savePending(box, id, text, tab);
    if (!job.recovery) {
      say(box, "복구용 사본을 저장할 수 없어 보내지 않았습니다. 입력한 글은 그대로 남아 있습니다.");
      return false;
    }
    pendingPosts.set(pending, box);
  }
  const queue = queues.get(box) ?? [];
  if (!queues.has(box)) {
    queues.set(box, queue);
    queueMicrotask(() => void drain(box, queue, pending));
  }
  queue.push(job);
  if (signal) {
    const cancel = () => withdraw(box, queue, queue.indexOf(job), stopped);
    signal.addEventListener("abort", cancel);
    job.unlisten = () => signal.removeEventListener("abort", cancel);
  }
  errors.delete(box);
  keep(box, [...list(box), entry]);
  return true;
}

/** The transcript has these now. */
function taken(pane: string, claimed: Map<string, string>) {
  const gone = new Set(claimed.values());
  if (!list(pane).some((entry) => gone.has(entry.id))) return;
  keep(
    pane,
    list(pane)
      .filter((entry) => !gone.has(entry.id))
      .map((entry) => entry.expired ? entry : { ...entry, skip: [...entry.skip, ...claimed.keys()] }),
  );
}

/** A timeout cannot prove a refusal. Never put an interrupted send in a live draft. */
function expire(pane: string) {
  const onTheWay = new Set(queues.get(pane)?.map(({ entry }) => entry.id));
  const over = list(pane).filter((entry) => !entry.expired && !onTheWay.has(entry.id));
  if (!over.length) return;
  keep(pane, list(pane).flatMap((entry) => {
    if (entry.expired || onTheWay.has(entry.id)) return [entry];
    return entry.posted ? [] : [{ ...entry, expired: true }];
  }));
  if (over.some((entry) => !entry.posted)) say(pane, uncertain);
}

/** Too far back to be looked for: what the server took is no longer shown as on its way. */
function forget(pane: string, old: Sent[]) {
  const gone = new Set(old.filter((entry) => entry.posted).map((entry) => entry.id));
  if (gone.size) keep(pane, list(pane).filter((entry) => !gone.has(entry.id)));
}

/** A command such as /clear starts another session, whose transcript does not have it. */
function dropCommands(pane: string) {
  const entries = list(pane);
  const kept = entries.filter(keepAfterReset);
  if (kept.length !== entries.length) keep(pane, kept);
}

/** Read old first-conversation boxes directly. Never adopt their queue or
 * assignment, and recheck the selected entry after the confirmation dialog. */
function interrupted(box: string, live?: Sent[]) {
  const read = () => live ? list(box) : stored(box);
  const available = (entry: Sent) => entry?.posted === false && typeof entry.text === "string" && !!entry.text.trim()
    && recoverable(entry) && !queues.get(box)?.some((job) => job.entry.id === entry.id);
  return (live ?? stored(box)).filter(available).map(({ id, tab, text }) => {
    const selected = (entry: Sent) => available(entry) && entry.id === id && entry.tab === tab && entry.text === text;
    return {
      key: `${box}:${id}`,
      unconfirmed: true,
      read: () => read().some(selected) ? text : "",
      clear() {
        const entries = read();
        const index = entries.findIndex(selected);
        if (index < 0) return;
        const rest = entries.filter((_, i) => i !== index);
        if (live) keep(box, rest);
        else if (rest.length) writePref(`sent.${box}`, rest);
        else removePref(`sent.${box}`);
      },
    };
  });
}

export const outbox = {
  list,
  send,
  taken,
  expire,
  forget,
  dropCommands,
  giveBack,
  interrupted,
  error: (pane: string) => errors.get(pane) ?? "",
  /** A message box of the pane, to take back what could not be sent. Returns the undo. */
  onBack(pane: string, box: (text: string) => void) {
    const open = boxes.get(pane) ?? new Set();
    boxes.set(pane, open.add(box));
    return () => {
      open.delete(box);
      if (!open.size) boxes.delete(pane);
      release(pane);
    };
  },
};

export const useSent = (pane: string) => useSyncExternalStore(subscribe, () => list(pane));
export const useSendError = (pane: string) => useSyncExternalStore(subscribe, () => errors.get(pane) ?? "");
export const useReturned = () => useSyncExternalStore(subscribe, () => returned);
export const usePendingPost = (pane: string, process?: string) =>
  useSyncExternalStore(subscribe, () => pendingPosts.get(`${pane}.pending-${process}`));
