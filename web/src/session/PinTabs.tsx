import { useEffect, useState } from "react";
import { readPref, writePref } from "../prefs";
import { strings } from "../strings";

const CHANGED = "labdeck:tabs-pinned";

/** Whether a row of tabs stays down instead of waiting as an edge (session.css, .tabs-by-edge):
 *  one choice on this device for every row of its kind, so the other windows follow when one is
 *  changed. */
export function usePinnedTabs(kind: "terminal" | "review"): [boolean, () => void] {
  const key = `${kind}-tabs-pinned`;
  const [pinned, setPinned] = useState(() => readPref<boolean>(key, false) === true);
  useEffect(() => {
    const follow = () => setPinned(readPref<boolean>(key, false) === true);
    window.addEventListener(CHANGED, follow);
    return () => window.removeEventListener(CHANGED, follow);
  }, [key]);
  const toggle = () => {
    writePref(key, !pinned);
    setPinned(!pinned);
    window.dispatchEvent(new Event(CHANGED));
  };
  return [pinned, toggle];
}

/** A pin, filled while it holds. */
export const PinMark = ({ pinned }: { pinned: boolean }) => (
  <svg viewBox="0 0 16 16" width="15" height="15" aria-hidden="true">
    <path d="M6 1.5h4l-.6 4.2 2.6 2.6v1.2H8.6V15h-1.2V9.5H4V8.3l2.6-2.6z" fill={pinned ? "currentColor" : "none"} stroke="currentColor" strokeWidth="1.2" strokeLinejoin="round" />
  </svg>
);

/** The pin in a row of tabs: down, they stay; up, they wait as an edge. Only a mouse has the
 *  edge, so only a mouse has the pin. */
export function PinTabs({ pinned, toggle }: { pinned: boolean; toggle: () => void }) {
  const label = strings.common.pinTabs;
  return (
    <button type="button" className="head-btn tabs-pin" aria-pressed={pinned} aria-label={label} title={label} onClick={toggle}>
      <PinMark pinned={pinned} />
    </button>
  );
}
