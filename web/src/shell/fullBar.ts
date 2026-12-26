// Auto-hiding title bar state for a full window (.win[data-full="true"]).
// Slides down after hovering the top edge for ~150 ms, hides shortly after the pointer leaves,
// stays while a bar menu is open, a bar button has keyboard focus, or the bar is being dragged,
// and stays for 3 s when revealed by touch (short drag down or tap on the slim top handle).

// Kept by its pin, it does none of this: it stays, in room of its own. Each device keeps its own
// choice, for all its full windows.

import { readPref, writePref } from "../prefs";

const CHANGED = "labdeck:full-bar";

export const barKept = (): boolean => readPref<boolean>("fullBarPinned", false) === true;

export function keepBar(kept: boolean) {
  writePref("fullBarPinned", kept);
  window.dispatchEvent(new Event(CHANGED));
}

export function onBarKept(changed: () => void) {
  window.addEventListener(CHANGED, changed);
  return () => window.removeEventListener(CHANGED, changed);
}

export const BAR_SHOW_DELAY_MS = 150;
export const BAR_HIDE_DELAY_MS = 350;
/** From the bar into a page in a frame, whose tabs under the bar take a moment to reach: where the
 *  pointer is in there is not told. */
export const BAR_FRAME_HIDE_MS = 1500;
export const BAR_TOUCH_SHOW_MS = 3000;
export const BAR_TOUCH_PULL_PX = 18;

export class FullBar {
  private _shown = false;
  private inEdge = false;
  private inBar = false;
  private focused = false;
  private menuOpen = false;
  private dragging = false;
  private showTimer: ReturnType<typeof setTimeout> | null = null;
  private hideTimer: ReturnType<typeof setTimeout> | null = null;

  constructor(private readonly onChange: (shown: boolean) => void) {}

  get shown(): boolean {
    return this._shown;
  }

  private held(): boolean {
    return this.inBar || this.focused || this.menuOpen || this.dragging;
  }

  private clearShow() {
    if (this.showTimer !== null) {
      clearTimeout(this.showTimer);
      this.showTimer = null;
    }
  }

  private clearHide() {
    if (this.hideTimer !== null) {
      clearTimeout(this.hideTimer);
      this.hideTimer = null;
    }
  }

  private setShown(next: boolean) {
    if (this._shown === next) return;
    this._shown = next;
    this.onChange(next);
  }

  private scheduleHide(delay = BAR_HIDE_DELAY_MS) {
    this.clearHide();
    if (!this._shown || this.inEdge || this.held()) return;
    this.hideTimer = setTimeout(() => {
      this.hideTimer = null;
      if (!this.inEdge && !this.held()) this.setShown(false);
    }, delay);
  }

  /** Called when a window becomes full: keep the bar up if the pointer is already on it. */
  enterFull(pointerInBar: boolean) {
    this.clearShow();
    this.clearHide();
    this.inEdge = false;
    this.inBar = pointerInBar;
    this.focused = false;
    this.menuOpen = false;
    this.dragging = false;
    this.setShown(pointerInBar);
  }

  edgeEnter() {
    this.inEdge = true;
    this.clearHide();
    if (this._shown || this.showTimer !== null) return;
    this.showTimer = setTimeout(() => {
      this.showTimer = null;
      if (this.inEdge) this.setShown(true);
    }, BAR_SHOW_DELAY_MS);
  }

  edgeLeave() {
    this.inEdge = false;
    this.clearShow();
    this.scheduleHide();
  }

  barEnter() {
    this.inBar = true;
    this.clearShow();
    this.clearHide();
  }

  barLeave(intoFrame = false) {
    this.inBar = false;
    this.scheduleHide(intoFrame ? BAR_FRAME_HIDE_MS : BAR_HIDE_DELAY_MS);
  }

  setFocused(on: boolean) {
    this.focused = on;
    if (on) {
      this.clearShow();
      this.clearHide();
      this.setShown(true);
    } else {
      this.scheduleHide();
    }
  }

  setMenuOpen(on: boolean) {
    this.menuOpen = on;
    if (on) {
      this.clearShow();
      this.clearHide();
      this.setShown(true);
    } else {
      this.scheduleHide();
    }
  }

  setDragging(on: boolean) {
    this.dragging = on;
    if (on) {
      this.clearShow();
      this.clearHide();
      this.setShown(true);
    } else {
      this.scheduleHide();
    }
  }

  /** Touch reveal (tap on slim handle or short pull down from top edge): shows for 3 s. */
  revealForTouch() {
    this.clearShow();
    this.clearHide();
    this.setShown(true);
    this.scheduleHide(BAR_TOUCH_SHOW_MS);
  }

  reset() {
    this.clearShow();
    this.clearHide();
    this.inEdge = false;
    this.inBar = false;
    this.focused = false;
    this.menuOpen = false;
    this.dragging = false;
    this.setShown(false);
  }
}
