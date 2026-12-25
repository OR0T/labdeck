// Terminal colours in a log: shown as colours or dropped, never as their codes.

export interface Run {
  text: string;
  /** Classes for the colour and weight, empty for plain text. */
  style: string;
}

// Colour and other control sequences, titles, and any escape left over.
const ESCAPE = /\x1b(?:\[[0-?]*[ -/]*[@-~]|\][^\x07\x1b]*(?:\x07|\x1b\\)?|[ -/]*[0-~])?/g;
/** Control characters a page would not draw, tab left out. */
const CONTROL = /[\x00-\x08\x0b-\x1f\x7f]/g;

export const stripAnsi = (text: string) => text.replace(ESCAPE, "").replace(CONTROL, "");

export function ansiRuns(text: string): Run[] {
  if (!text.includes("\x1b")) return [{ text: text.replace(CONTROL, ""), style: "" }];
  const runs: Run[] = [];
  let colour = "";
  let bold = false;
  let at = 0;
  const push = (piece: string) => {
    const clean = piece.replace(CONTROL, "");
    if (!clean) return;
    const style = [colour, bold ? "ansi-bold" : ""].filter(Boolean).join(" ");
    const last = runs[runs.length - 1];
    if (last && last.style === style) last.text += clean;
    else runs.push({ text: clean, style });
  };
  for (const found of text.matchAll(ESCAPE)) {
    push(text.slice(at, found.index));
    at = found.index + found[0].length;
    const sgr = /^\x1b\[([\d;]*)m$/.exec(found[0]);
    if (!sgr) continue;
    const codes = sgr[1].split(";").map(Number);
    for (let i = 0; i < codes.length; i++) {
      const code = codes[i];
      if (code === 0) [colour, bold] = ["", false];
      else if (code === 1) bold = true;
      else if (code === 22) bold = false;
      else if (code === 39) colour = "";
      else if (code >= 30 && code <= 37) colour = `ansi-${code - 30}`;
      else if (code >= 90 && code <= 97) colour = `ansi-${code - 90}`;
      // 256 and true colours: their numbers are passed over, the text stays plain.
      else if (code === 38 || code === 48) i += codes[i + 1] === 5 ? 2 : 4;
    }
  }
  push(text.slice(at));
  return runs;
}
