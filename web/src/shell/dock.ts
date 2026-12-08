// The Dock: the edge of the screen it stands at, as a Mac lets it be chosen, and whether it is kept
// in a strip of its own beside the windows or put away, leaving them its room. Each device keeps
// its own. A mouse calls a Dock put away out with its pointer, so it starts put away at the bottom;
// a finger cannot, so a touch screen starts with it kept, at the edge where the screen has more
// room to give: the left when it is wider than it is tall, the bottom when it is held upright.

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

/** Whether the Dock is kept in a strip of its own. */
export const dockKept = (): boolean => readPref<boolean | null>("dockKept", null) ?? !withMouse();

export function keepDock(kept: boolean) {
  writePref("dockKept", kept);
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
