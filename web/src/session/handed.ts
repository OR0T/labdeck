// Claude Code names a file it hands over on a line of its own in the terminal:
//   › [image] /home/me/plot.png (1.6MB)
// That path is a link there (links.ts), and a picture that comes so is shown at once (Arrived.tsx).

/** The path on such a line, and where in the line it stands. */
export function handedPath(line: string): { path: string; from: number; to: number } | null {
  const found = /^(\s*› \[[^\]]+\] )(\/.*\S) \([\d.]+ ?[KMGT]?B\)\s*$/.exec(line);
  return found && { path: found[2], from: found[1].length, to: found[1].length + found[2].length };
}
