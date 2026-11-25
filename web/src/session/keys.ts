/** The byte a terminal sends for Ctrl plus this character, if there is one. */
export function ctrlByte(ch: string): number | null {
  if (ch.length !== 1) return null;
  const code = ch.toUpperCase().charCodeAt(0);
  if (ch === " ") return 0;
  if (ch === "?") return 0x7f;
  // @ A–Z [ \ ] ^ _ map onto 0–31.
  if (code >= 0x40 && code <= 0x5f) return code & 0x1f;
  return null;
}

export type Arrow = "up" | "down" | "right" | "left";
const LETTER: Record<Arrow, string> = { up: "A", down: "B", right: "C", left: "D" };

/** Full-screen programs such as vim ask for the "application" form of arrow keys. */
export function arrowSequence(arrow: Arrow, applicationMode: boolean): string {
  return `\x1b${applicationMode ? "O" : "["}${LETTER[arrow]}`;
}

const encoder = new TextEncoder();
export const bytes = (text: string) => encoder.encode(text);

function hangul(ch: string): boolean {
  const code = ch.charCodeAt(0);
  return (code >= 0xac00 && code <= 0xd7a3) || (code >= 0x3130 && code <= 0x318f) || (code >= 0x1100 && code <= 0x11ff);
}

/**
 * What of the line can go out now, and what has to wait. A last Hangul character may
 * still change with the next key (한 + ㅏ becomes 하나), and some keyboards, the iOS Korean
 * one among them, rewrite it in place without saying they are composing.
 */
export function held(value: string): [string, string] {
  const last = value.slice(-1);
  return last && hangul(last) ? [value.slice(0, -1), last] : [value, ""];
}
