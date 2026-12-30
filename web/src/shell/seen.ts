import { createContext, useContext, useEffect, useState } from "react";
import { readPref } from "../prefs";

/** Whether what a window shows can be seen: false while the window is put away, on another
 *  desktop, or wholly under other windows. A screen that asks the server on a timer stops then,
 *  and asks at once when it is seen again. A screen outside a window is always seen. */
export const Seen = createContext(true);
export const useSeen = () => useContext(Seen);

/** Whether the window is put away or on another desktop. Under other windows it is not: there
 *  it keeps its connections. */
export const Away = createContext(false);
export const useAway = () => useContext(Away);

const REST_MS = 20_000;

/** Whether the whole page has been hidden for a while: another tab, or an app put away. What is
 *  quick to make again, as the drawing of a page is, need not be kept until then. */
export function useRests(): boolean {
  const [rests, setRests] = useState(false);
  useEffect(() => {
    let timer: ReturnType<typeof setTimeout> | undefined;
    const changed = () => {
      clearTimeout(timer);
      if (document.hidden) timer = setTimeout(() => setRests(true), readPref("rest-ms", REST_MS));
      else setRests(false);
    };
    changed();
    document.addEventListener("visibilitychange", changed);
    return () => {
      clearTimeout(timer);
      document.removeEventListener("visibilitychange", changed);
    };
  }, []);
  return rests;
}

/** Whether the window is the one in front, with the desktop as it is worked in: not while all
 *  windows are shown at once. A screen outside a window is always in front. */
export const Front = createContext(true);
export const useFront = () => useContext(Front);

/** Whether this is in a window put away or on another desktop, which leaves keys alone. */
export const putAway = (element: Element | null) => Boolean(element?.closest(".win[hidden]"));
