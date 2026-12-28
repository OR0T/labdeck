import type { Item, ItemPatch } from "../api";

/** The items on screen, oldest first, plus results that arrived before their item did. */
export interface Thread {
  items: Item[];
  waiting: Map<string, ItemPatch>;
}

export const emptyThread = (): Thread => ({ items: [], waiting: new Map() });

const isPatch = (entry: Item | ItemPatch): entry is ItemPatch => "patch" in entry;

function patched(item: Item, patch: ItemPatch): Item {
  if (item.kind === "tool") return { ...item, result: patch.result };
  if (item.kind === "question") return { ...item, answered: true, answers: patch.result?.answers };
  return item;
}

const MAX_WAITING = 256;

function merge(thread: Thread, incoming: (Item | ItemPatch)[], where: "older" | "newer"): Thread {
  if (incoming.length === 0) return thread;
  const known = new Set(thread.items.map((item) => item.id));
  let waiting = thread.waiting;
  let waitingCopied = false;
  const fresh: Item[] = [];
  for (const entry of incoming) {
    if (isPatch(entry)) {
      if (!waitingCopied) {
        waiting = new Map(waiting);
        waitingCopied = true;
      }
      waiting.set(entry.id, entry);
    } else if (!known.has(entry.id)) {
      known.add(entry.id);
      fresh.push(entry);
    }
  }
  if (fresh.length === 0 && !waitingCopied) return thread;
  let items = fresh.length === 0 ? thread.items : where === "older" ? [...fresh, ...thread.items] : [...thread.items, ...fresh];
  if (waiting.size > 0 && items.some((item) => waiting.has(item.id))) {
    if (!waitingCopied) {
      waiting = new Map(waiting);
      waitingCopied = true;
    }
    items = items.map((item) => {
      const patch = waiting.get(item.id);
      if (!patch) return item;
      waiting.delete(item.id);
      return patched(item, patch);
    });
  }
  if (waitingCopied && waiting.size > MAX_WAITING) {
    for (const key of waiting.keys()) {
      waiting.delete(key);
      if (waiting.size <= MAX_WAITING) break;
    }
  }
  return { items, waiting };
}

/** Adds what the live connection pushed. An item already shown is not added twice, and one that comes
 *  before it is from further back: an older page brings that one. */
export function addNewer(thread: Thread, incoming: (Item | ItemPatch)[]): Thread {
  const known = new Set(thread.items.map((item) => item.id));
  const met = incoming.reduce((last, entry, index) => (!isPatch(entry) && known.has(entry.id) ? index : last), -1);
  return merge(thread, incoming.filter((entry, index) => index > met || isPatch(entry)), "newer");
}

/** Brings the talk up to date with its latest page, read again; null when the two do not meet. */
export function renew(thread: Thread, page: (Item | ItemPatch)[]): Thread | null {
  const again = new Map(page.flatMap((entry) => (isPatch(entry) ? [] : [[entry.id, entry] as const])));
  if (!thread.items.some((item) => again.has(item.id))) return null;
  return merge({ ...thread, items: thread.items.map((item) => again.get(item.id) ?? item) }, page, "newer");
}

/** Adds a page fetched from further back in the transcript. */
export const addOlder = (thread: Thread, page: (Item | ItemPatch)[]) => merge(thread, page, "older");
