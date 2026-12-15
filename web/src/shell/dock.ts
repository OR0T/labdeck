// The Dock: the edge of the screen it stands at, as a Mac lets it be chosen. Each device keeps its
// own. It has no strip of its own: it waits past its edge and comes out over the windows, or is
// kept out over them. Left to the screen, it is at the bottom, and on a touch screen lying wider
// than tall at the left.

import { readPref, removePref, writePref } from "../prefs";

export const DOCK_SIDES = ["left", "bottom", "right"] as const;
export type DockSide = (typeof DOCK_SIDES)[number];

const CHANGED = "labdeck:dock";
const MOUSE = "(hover: hover) and (pointer: fine)";
const LYING = "(orientation: landscape)";

/** Whether the screen is used with a mouse, whose pointer can rest at an edge. */
export const withMouse = () => window.matchMedia(MOUSE).matches;

/** The edge chosen in Settings, or null while it is left to the screen. */
export const keptDockSide = (): DockSide | null => {
  const chosen = readPref<string | null>("dock", null);
  return (DOCK_SIDES as readonly string[]).includes(chosen ?? "") ? (chosen as DockSide) : null;
};

export const chosenDockSide = (): DockSide => keptDockSide() ?? (!withMouse() && window.matchMedia(LYING).matches ? "left" : "bottom");

/** Chooses the edge, or with null leaves it to the screen again. */
export function chooseDockSide(side: DockSide | null) {
  if (side) writePref("dock", side);
  else removePref("dock");
  window.dispatchEvent(new Event(CHANGED));
}

/** Whether the Dock is kept out over the windows, rather than hiding by itself. */
export const dockKept = (): boolean => readPref<boolean>("dockPinned", false) === true;

export function keepDock(kept: boolean) {
  writePref("dockPinned", kept);
  window.dispatchEvent(new Event(CHANGED));
}

/** Tells of a choice made here, of a mouse that came or went, and of the screen turned. */
export function onDock(changed: () => void) {
  const watched = [MOUSE, LYING].map((query) => window.matchMedia(query));
  window.addEventListener(CHANGED, changed);
  for (const media of watched) media.addEventListener("change", changed);
  return () => {
    window.removeEventListener(CHANGED, changed);
    for (const media of watched) media.removeEventListener("change", changed);
  };
}
