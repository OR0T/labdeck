import { readPref, writePref } from "../prefs";

/** How a wide screen is laid out: the menu at the side, or a desktop with windows. */
export type Layout = "classic" | "desktop";

const CHANGED = "labdeck:layout";

/** A wide screen is a desktop unless the side menu was asked for. */
export const chosenLayout = (): Layout => (readPref<string>("layout", "desktop") === "classic" ? "classic" : "desktop");

export function chooseLayout(layout: Layout) {
  writePref("layout", layout);
  window.dispatchEvent(new Event(CHANGED));
}

export function onLayout(changed: () => void) {
  window.addEventListener(CHANGED, changed);
  return () => window.removeEventListener(CHANGED, changed);
}
