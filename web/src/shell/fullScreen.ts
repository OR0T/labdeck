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

/** The browser's own whole screen (F11) as well as the one the page asked for, where the browser says so. */
const BROWSER_FULL = "(display-mode: fullscreen)";
const edgesAreScreen = () => inFull() || (typeof matchMedia === "function" && matchMedia(BROWSER_FULL).matches);

/** Whether labdeck's edges are the screen's, so that a pointer going as far as it goes stops at them. */
export function useScreenEdges() {
  const [on, setOn] = useState(edgesAreScreen);
  useEffect(() => {
    const changed = () => setOn(edgesAreScreen());
    const browser = matchMedia(BROWSER_FULL);
    document.addEventListener("fullscreenchange", changed);
    browser.addEventListener("change", changed);
    return () => {
      document.removeEventListener("fullscreenchange", changed);
      browser.removeEventListener("change", changed);
    };
  }, []);
  return on;
}
