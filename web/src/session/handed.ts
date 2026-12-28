// Claude Code names a file it hands over on a line of its own in the terminal:
//   › [image] /home/me/plot.png (1.6MB)
// That path is a link there (links.ts), and a picture that comes so is shown at once (Arrived.tsx).

/** The path on such a line, and where in the line it stands. */
export function handedPath(line: string): { path: string; from: number; to: number } | null {
  const found = /^(\s*› \[[^\]]+\] )(\/.*\S) \([\d.]+ ?[KMGT]?B\)\s*$/.exec(line);
  return found && { path: found[2], from: found[1].length, to: found[1].length + found[2].length };
}

/** Rows such a line is broken over at most: long paths are, on a phone always. */
export const MOST_ROWS = 5;

/** The same line, broken over the rows from its first on. A row does not say whether a space stood
 *  where it was broken, so there may be several paths it can mean: the server knows which is a file. */
export function handedOver(rows: string[]): { paths: string[]; rows: number } | null {
  if (!/^\s*› \[[^\]]+\](\s|$)/.test(rows[0] ?? "")) return null;
  let lines = [rows[0].trimEnd()];
  for (let count = 1; count <= MOST_ROWS; count++) {
    const paths = lines.flatMap((line) => handedPath(line)?.path ?? []);
    if (paths.length) return { paths, rows: count };
    const next = rows[count]?.trim();
    if (!next || next.startsWith("› [")) return null;
    lines = lines.flatMap((line) => [line + next, `${line} ${next}`]);
  }
  return null;
}
