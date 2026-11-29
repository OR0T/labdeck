// Handwriting over the pages of another tool (Sunlight). The relay adds this script to the
// tool's page; where its pages are and which item is shown come from the tool's description
// (`/__labdeck/ink.json`), so nothing here knows the tool.

import { InkLayer } from "./layer";
import type { Notes } from "./model";
import { Notebook } from "./notebook";
import { inkToolbar } from "./toolbar";
import { InkTools } from "./tools";

interface Settings {
  pages: string;
  number: string;
  first: number;
  kind?: string | null;
  plain?: string | null;
  paper: string;
}

class Stale extends Error {}
/** A request the browser keeps alive after the page is left may carry at most 64 KB. */
const KEPT_ALIVE = 60_000;

function bookOf(id: string) {
  const url = `/__labdeck/notes?paper=${encodeURIComponent(id)}`;
  return new Notebook({
    async load() {
      const answer = await fetch(url, { cache: "no-store" });
      if (!answer.ok) throw new Error(String(answer.status));
      return (await answer.json()) as Notes;
    },
    async save(notes, leaving) {
      const body = JSON.stringify(notes);
      const answer = await fetch(url, { method: "PUT", headers: { "content-type": "application/json" }, body, keepalive: leaving && body.length < KEPT_ALIVE });
      if (answer.status === 409) throw new Stale();
      if (!answer.ok) throw new Error(String(answer.status));
      return (await answer.json()) as { rev: number };
    },
    stale: (error) => error instanceof Stale,
  });
}

/** What is open for the item on screen. */
interface Open {
  id: string;
  book: Notebook;
  layers: Map<HTMLElement, InkLayer>;
  close(): void;
}

function start(settings: Settings) {
  const tools = new InkTools();
  const which = new RegExp(settings.paper);
  let open: Open | null = null;

  /** The notebook's name for a page element. */
  const keyOf = (element: HTMLElement): string | null => {
    const index = Number(element.dataset[settings.number]);
    if (!Number.isInteger(index)) return null;
    const number = index - settings.first + 1;
    const variant = settings.kind ? element.dataset[settings.kind] : undefined;
    return variant !== undefined && variant !== (settings.plain ?? variant) ? `t${number}` : String(number);
  };

  // The tool builds its pages when it likes (and again on every zoom): layers follow.
  const scan = () => {
    // Layers come once the notes are here, so nothing is written on an empty copy of them.
    if (!open || open.book.status === "loading") return;
    for (const [element, layer] of open.layers) {
      if (element.isConnected) {
        layer.keep();
        continue;
      }
      layer.destroy();
      open.layers.delete(element);
    }
    for (const element of document.querySelectorAll<HTMLElement>(settings.pages)) {
      const key = open.layers.has(element) ? null : keyOf(element);
      if (key) open.layers.set(element, new InkLayer(element, key, open.book, tools));
    }
  };
  let asked = false;
  new MutationObserver(() => {
    if (asked) return;
    asked = true;
    requestAnimationFrame(() => {
      asked = false;
      // A tool may change the address without saying so (pushState): it is looked at again
      // whenever its page changes.
      route();
      scan();
    });
  }).observe(document.documentElement, { childList: true, subtree: true });

  const show = (id: string): Open => {
    const book = bookOf(id);
    const float = document.createElement("div");
    float.className = "ink-float";
    const bar = inkToolbar(tools, book);
    const status = document.createElement("span");
    status.className = "ink-status";
    status.setAttribute("role", "status");
    float.append(bar.element, status);
    document.body.append(float);
    const stop = book.subscribe(() => {
      status.textContent = book.replaced
        ? "다른 기기의 필기와 합쳤습니다"
        : { loading: "", saved: "저장됨", saving: "저장 중", failed: "저장 실패" }[book.status];
      status.classList.toggle("bad", book.status === "failed" || book.replaced);
    });
    status.addEventListener("click", () => void book.flush());
    const now: Open = {
      id,
      book,
      layers: new Map(),
      close() {
        void book.flush(true);
        stop();
        for (const layer of now.layers.values()) layer.destroy();
        bar.destroy();
        float.remove();
        book.dispose();
      },
    };
    book.load().then(
      () => open === now && scan(),
      () => {
        status.textContent = "필기를 불러오지 못했습니다";
        status.classList.add("bad");
      },
    );
    return now;
  };

  function route() {
    const id = which.exec(location.hash)?.[1] ?? null;
    if (id === (open?.id ?? null)) return;
    open?.close();
    open = id ? show(id) : null;
  }
  window.addEventListener("hashchange", route);
  window.addEventListener("popstate", route);
  // What is not saved yet goes out when the page is left or hidden.
  document.addEventListener("visibilitychange", () => {
    if (document.visibilityState === "hidden") void open?.book.flush(true);
    else void open?.book.back();
  });
  window.addEventListener("pagehide", () => void open?.book.flush(true));
  route();
}

fetch("/__labdeck/ink.json")
  .then((answer) => (answer.ok ? (answer.json() as Promise<Settings>) : Promise.reject(new Error(String(answer.status)))))
  .then(start, () => undefined);
