// The picture behind the desktop's windows: one of labdeck's own, a plain ground, or a picture
// put up for the account. Which one a device shows is that device's own choice.

import { ApiError, UNAUTHORIZED, withKey } from "../api";
import { readPref, writePref } from "../prefs";

export const WALLPAPERS = ["dusk", "sea", "mist", "mountain", "plain", "image"] as const;
export type Wallpaper = (typeof WALLPAPERS)[number];

const CHANGED = "labdeck:wallpaper";

export const chosenWallpaper = (): Wallpaper => {
  const kept = readPref<string>("wallpaper", "dusk");
  return (WALLPAPERS as readonly string[]).includes(kept) ? (kept as Wallpaper) : "dusk";
};

/** When the picture put up last changed, so the desktop asks for it anew. */
export const wallpaperVersion = () => readPref<number>("wallpaper.version", 0);

export function chooseWallpaper(choice: Wallpaper) {
  writePref("wallpaper", choice);
  window.dispatchEvent(new Event(CHANGED));
}

export function onWallpaper(changed: () => void) {
  window.addEventListener(CHANGED, changed);
  return () => window.removeEventListener(CHANGED, changed);
}

/** Puts `file` up as the account's picture and shows it. */
export async function putUp(file: File) {
  const response = await fetch("/api/wallpaper", { method: "PUT", credentials: "same-origin", headers: withKey({ "content-type": file.type }), body: file });
  if (response.status === 401) window.dispatchEvent(new Event(UNAUTHORIZED));
  if (!response.ok) {
    const said = await response.json().catch(() => null);
    throw new ApiError(response.status, said?.error ?? "error", said?.message ?? `요청이 실패했습니다 (${response.status}).`);
  }
  writePref("wallpaper.version", Date.now());
  chooseWallpaper("image");
}
