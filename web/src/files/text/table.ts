// Cells of a line of a numeric table, split as the server splits it.

import type { TableShape } from "./api";

export function cells(line: string, delim: TableShape["delim"]): string[] {
  if (delim === " ") return line.trim().split(/[ \t]+/);
  return line.split(delim).map((cell) => cell.trim().replace(/^"(.*)"$/, "$1"));
}

export const isComment = (line: string) => /^\s*(#|\*|%|!|;|\/\/)/.test(line);

/** Each column as wide as its widest cell among some lines, within limits. */
export function widths(columns: string[], lines: string[], delim: TableShape["delim"]): number[] {
  const out = columns.map((name) => Math.min(24, Math.max(6, name.length)));
  for (const line of lines.slice(0, 200)) {
    if (isComment(line)) continue;
    cells(line, delim)
      .slice(0, out.length)
      .forEach((cell, i) => (out[i] = Math.min(24, Math.max(out[i], cell.length))));
  }
  return out;
}
