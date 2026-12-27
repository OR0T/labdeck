import { useCallback, useEffect, useRef, useState, type PointerEvent as ReactPointerEvent } from "react";
import { readPref, writePref } from "../prefs";
import { targetIndexFromSlots, type SlotRect } from "./spaces";

const MOUSE_DRAG_PX = 6;
const TOUCH_HOLD_MS = 280;
const TOUCH_SLOP_PX = 10;

export interface RowDrag {
  from: number;
  to: number;
  dx: number;
  /** Width + gap of the dragged item, used to shift siblings aside. */
  step: number;
}

interface Options {
  count: number;
  /** Returns each item's current bounding rect (left, width) in viewport coordinates. */
  measure: () => SlotRect[];
  /** Gap between adjacent items in pixels. */
  gap: number;
  onCommit: (from: number, to: number) => void;
  onDragChange?: (drag: RowDrag | null) => void;
  /** Ignore pointerdowns whose target matches this selector (e.g. close buttons). */
  ignoreSelector?: string;
}

/**
 * Horizontal drag-reordering for a row of items (desktop cards, menu bar desktop names, or tabs).
 * Mouse drags start after 6 px; touch drags start after a 280 ms press-and-hold; Escape cancels.
 */
export function useRowReorder({ count, measure, gap, onCommit, onDragChange, ignoreSelector }: Options) {
  const [drag, setDrag] = useState<RowDrag | null>(null);
  const suppressClick = useRef(false);
  const activeCleanup = useRef<(() => void) | null>(null);
  const latest = useRef({ count, measure, gap, onCommit, onDragChange });
  latest.current = { count, measure, gap, onCommit, onDragChange };

  useEffect(() => () => activeCleanup.current?.(), []);

  const updateDrag = useCallback((next: RowDrag | null) => {
    setDrag(next);
    latest.current.onDragChange?.(next);
  }, []);

  const consumeSuppressedClick = useCallback(() => {
    if (!suppressClick.current) return false;
    suppressClick.current = false;
    return true;
  }, []);

  const onItemPointerDown = useCallback(
    (index: number, event: ReactPointerEvent<HTMLElement>) => {
      if (latest.current.count < 2) return;
      if (event.pointerType === "mouse" && event.button !== 0) return;
      if (ignoreSelector && (event.target as Element).closest(ignoreSelector)) return;
      activeCleanup.current?.();
      suppressClick.current = false;

      const target = event.currentTarget;
      const pointerId = event.pointerId;
      const isTouch = event.pointerType === "touch";
      if (!isTouch && target.tagName === "A") event.preventDefault();
      const x0 = event.clientX;
      const y0 = event.clientY;
      let started = false;
      let slots: SlotRect[] = [];
      let step = 0;
      let current: RowDrag | null = null;
      let holdTimer: ReturnType<typeof setTimeout> | null = null;
      let lastX = x0;

      const startDrag = () => {
        if (started) return;
        started = true;
        suppressClick.current = true;
        slots = latest.current.measure();
        if (slots.length < 2 || index >= slots.length) {
          finish(false);
          return;
        }
        step = slots[index].width + latest.current.gap;
        try {
          target.setPointerCapture(pointerId);
        } catch {
          // Synthetic pointer events in tests may not have an active pointer id to capture.
        }
        const dx = lastX - x0;
        current = { from: index, to: targetIndexFromSlots(slots, index, dx), dx, step };
        updateDrag(current);
      };

      const onMove = (moved: PointerEvent) => {
        if (moved.pointerId !== pointerId) return;
        lastX = moved.clientX;
        const dx = moved.clientX - x0;
        const dy = moved.clientY - y0;
        if (!started) {
          if (isTouch) {
            if (Math.hypot(dx, dy) > TOUCH_SLOP_PX) finish(false);
            return;
          }
          if (Math.abs(dx) < MOUSE_DRAG_PX) return;
          startDrag();
          return;
        }
        if (moved.cancelable) moved.preventDefault();
        const to = targetIndexFromSlots(slots, index, dx);
        current = { from: index, to, dx, step };
        updateDrag(current);
      };

      const onUp = (ended: PointerEvent) => {
        if (ended.pointerId !== pointerId) return;
        finish(started && ended.type === "pointerup");
      };

      const onKey = (keyEvent: KeyboardEvent) => {
        if (keyEvent.key !== "Escape") return;
        if (!started) return;
        keyEvent.preventDefault();
        keyEvent.stopImmediatePropagation();
        finish(false, false);
      };

      const onContextMenu = (menuEvent: Event) => {
        if (started || isTouch) menuEvent.preventDefault();
      };

      const cleanup = () => {
        if (holdTimer) {
          clearTimeout(holdTimer);
          holdTimer = null;
        }
        window.removeEventListener("pointermove", onMove);
        window.removeEventListener("pointerup", onUp);
        window.removeEventListener("pointercancel", onUp);
        window.removeEventListener("keydown", onKey, true);
        target.removeEventListener("contextmenu", onContextMenu);
        if (activeCleanup.current === cleanup) activeCleanup.current = null;
      };

      const finish = (commit: boolean, released = true) => {
        const done = current;
        cleanup();
        if (started) {
          try {
            if (target.hasPointerCapture(pointerId)) target.releasePointerCapture(pointerId);
          } catch {
            // Ignore if already released.
          }
          updateDrag(null);
          // The click that follows letting go is not one on whatever is under the pointer by
          // then: a card, the desktop behind it. It may come some moments later (WebKit), or
          // never; the next press ends the wait.
          const clear = () => {
            const end = () => {
              clearTimeout(timer);
              window.removeEventListener("click", swallow, true);
              window.removeEventListener("pointerdown", end, true);
              suppressClick.current = false;
            };
            const swallow = (click: MouseEvent) => {
              click.preventDefault();
              click.stopImmediatePropagation();
              end();
            };
            const timer = setTimeout(end, 300);
            window.addEventListener("click", swallow, true);
            window.addEventListener("pointerdown", end, true);
          };
          if (released) clear();
          else {
            // Given up with the button still down: letting it go is not a click on the item.
            const letGo = (ended: PointerEvent) => {
              if (ended.pointerId !== pointerId) return;
              window.removeEventListener("pointerup", letGo, true);
              window.removeEventListener("pointercancel", letGo, true);
              clear();
            };
            window.addEventListener("pointerup", letGo, true);
            window.addEventListener("pointercancel", letGo, true);
          }
        }
        if (commit && done && done.from !== done.to) {
          latest.current.onCommit(done.from, done.to);
        }
      };

      activeCleanup.current = cleanup;
      window.addEventListener("pointermove", onMove, { passive: false });
      window.addEventListener("pointerup", onUp);
      window.addEventListener("pointercancel", onUp);
      window.addEventListener("keydown", onKey, true);
      target.addEventListener("contextmenu", onContextMenu);

      if (isTouch) {
        holdTimer = setTimeout(() => {
          holdTimer = null;
          startDrag();
        }, TOUCH_HOLD_MS);
      }
    },
    [ignoreSelector, updateDrag],
  );

  return { drag, onItemPointerDown, consumeSuppressedClick };
}

const ORDER_EVENT = "labdeck:tab-order-changed";

/** Keeps an order and tells every open window. */
export function saveOrder(prefKey: string, next: string[]) {
  writePref(prefKey, next);
  window.dispatchEvent(new CustomEvent(ORDER_EVENT, { detail: prefKey }));
}

/** Persists a custom tab key order in localStorage and synchronises across open windows. */
export function useSavedOrder(prefKey: string): [string[], (next: string[]) => void] {
  const [order, setOrder] = useState<string[]>(() => readPref<string[]>(prefKey, []));
  useEffect(() => {
    const sync = (event: Event) => {
      const detail = (event as CustomEvent<string>).detail;
      if (!detail || detail === prefKey) setOrder(readPref<string[]>(prefKey, []));
    };
    window.addEventListener(ORDER_EVENT, sync);
    return () => window.removeEventListener(ORDER_EVENT, sync);
  }, [prefKey]);
  const save = useCallback(
    (next: string[]) => {
      setOrder(next);
      saveOrder(prefKey, next);
    },
    [prefKey],
  );
  return [order, save];
}
