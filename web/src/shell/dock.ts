// The edge of the screen the Dock stands at, as a Mac lets it be chosen. Each device keeps its own.

import { readPref, writePref } from "../prefs";

export const DOCK_SIDES = ["left", "bottom", "right"] as const;
export type DockSide = (typeof DOCK_SIDES)[number];

const CHANGED = "labdeck:dock";

export const chosenDockSide = (): DockSide => {
  const kept = readPref<string>("dock", "bottom");
  return (DOCK_SIDES as readonly string[]).includes(kept) ? (kept as DockSide) : "bottom";
};

export function chooseDockSide(side: DockSide) {
  writePref("dock", side);
  window.dispatchEvent(new Event(CHANGED));
}

export function onDockSide(changed: () => void) {
  window.addEventListener(CHANGED, changed);
  return () => window.removeEventListener(CHANGED, changed);
}
