import { useEffect, useState } from "react";
import { baseName } from "../files/format";
import { strings } from "../strings";
import { appOf, spaceOf, type Win } from "./windows";

/** What a window is called: the thing it shows, or its application. */
export function titleOf(path: string): string {
  const [place, query = ""] = path.split("?");
  const session = /^\/s\/([^/]+)/.exec(place)?.[1];
  if (session) return decodeURIComponent(session);
  const file = new URLSearchParams(query).get("path");
  if (file && (place === "/files/view" || place === "/papers/view")) return baseName(file);
  const review = place === "/reviews/open" && new URLSearchParams(query).get("name");
  const mark = new URLSearchParams(query).get("mark");
  if (review) return mark ? `${review} · ${mark}` : review;
  if (place === "/programs/view" || place.startsWith("/programs/w/")) return new URLSearchParams(query).get("name") || strings.programs.viewerTitle;
  return strings.desktop.apps[appOf(path)];
}

/**
 * Which windows have their content. One has it from the first time it is seen until it is closed:
 * put away or on another desktop it keeps its state, scroll position, input and connections. One
 * never yet seen (on another desktop when the page was opened) has none until it is visited.
 */
export function useMountedWindows(windows: readonly Win[], current: number, overview: boolean): ReadonlySet<number> {
  const isActive = (win: Win) => (overview && spaceOf(win) === current) || (!win.min && spaceOf(win) === current);
  const [mounted, setMounted] = useState<Set<number>>(() => new Set(windows.filter(isActive).map((w) => w.id)));

  useEffect(() => {
    setMounted((prev) => {
      const next = new Set(windows.filter((win) => prev.has(win.id) || isActive(win)).map((win) => win.id));
      return next.size === prev.size && [...next].every((id) => prev.has(id)) ? prev : next;
    });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [windows, current, overview]);

  return mounted;
}

const MAX_LIST_CHILDREN = 60;

/**
 * Clones a mounted same-origin window element into an inert, non-semantic visual snapshot for the
 * current desktop's card. Returns `null` if the window hosts a cross-origin iframe (whose pixels
 * cannot be copied and whose live node is displayed in the spread below).
 */
export function captureWindowSnapshot(source: HTMLElement): { root: HTMLElement; scrolls: Array<{ node: HTMLElement; top: number; left: number }> } | null {
  if (source.querySelector("iframe")) return null;

  const clone = document.createElement("div");
  clone.className = "space-snap-frame";
  if (source.dataset.front === "true") clone.dataset.front = "true";
  if (source.dataset.full === "true") clone.dataset.full = "true";

  const scrolls: Array<{ node: HTMLElement; top: number; left: number }> = [];

  const copySubtree = (src: Element): Node | null => {
    const tag = src.tagName;
    if (tag === "SCRIPT" || tag === "STYLE" || tag === "IFRAME") return null;
    if (
      src.classList.contains("spread-title") ||
      src.classList.contains("spread-close") ||
      src.classList.contains("win-size") ||
      src.classList.contains("win-bar-edge")
    ) {
      return null;
    }

    const dup = src.cloneNode(false) as HTMLElement;
    dup.removeAttribute("id");
    dup.removeAttribute("role");
    dup.removeAttribute("data-testid");
    dup.removeAttribute("aria-label");
    dup.removeAttribute("aria-labelledby");
    dup.removeAttribute("aria-describedby");
    dup.removeAttribute("tabindex");
    dup.removeAttribute("contenteditable");
    dup.removeAttribute("autofocus");

    if (tag === "CANVAS") {
      const srcCanvas = src as HTMLCanvasElement;
      const dstCanvas = dup as HTMLCanvasElement;
      dstCanvas.width = srcCanvas.width;
      dstCanvas.height = srcCanvas.height;
      try {
        const ctx = dstCanvas.getContext("2d");
        if (ctx && srcCanvas.width > 0 && srcCanvas.height > 0) ctx.drawImage(srcCanvas, 0, 0);
      } catch {
        // Ignore tainted or lost-context canvases.
      }
      return dstCanvas;
    }

    if (tag === "INPUT") {
      const srcInput = src as HTMLInputElement;
      const dstInput = dup as HTMLInputElement;
      dstInput.defaultValue = srcInput.value;
      dstInput.value = srcInput.value;
      dstInput.defaultChecked = srcInput.checked;
      dstInput.checked = srcInput.checked;
      dstInput.disabled = true;
      return dstInput;
    }
    if (tag === "TEXTAREA") {
      const srcArea = src as HTMLTextAreaElement;
      const dstArea = dup as HTMLTextAreaElement;
      dstArea.defaultValue = srcArea.value;
      dstArea.value = srcArea.value;
      dstArea.disabled = true;
      return dstArea;
    }
    if (tag === "SELECT") {
      (dup as HTMLSelectElement).disabled = true;
    }

    if (src instanceof HTMLElement && (src.scrollTop > 0 || src.scrollLeft > 0)) {
      scrolls.push({ node: dup, top: src.scrollTop, left: src.scrollLeft });
    }

    // Cap huge virtual/file lists so capturing a window stays O(1) even with thousands of rows.
    let copied = 0;
    for (let child = src.firstChild; child; child = child.nextSibling) {
      if (child.nodeType === Node.ELEMENT_NODE) {
        if (copied >= MAX_LIST_CHILDREN) break;
        const next = copySubtree(child as Element);
        if (next) {
          dup.appendChild(next);
          copied++;
        }
      } else if (child.nodeType === Node.TEXT_NODE) {
        dup.appendChild(document.createTextNode(child.textContent ?? ""));
      }
    }
    return dup;
  };

  for (let child = source.firstElementChild; child; child = child.nextElementSibling) {
    const next = copySubtree(child);
    if (next) clone.appendChild(next);
  }
  return { root: clone, scrolls };
}
