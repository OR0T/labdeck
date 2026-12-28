// Claude Code names a file it hands over on a line of its own in the terminal:
//   › [image] /home/me/plot.png (1.6MB)
// That path is a link there, which shows the file over the terminal.

import type { ILink, ILinkProvider, Terminal } from "@xterm/xterm";

/** The path on such a line, and where in the line it stands. */
export function handedPath(line: string): { path: string; from: number; to: number } | null {
  const found = /^(\s*› \[[^\]]+\] )(\/.*\S) \([\d.]+ ?[KMGT]?B\)\s*$/.exec(line);
  return found && { path: found[2], from: found[1].length, to: found[1].length + found[2].length };
}

export const handedLinks = (term: Terminal, open: (path: string) => void): ILinkProvider => ({
  provideLinks(y, tell) {
    const line = term.buffer.active.getLine(y - 1);
    const found = line && handedPath(line.translateToString(true));
    if (!found) return tell(undefined);
    // Hangul takes two cells for one letter, so the cells are counted, from 1 as links are.
    const cells: number[] = [];
    for (let x = 0; x < line.length; x++) for (const _ of line.getCell(x)?.getChars() || (line.getCell(x)?.getWidth() ? " " : "")) cells.push(x + 1);
    const link: ILink = { range: { start: { x: cells[found.from], y }, end: { x: cells[found.to] - 1, y } }, text: found.path, activate: () => open(found.path) };
    tell([link]);
  },
});
