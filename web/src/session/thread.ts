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
  if (item.kind === "question") return { ...item, answered: true };
  return item;
}

function merge(thread: Thread, incoming: (Item | ItemPatch)[], where: "older" | "newer"): Thread {
  const known = new Set(thread.items.map((item) => item.id));
  const waiting = new Map(thread.waiting);
  const fresh: Item[] = [];
  for (const entry of incoming) {
    if (isPatch(entry)) waiting.set(entry.id, entry);
    else if (!known.has(entry.id)) {
      known.add(entry.id);
      fresh.push(entry);
    }
  }
  if (fresh.length === 0 && waiting.size === thread.waiting.size && incoming.length === 0) return thread;
  let items = where === "older" ? [...fresh, ...thread.items] : [...thread.items, ...fresh];
  if (waiting.size > 0) {
    items = items.map((item) => {
      const patch = waiting.get(item.id);
      if (!patch) return item;
      waiting.delete(item.id);
      return patched(item, patch);
    });
  }
  return { items, waiting };
}

/** Adds what the live connection pushed. An item already shown is not added twice. */
export const addNewer = (thread: Thread, incoming: (Item | ItemPatch)[]) => merge(thread, incoming, "newer");

/** Adds a page fetched from further back in the transcript. */
export const addOlder = (thread: Thread, page: (Item | ItemPatch)[]) => merge(thread, page, "older");
