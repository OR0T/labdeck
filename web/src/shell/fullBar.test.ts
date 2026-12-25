import { describe, expect, it, vi } from "vitest";
import { BAR_HIDE_DELAY_MS, BAR_SHOW_DELAY_MS, BAR_TOUCH_SHOW_MS, FullBar } from "./fullBar";

describe("FullBar", () => {
  it("reveals after hovering the top edge for ~150 ms and cancels if pointer leaves early", () => {
    vi.useFakeTimers();
    try {
      const states: boolean[] = [];
      const bar = new FullBar((shown) => states.push(shown));
      expect(bar.shown).toBe(false);

      // Brief brush across top edge does not show the bar.
      bar.edgeEnter();
      vi.advanceTimersByTime(BAR_SHOW_DELAY_MS - 10);
      bar.edgeLeave();
      vi.advanceTimersByTime(500);
      expect(bar.shown).toBe(false);
      expect(states).toEqual([]);

      // Resting at the top edge for BAR_SHOW_DELAY_MS slides it down.
      bar.edgeEnter();
      vi.advanceTimersByTime(BAR_SHOW_DELAY_MS - 1);
      expect(bar.shown).toBe(false);
      vi.advanceTimersByTime(1);
      expect(bar.shown).toBe(true);
      expect(states).toEqual([true]);

      // Moving into the bar keeps it open; leaving hides it after BAR_HIDE_DELAY_MS.
      bar.barEnter();
      bar.edgeLeave();
      vi.advanceTimersByTime(1000);
      expect(bar.shown).toBe(true);

      bar.barLeave();
      vi.advanceTimersByTime(BAR_HIDE_DELAY_MS - 1);
      expect(bar.shown).toBe(true);
      vi.advanceTimersByTime(1);
      expect(bar.shown).toBe(false);
      expect(states).toEqual([true, false]);
    } finally {
      vi.useRealTimers();
    }
  });

  it("stays shown while a menu is open, a button has keyboard focus, or the bar is dragged", () => {
    vi.useFakeTimers();
    try {
      const bar = new FullBar(() => {});

      // Keyboard focus reveals immediately and holds until blur.
      bar.setFocused(true);
      expect(bar.shown).toBe(true);
      vi.advanceTimersByTime(5000);
      expect(bar.shown).toBe(true);
      bar.setFocused(false);
      vi.advanceTimersByTime(BAR_HIDE_DELAY_MS);
      expect(bar.shown).toBe(false);

      // Open menu holds the bar even after pointer leaves.
      bar.edgeEnter();
      vi.advanceTimersByTime(BAR_SHOW_DELAY_MS);
      bar.barEnter();
      bar.edgeLeave();
      bar.setMenuOpen(true);
      bar.barLeave();
      vi.advanceTimersByTime(5000);
      expect(bar.shown).toBe(true);
      bar.setMenuOpen(false);
      vi.advanceTimersByTime(BAR_HIDE_DELAY_MS);
      expect(bar.shown).toBe(false);

      // Dragging holds the bar until the drag ends.
      bar.setDragging(true);
      expect(bar.shown).toBe(true);
      vi.advanceTimersByTime(5000);
      expect(bar.shown).toBe(true);
      bar.setDragging(false);
      vi.advanceTimersByTime(BAR_HIDE_DELAY_MS);
      expect(bar.shown).toBe(false);
    } finally {
      vi.useRealTimers();
    }
  });

  it("shows for 3 s on touch reveal and hides afterwards unless held", () => {
    vi.useFakeTimers();
    try {
      const bar = new FullBar(() => {});
      bar.revealForTouch();
      expect(bar.shown).toBe(true);
      vi.advanceTimersByTime(BAR_TOUCH_SHOW_MS - 1);
      expect(bar.shown).toBe(true);
      vi.advanceTimersByTime(1);
      expect(bar.shown).toBe(false);

      // If focus moves into the bar during the 3 s window, it stays until focus leaves.
      bar.revealForTouch();
      bar.setFocused(true);
      vi.advanceTimersByTime(BAR_TOUCH_SHOW_MS + 1000);
      expect(bar.shown).toBe(true);
      bar.setFocused(false);
      vi.advanceTimersByTime(BAR_HIDE_DELAY_MS);
      expect(bar.shown).toBe(false);
    } finally {
      vi.useRealTimers();
    }
  });
});
