// Files and addresses named on the terminal's screen are links. The server is asked which of the
// names are files, seen from the folder of the pane, so that nothing else is underlined.

import type { ILink, ILinkProvider, Terminal } from "@xterm/xterm";
import { handedOver, handedPath, MOST_ROWS } from "./handed";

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
/** Farther than this between press and release is a drag, in pixels. */
const MOVED = 4;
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

  /** Where the button went down. */
  private pressed: { x: number; y: number } | null = null;
  private watched: HTMLElement | undefined;

  /** A plain click, and not the end of a drag that marks a part of the text. */
  private clicked(e: MouseEvent): boolean {
    const from = this.pressed;
    return !e.button && !this.term.hasSelection() && !(from && Math.hypot(e.clientX - from.x, e.clientY - from.y) > MOVED);
  }

  provideLinks(y: number, tell: (links: ILink[] | undefined) => void) {
    if (this.watched !== this.term.element) {
      this.watched = this.term.element;
      this.watched?.addEventListener("mousedown", (e) => (this.pressed = { x: e.clientX, y: e.clientY }), { capture: true });
    }
    const handed = this.handed(y - 1);
    if (handed) return tell([handed]);
    const { text, cells } = written(this.term, y - 1);
    const all = named(text);
    this.learn(all.filter((one) => one.kind === "file").map((one) => one.text));
    const links: ILink[] = [];
    for (const one of all) {
      const [start, end] = [cells[one.from], cells[one.to - 1]];
      if (y < start.y || y > end.y) continue;
      const range = { start: { x: start.x, y: start.y }, end: { x: end.x + end.wide - 1, y: end.y } };
      links.push(one.kind === "address" ? { text: one.text, range, activate: (e) => this.clicked(e) && this.open.address(one.text) } : this.file([one.text], range));
    }
    tell(links.length ? links : undefined);
  }

  /** The row's part of the path of a file handed over, whose line may be broken over several rows. */
  private handed(y: number): ILink | null {
    const buffer = this.term.buffer.active;
    const row = (at: number) => buffer.getLine(at)?.translateToString(true) ?? "";
    for (let first = y; first >= 0 && first > y - MOST_ROWS; first--) {
      if (!row(first).includes("› [")) continue;
      const over = handedOver(Array.from({ length: MOST_ROWS }, (_, more) => row(first + more)));
      if (!over || first + over.rows <= y) return null;
      const text = row(y);
      const from = /^\s*(› \[[^\]]+\]\s*)?/.exec(text)![0].length;
      const size = / ?\([\d.]*( ?[KMGT]?B?\)?)$/.exec(text)?.[0].length ?? 0;
      if (from >= text.length - size) return null;
      // What stands before the path and its size take one cell a letter; the path may hold Hangul.
      let end = buffer.getLine(y)!.length;
      while (end > 0 && !buffer.getLine(y)!.getCell(end - 1)?.getChars().trim() && buffer.getLine(y)!.getCell(end - 1)?.getWidth() !== 0) end--;
      this.learn(over.paths);
      return this.file(over.paths, { start: { x: from + 1, y: y + 1 }, end: { x: end - size, y: y + 1 } });
    }
    return null;
  }

  private file(names: string[], range: ILink["range"]): ILink {
    const file = Promise.all(names.map((name) => this.known.get(name)!.file)).then((files) => files.find((found) => found) ?? null);
    let over = false;
    const link: ILink = {
      text: names[0],
      range,
      decorations: { underline: false, pointerCursor: false },
      activate: (e) => void (this.clicked(e) && file.then((found) => found && this.open.file(found.path))),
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

  private learn(all: string[]) {
    const now = Date.now();
    const names = [...new Set(all)].filter((name) => !((this.known.get(name)?.until ?? 0) > now));
    if (!names.length) return;
    if (this.known.size > 500) for (const [name, { until }] of this.known) if (until <= now) this.known.delete(name);
    const asked = this.ask(names).catch(() => {
      for (const name of names) this.known.delete(name);
      return [];
    });
    for (const name of names) this.known.set(name, { file: asked.then((files) => files.find((file) => file.name === name) ?? null), until: now + HOLD_MS });
  }
}
