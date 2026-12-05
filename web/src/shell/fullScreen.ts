// The whole screen for labdeck, with the browser's own bars gone, where the browser allows a page
// that (an iPhone does not; labdeck added to its home screen has no bars to begin with).

import { useEffect, useState } from "react";

const inFull = () => Boolean(document.fullscreenElement);

/** Whether labdeck has the whole screen, and the press that gives it or gives it back; null where
 *  the browser keeps its bars. */
export function useFullScreen() {
  const [on, setOn] = useState(inFull);
  useEffect(() => {
    const changed = () => setOn(inFull());
    document.addEventListener("fullscreenchange", changed);
    return () => document.removeEventListener("fullscreenchange", changed);
  }, []);
  if (!document.fullscreenEnabled) return null;
  const toggle = async () => {
    if (inFull()) return document.exitFullscreen();
    // Escape is a key the terminal needs. Where the browser lets the page keep it, holding it
    // down leaves the whole screen instead: Safari takes `keyboardLock`, Chrome `keyboard.lock`.
    await document.documentElement.requestFullscreen({ navigationUI: "hide", keyboardLock: "browser" } as FullscreenOptions);
    await (navigator as Navigator & { keyboard?: { lock?: (keys: string[]) => Promise<void> } }).keyboard?.lock?.(["Escape"]);
  };
  return { on, toggle };
}
