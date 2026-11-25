// Whether Enter in the message box sends, or starts a new line.

export interface Heights {
  /** `window.innerHeight` */
  inner: number;
  /** `visualViewport.height` */
  visible: number;
  /** `visualViewport.scale` */
  scale: number;
}

/** An on-screen keyboard covers far more than this; a hardware keyboard's shortcut bar covers less. */
const KEYBOARD_PX = 120;

/**
 * Enter sends only where a new line can still be typed some other way: on a wide screen
 * with a hardware keyboard (Shift+Enter). An on-screen keyboard has no such key, so while
 * one is up Enter stays a new line and the button sends.
 */
export function enterSends(wide: boolean, heights: Heights | null): boolean {
  if (!wide) return false;
  if (!heights) return true;
  return heights.inner - heights.visible * heights.scale <= KEYBOARD_PX;
}

export function currentHeights(): Heights | null {
  const view = window.visualViewport;
  return view ? { inner: window.innerHeight, visible: view.height, scale: view.scale } : null;
}
