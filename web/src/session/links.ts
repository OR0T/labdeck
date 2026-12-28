// Files and addresses named on the terminal's screen are links. The server is asked which of the
// names are files, seen from the folder of the pane, so that nothing else is underlined.

import type { ILink, ILinkProvider, Terminal } from "@xterm/xterm";
import { handedPath } from "./handed";

export interface NamedFile {
  name: string;
  path: string;
  size: number;
  modified: number;
}

export interface Named {
  /** Where it stands in the line, and the text of the link: a file's name, or an address. */
  from: number;
  to: number;
  text: string;
  kind: "file" | "address";
}

/** How long an answer about a name holds: a file may come or go. */
const HOLD_MS = 10_000;
const MOST = 32;

/** What a line names that may be a file or an address. */
export function named(line: string): Named[] {
  const handed = handedPath(line);
  if (handed) return [{ from: handed.from, to: handed.to, text: handed.path, kind: "file" }];
  const found: Named[] = [];
  for (const run of line.matchAll(/[^\s"'`<>()[\]{}|│,;=]+(?:\([^\s()]*\)[^\s"'`<>()[\]{}|│,;=]*)*/g)) {
    if (found.length >= MOST) break;
    const at = run.index;
    // An address holds some of what ends a name.
    const address = /https?:\/\/[^\s"'`<>│]+/.exec(line.slice(at));
    if (address?.index === 0) {
      let text = address[0].replace(/[.,:;!?]+$/, "");
      while (/[)\]}]$/.test(text) && !balanced(text)) text = text.slice(0, -1).replace(/[.,:;!?]+$/, "");
      if (text.length > 8) found.push({ from: at, to: at + text.length, text, kind: "address" });
      continue;
    }
    const last = found[found.length - 1];
    if (last && at < last.to) continue;
    // The place in the file that compilers and searches put after its name is not part of it.
    const text = run[0].replace(/[.:!?]+$/, "").replace(/(?::\d+){1,2}(?::.*)?$/, "");
    if (text.length < 3 || text.includes("://") || !(text.includes("/") || /[^.]\.[A-Za-z0-9]{1,10}$/.test(text)) || /^[\d./:-]+$/.test(text)) continue;
    found.push({ from: at, to: at + text.length, text, kind: "file" });
  }
  return found;
}

function balanced(text: string): boolean {
  const count = (letters: RegExp) => (text.match(letters) ?? []).length;
  return count(/[([{]/g) >= count(/[)\]}]/g);
}

/** A line as it was written, though the screen may break it over several rows, and where in the
 *  rows each of its letters stands: Hangul takes two cells for one letter. */
function written(term: Terminal, y: number) {
  const buffer = term.buffer.active;
  let first = y;
  while (first > 0 && buffer.getLine(first)?.isWrapped) first--;
  let text = "";
  const cells: { x: number; y: number; wide: number }[] = [];
  for (let at = first; at === first || buffer.getLine(at)?.isWrapped; at++) {
    const row = buffer.getLine(at);
    if (!row) break;
    for (let x = 0; x < row.length; x++) {
      const cell = row.getCell(x);
      const wide = cell?.getWidth() ?? 1;
      if (wide === 0) continue;
      const letters = cell?.getChars() || " ";
      text += letters;
      for (let unit = 0; unit < letters.length; unit++) cells.push({ x: x + 1, y: at + 1, wide });
    }
  }
  return { text, cells };
}

/** The links of a line. A name is one before the server has said what it is, so that a press right
 *  away counts, but it is underlined only once it is known to be a file. */
export class Links implements ILinkProvider {
  private known = new Map<string, { file: Promise<NamedFile | null>; until: number }>();

  constructor(
    private term: Terminal,
    private ask: (names: string[]) => Promise<NamedFile[]>,
    private open: { file(path: string): void; address(url: string): void },
  ) {}

  provideLinks(y: number, tell: (links: ILink[] | undefined) => void) {
    const { text, cells } = written(this.term, y - 1);
    const all = named(text);
    this.learn(all);
    const links: ILink[] = [];
    for (const one of all) {
      const [start, end] = [cells[one.from], cells[one.to - 1]];
      if (y < start.y || y > end.y) continue;
      const range = { start: { x: start.x, y: start.y }, end: { x: end.x + end.wide - 1, y: end.y } };
      links.push(one.kind === "address" ? { text: one.text, range, activate: () => this.open.address(one.text) } : this.file(one.text, range));
    }
    tell(links.length ? links : undefined);
  }

  private file(name: string, range: ILink["range"]): ILink {
    const file = this.known.get(name)!.file;
    let over = false;
    const link: ILink = {
      text: name,
      range,
      decorations: { underline: false, pointerCursor: false },
      activate: () => void file.then((found) => found && this.open.file(found.path)),
      hover: () => {
        over = true;
        // The emulator takes a change of these only for the link the mouse is on, once it has it.
        void file.then((found) => found && over && Object.assign(link.decorations!, { underline: true, pointerCursor: true }));
      },
      leave: () => {
        over = false;
      },
    };
    return link;
  }

  private learn(all: Named[]) {
    const now = Date.now();
    const names = [...new Set(all.filter((one) => one.kind === "file").map((one) => one.text))].filter((name) => !((this.known.get(name)?.until ?? 0) > now));
    if (!names.length) return;
    if (this.known.size > 500) for (const [name, { until }] of this.known) if (until <= now) this.known.delete(name);
    const asked = this.ask(names).catch(() => {
      for (const name of names) this.known.delete(name);
      return [];
    });
    for (const name of names) this.known.set(name, { file: asked.then((files) => files.find((file) => file.name === name) ?? null), until: now + HOLD_MS });
  }
}
