import { useSyncExternalStore } from "react";

const hook = (query: string) => {
  const subscribe = (changed: () => void) => {
    const media = window.matchMedia(query);
    media.addEventListener("change", changed);
    return () => media.removeEventListener("change", changed);
  };
  return (): boolean => useSyncExternalStore(subscribe, () => window.matchMedia(query).matches);
};

/** True on screens wide enough for the sidebar: iPad and desktop. */
export const useWide = hook("(min-width: 900px)");

/** True on screens with room for windows: also a phone that unfolds and a tablet, held upright. */
export const useRoomForWindows = hook("(min-width: 600px)");
