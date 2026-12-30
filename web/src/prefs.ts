// Per-device choices, kept in the browser. Storage can be unavailable (private
// windows), so every read has a fallback and every write may silently not stick.

export function readPref<T>(key: string, fallback: T): T {
  try {
    const raw = localStorage.getItem(`labdeck.${key}`);
    return raw === null ? fallback : (JSON.parse(raw) as T);
  } catch {
    return fallback;
  }
}

export function writePref(key: string, value: unknown) {
  try {
    localStorage.setItem(`labdeck.${key}`, JSON.stringify(value));
  } catch {
    // nothing to do; the choice lasts until the page is closed
  }
}

export function removePref(key: string) {
  try {
    localStorage.removeItem(`labdeck.${key}`);
  } catch {
    // see above
  }
}

/** Texts and handwriting not saved yet, kept for the one who wrote them: gone when they sign out. */
export function forgetUnsaved() {
  try {
    for (const key of Object.keys(localStorage)) if (/^labdeck\.(text-draft|ink-left):/.test(key)) localStorage.removeItem(key);
  } catch {
    // see above
  }
}

export const FONT_MIN = 11;
export const FONT_MAX = 20;
export const FONT_DEFAULT = 14;

export function terminalFontSize(): number {
  const size = readPref("terminal-font", FONT_DEFAULT);
  return Number.isFinite(size) ? Math.min(FONT_MAX, Math.max(FONT_MIN, size)) : FONT_DEFAULT;
}
