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
