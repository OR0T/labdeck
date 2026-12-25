// Pictures Claude Code draws in the terminal (kitty graphics with Unicode placeholders).
//
// The server takes the picture out of the pane's output and sends it on its own
// (server/src/tmux/graphics.rs). What stays in the output are placeholder cells: U+10EEEE
// whose foreground colour is the picture's id and whose combining marks name the row and
// column of the picture the cell shows. A picture is drawn over the cells its placeholders
// fill, so it scrolls and goes away with them.

import type { Terminal } from "@xterm/xterm";
import { strings } from "../strings";

const PLACEHOLDER = 0x10eeee;

/** The combining marks that number rows and columns, in order (kitty's rowcolumn-diacritics). */
const DIACRITICS =
  "305 30d-30e 310 312 33d-33f 346 34a-34c 350-352 357 35b 363-36f 483-487 592-595 597-599 59c-5a1 5a8-5a9 " +
  "5ab-5ac 5af 5c4 610-617 657-65b 65d-65e 6d6-6dc 6df-6e2 6e4 6e7-6e8 6eb-6ec 730 732-733 735-736 73a 73d " +
  "73f-741 743 745 747 749-74a 7eb-7f1 7f3 816-819 81b-823 825-827 829-82d 951 953-954 f82-f83 f86-f87 135d-135f " +
  "17dd 193a 1a17 1a75-1a7c 1b6b 1b6d-1b73 1cd0-1cd2 1cda-1cdb 1ce0 1dc0-1dc1 1dc3-1dc9 1dcb-1dcc 1dd1-1de6 1dfe " +
  "20d0-20d1 20d4-20d7 20db-20dc 20e1 20e7 20e9 20f0 2cef-2cf1 2de0-2dff a66f a67c-a67d a6f0-a6f1 a8e0-a8f1 aab0 " +
  "aab2-aab3 aab7-aab8 aabe-aabf aac1 fe20-fe26 10a0f 10a38 1d185-1d189 1d1aa-1d1ad 1d242-1d244";

const NUMBER = new Map<number, number>();
for (const range of DIACRITICS.split(" ")) {
  const [from, to = from] = range.split("-").map((hex) => parseInt(hex, 16));
  for (let code = from; code <= to; code++) NUMBER.set(code, NUMBER.size);
}

/** The most picture bytes the page keeps; the oldest go first. Pictures the server no longer
 *  keeps go when the next screen names the ones it has. */
export const MAX_BYTES = 24 * 1024 * 1024;
/** The most cells a picture's box spans either way: the protocol numbers no more. */
export const MAX_CELLS = NUMBER.size;
/** The most places one picture is drawn at on a screen, and areas drawn in all. */
export const MAX_PER_PICTURE = 16;
export const MAX_SHOWN = 64;
/** The most pixels the pictures drawn at once may have together, as their headers claim them: a
 *  few bytes of PNG can claim tens of millions, which the browser decodes at 4 bytes each. The
 *  server keeps no more than this for one pane either. */
export const MAX_DRAWN_PIXELS = 64_000_000;
/** How long the cells of a picture the page does not have stay as they are before they are
 *  framed: its bytes come just after the screen, or a moment later when the server asks Claude
 *  Code to send them again. */
export const MISSING_AFTER = 2500;

export interface Picture {
  id: number;
  /** The cells it covers; 0 when the program named none. */
  cols: number;
  rows: number;
  /** Its size in pixels, as its header says. */
  width?: number;
  height?: number;
  /** The PNG, as base64. */
  png: string;
}

/** Cells of the screen, from `top`/`left` to just before `bottom`/`right`. */
export interface Area {
  top: number;
  left: number;
  bottom: number;
  right: number;
}

/** Where a picture's top-left cell is on the screen, which may be above or left of it, and the
 *  cells that hold its placeholders there: the picture is drawn in those and nowhere else. */
export interface Placement {
  id: number;
  row: number;
  col: number;
  /** The cells its placeholders claim it covers, at least. */
  cols: number;
  rows: number;
  areas: Area[];
}

/** The pictures whose placeholders are on the terminal's screen. */
export function placements(term: Terminal): Placement[] {
  const buffer = term.buffer.active;
  const found = new Map<string, Placement & { runs: Map<number, [number, number][]> }>();
  for (let y = 0; y < term.rows; y++) {
    const line = buffer.getLine(buffer.viewportY + y);
    if (!line || !line.translateToString(true).includes("\u{10EEEE}")) continue;
    let left: { id: number; row: number; col: number; x: number; key: string } | null = null;
    for (let x = 0; x < term.cols; x++) {
      const cell = line.getCell(x);
      const chars = cell?.getChars() ?? "";
      if (!cell || chars.codePointAt(0) !== PLACEHOLDER) {
        left = null;
        continue;
      }
      const marks = [...chars.slice(2)].map((mark) => NUMBER.get(mark.codePointAt(0)!) ?? -1);
      let id = cell.isFgRGB() || cell.isFgPalette() ? cell.getFgColor() : 0;
      if (marks.length > 2 && marks[2] >= 0) id += marks[2] * 0x1000000;
      // A cell may leave out its row and column; it then follows the cell on its left.
      const before = left?.id === id && left.x === x - 1 ? left : null;
      const row: number = marks.length > 0 && marks[0] >= 0 ? marks[0] : before ? before.row : 0;
      const col: number = marks.length > 1 && marks[1] >= 0 ? marks[1] : before ? before.col + 1 : 0;
      const key = `${id}:${y - row}:${x - col}`;
      left = { id, row, col, x, key };
      if (!id) continue;
      const placement = found.get(key) ?? { id, row: y - row, col: x - col, cols: 0, rows: 0, areas: [], runs: new Map() };
      placement.cols = Math.max(placement.cols, col + 1);
      placement.rows = Math.max(placement.rows, row + 1);
      // The cells it is in, as runs along each line.
      const runs = placement.runs.get(y) ?? [];
      const last = runs[runs.length - 1];
      if (last && last[1] === x) last[1] = x + 1;
      else runs.push([x, x + 1]);
      placement.runs.set(y, runs);
      found.set(key, placement);
    }
  }
  return [...found.values()].map(({ runs, ...placement }) => {
    // Runs on lines one under another with the same ends make one area.
    const areas: Area[] = [];
    for (const [y, line] of [...runs].sort(([a], [b]) => a - b)) {
      for (const [from, to] of line) {
        const above = areas.find((one) => one.bottom === y && one.left === from && one.right === to);
        if (above) above.bottom = y + 1;
        else areas.push({ top: y, left: from, bottom: y + 1, right: to });
      }
    }
    return { ...placement, areas };
  });
}

const HIDE = Uint8Array.of(0x1b, 0x5b, 0x38, 0x6d); // ESC [ 8 m
const SHOW = Uint8Array.of(0x1b, 0x5b, 0x32, 0x38, 0x6d); // ESC [ 2 8 m
const [ESC, BEL, CAN, SUB, C1] = [0x1b, 0x07, 0x18, 0x1a, 0xc2];

/** Where the Concealer is in the escape sequences of the output. */
const enum At {
  Ground,
  Escape,
  /** A control sequence (`ESC [` or CSI). */
  Csi,
  /** A string (OSC, DCS, APC, PM, SOS), which runs to ST, or for OSC to BEL as well. */
  Text,
  TextEscape,
}

/** The length of the UTF-8 sequence at `at`, 1 for a byte that starts none or one that is broken. */
function utf8Length(bytes: Uint8Array, at: number): number {
  const lead = bytes[at];
  const length = lead >= 0xf0 ? 4 : lead >= 0xe0 ? 3 : lead >= 0xc0 ? 2 : 1;
  for (let n = 1; n < length && at + n < bytes.length; n++) if ((bytes[at + n] & 0xc0) !== 0x80) return 1;
  return length;
}

/** The code point of the UTF-8 sequence of `length` at `at`. */
function codePoint(bytes: Uint8Array, at: number, length: number): number {
  if (length === 1) return bytes[at];
  let code = bytes[at] & (0xff >> (length + 1));
  for (let n = 1; n < length; n++) code = (code << 6) | (bytes[at + n] & 0x3f);
  return code;
}

/**
 * Marks each placeholder cell invisible (SGR 8) on its way to the terminal. No font has the
 * placeholder, and the box a renderer draws for it is wider than a cell: it would stick out beside
 * the picture. An invisible cell keeps its character, marks and colour, which is all `placements`
 * reads, and neither renderer draws it. The marks must follow their placeholder with nothing
 * between, so the cells are shown again only before the first character that is no mark, and only
 * when the program had not hidden text itself. To know that, the Concealer follows the sequences
 * as the terminal does, 8-bit controls included: SGR, a save and restore of the cursor
 * (`ESC 7`/`ESC 8`, `CSI s`/`CSI u`, the alternate screen's 1049), a soft reset and a full one.
 * Nothing is put inside a sequence or a string (a title, a link). Each byte is looked at once:
 * output may stop inside a character, whose bytes wait for the rest.
 */
export class Concealer {
  private at: At = At.Ground;
  /** The string being read ends at BEL as well (OSC). */
  private bel = false;
  /** The program's own SGR 8, and as it was saved with the cursor. */
  private concealed = false;
  private saved = false;
  /** Placeholder cells are being hidden, with an SGR 8 of ours. */
  private hiding = false;
  private held: Uint8Array | null = null;
  /** The output has had a placeholder. */
  seen = false;
  // The control sequence being read: whether it has a private marker (`?` and the like) or an
  // intermediate, the value of its current parameter, whether that one has sub-parameters, how
  // many parameters it has had, and what an SGR of it would leave.
  private marker = 0;
  private intermediate = 0;
  private value = 0;
  private sub = false;
  private count = 0;
  private colour = 0; // 0: none; 1: a colour's kind comes next; n > 1: n - 1 of its numbers come
  private after = false;
  private save = false;

  feed(data: Uint8Array): Uint8Array {
    const bytes = this.held ? Uint8Array.from([...this.held, ...data]) : data;
    this.held = null;
    const parts: Uint8Array[] = [];
    let from = 0;
    const insert = (sequence: Uint8Array, at: number) => {
      parts.push(bytes.subarray(from, at), sequence);
      from = at;
    };
    /** Ends our hiding before the byte at `at`. */
    const show = (at: number) => {
      if (!this.concealed) insert(SHOW, at);
      this.hiding = false;
    };
    // Where the next ESC, placeholder lead and 8-bit control lead are: each looked for again only
    // once passed, so a frame is searched once however many escapes it holds.
    let nextEscape = -2;
    let nextLead = -2;
    let nextControl = -2;
    const next = (byte: number, cached: number, at: number) => (cached === -1 || cached >= at ? cached : bytes.indexOf(byte, at));
    let at = 0;
    let end = bytes.length;
    while (at < bytes.length) {
      if (this.at === At.Ground) {
        if (!this.hiding) {
          nextEscape = next(ESC, nextEscape, at);
          nextLead = next(0xf4, nextLead, at);
          nextControl = next(C1, nextControl, at);
          let jump = bytes.length;
          for (const found of [nextEscape, nextLead, nextControl]) if (found >= 0 && found < jump) jump = found;
          if (jump === bytes.length) break;
          at = jump;
        }
        const byte = bytes[at];
        if (byte === ESC || (byte === C1 && at + 1 < bytes.length && bytes[at + 1] >= 0x80 && bytes[at + 1] <= 0x9f)) {
          if (this.hiding) {
            show(at);
            continue;
          }
          if (byte === ESC) {
            this.at = At.Escape;
            at++;
          } else {
            this.control(bytes[at + 1]);
            at += 2;
          }
          continue;
        }
        const length = utf8Length(bytes, at);
        if (at + length > bytes.length) {
          this.held = bytes.slice(at);
          end = at;
          break;
        }
        const code = codePoint(bytes, at, length);
        if (code === PLACEHOLDER) {
          if (!this.hiding && !this.concealed) insert(HIDE, at);
          this.hiding = true;
          this.seen = true;
        } else if (this.hiding && !NUMBER.has(code)) {
          show(at);
          continue;
        }
        at += length;
        continue;
      }
      const byte = bytes[at++];
      if (this.at === At.Escape) {
        if (byte === ESC) continue;
        if (byte === 0x37) this.saved = this.concealed; // DECSC
        else if (byte === 0x38) this.concealed = this.saved; // DECRC
        else if (byte === 0x63) this.concealed = this.saved = false; // RIS
        this.at = At.Ground;
        // ESC [, ESC ], ESC P and the other string openers: as their 8-bit forms.
        if (byte >= 0x40 && byte <= 0x5f) this.control(byte + 0x40);
      } else if (this.at === At.Csi) {
        this.csi(byte);
      } else if (this.at === At.Text) {
        if ((byte === BEL && this.bel) || byte === CAN || byte === SUB) this.at = At.Ground;
        else if (byte === ESC) this.at = At.TextEscape;
        else if (byte === C1 && at < bytes.length && bytes[at] === 0x9c) {
          at++;
          this.at = At.Ground;
        } else if (byte === C1 && at === bytes.length) {
          // ST may be split from its lead byte.
          this.held = bytes.slice(at - 1);
          end = at - 1;
          break;
        }
      } else {
        // ESC inside a string: ST ends it; anything else ends it and starts a sequence of its own.
        this.at = byte === 0x5c ? At.Ground : At.Escape;
        if (byte !== 0x5c) at--;
      }
    }
    if (parts.length === 0 && !this.held) return bytes;
    parts.push(bytes.subarray(from, end));
    const out = new Uint8Array(parts.reduce((sum, part) => sum + part.length, 0));
    let to = 0;
    for (const part of parts) {
      out.set(part, to);
      to += part.length;
    }
    return out;
  }

  /** An 8-bit control, or the second byte of an ESC sequence as one. */
  private control(code: number) {
    if (code === 0x9b) {
      this.at = At.Csi;
      this.marker = this.intermediate = this.value = this.count = this.colour = 0;
      this.sub = this.save = false;
      this.after = this.concealed;
    } else if (code === 0x9d || code === 0x90 || code === 0x98 || code === 0x9e || code === 0x9f) {
      this.at = At.Text;
      this.bel = code === 0x9d;
    } else {
      this.at = At.Ground;
    }
  }

  /** One parameter of an SGR ends with `value`. */
  private parameter() {
    const value = this.value;
    this.count++;
    if (this.marker === 0x3f) {
      // The alternate screen with its cursor (1049) saves and restores the attributes too.
      if (value === 1049 || value === 1048) this.save = true;
    } else if (this.colour === 1) {
      this.colour = value === 5 ? 2 : value === 2 ? 4 : 0;
    } else if (this.colour > 1) {
      this.colour--;
      if (this.colour === 1) this.colour = 0;
    } else if (value === 0 || value === 28) {
      this.after = false;
    } else if (value === 8) {
      this.after = true;
    } else if ((value === 38 || value === 48 || value === 58) && !this.sub) {
      this.colour = 1;
    }
    this.value = 0;
    this.sub = false;
  }

  private csi(byte: number) {
    if (byte === CAN || byte === SUB) this.at = At.Ground;
    else if (byte === ESC) this.at = At.Escape;
    else if (byte >= 0x30 && byte <= 0x39) {
      // A sub-parameter's digits (38:5:8) are not the parameter's own.
      if (!this.sub) this.value = Math.min(this.value * 10 + (byte - 0x30), 0xffff);
    }
    else if (byte === 0x3a) this.sub = true;
    else if (byte === 0x3b) this.parameter();
    else if (byte >= 0x3c && byte <= 0x3f) this.marker = byte;
    else if (byte >= 0x20 && byte <= 0x2f) this.intermediate = byte;
    else if (byte >= 0x40 && byte <= 0x7e) {
      this.parameter();
      if (this.intermediate === 0x21 && byte === 0x70) this.concealed = false; // DECSTR
      else if (this.intermediate === 0 && this.marker === 0) {
        if (byte === 0x6d) this.concealed = this.after;
        else if (byte === 0x73 && this.count === 1) this.saved = this.concealed; // CSI s
        else if (byte === 0x75) this.concealed = this.saved; // CSI u
      } else if (this.marker === 0x3f && this.save && this.intermediate === 0) {
        if (byte === 0x68) this.saved = this.concealed;
        else if (byte === 0x6c) this.concealed = this.saved;
      }
      this.at = At.Ground;
    }
  }
}

/** A picture kept: its bytes turned once into a URL every place it is drawn shares. */
interface Kept {
  cols: number;
  rows: number;
  url: string;
  bytes: number;
  pixels: number;
}

/** The pictures a pane has sent, drawn into `layer`, which lies over the terminal's cells. The
 *  cells of a picture it does not have are framed, with a word on how to get it, once it has had
 *  `MISSING_AFTER` to come; `later` is called when such a frame is due. */
export class Pictures {
  private kept = new Map<number, Kept>();
  private total = 0;
  private shown = new Map<string, HTMLElement>();
  /** The screen has had placeholders, which are looked for from then on. */
  private placeholders = false;
  /** When each picture the page does not have was first seen placed. */
  private missing = new Map<number, number>();
  private timer: ReturnType<typeof setTimeout> | null = null;
  private timerDue = Infinity;

  constructor(
    private layer: HTMLElement,
    private later?: () => void,
    private onRedraw?: () => void,
  ) {}

  /** The screen has had placeholders. */
  saw() {
    this.placeholders = true;
  }

  add(picture: Picture) {
    let bytes: Uint8Array<ArrayBuffer>;
    try {
      const bin = atob(picture.png);
      bytes = new Uint8Array(bin.length);
      for (let i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i);
    } catch {
      return; // not base64: the picture under its id, if any, stays
    }
    this.remove(picture.id);
    const url = URL.createObjectURL(new Blob([bytes], { type: "image/png" }));
    const pixels = (picture.width ?? 0) * (picture.height ?? 0);
    this.kept.set(picture.id, { cols: picture.cols, rows: picture.rows, url, bytes: bytes.length, pixels });
    this.total += bytes.length;
    for (const [id, old] of this.kept) {
      if (this.total <= MAX_BYTES) break;
      this.forget(id, old);
    }
  }

  /** The picture covers so many cells now. */
  place(id: number, cols: number, rows: number) {
    const kept = this.kept.get(id);
    if (kept) Object.assign(kept, { cols, rows });
  }

  remove(id: number) {
    const old = this.kept.get(id);
    if (old) this.forget(id, old);
  }

  /** Forgets every picture but these. */
  keep(ids: number[]) {
    for (const [id, old] of this.kept) if (!ids.includes(id)) this.forget(id, old);
  }

  clear() {
    this.cancelTimer();
    for (const [id, old] of this.kept) this.forget(id, old);
    this.placeholders = false;
    this.draw([], { w: 0, h: 0 });
    this.missing.clear();
  }

  private cancelTimer() {
    if (this.timer) {
      clearTimeout(this.timer);
      this.timer = null;
    }
    this.timerDue = Infinity;
  }

  private forget(id: number, old: Kept) {
    this.kept.delete(id);
    this.total -= old.bytes;
    URL.revokeObjectURL(old.url);
  }

  /** Whether there is anything to look for on the screen. */
  wanted(): boolean {
    return this.placeholders || this.kept.size > 0 || this.shown.size > 0;
  }

  bytes(): number {
    return this.total;
  }

  /** Puts each picture in the cells its placeholders fill; takes away the others. */
  draw(found: Placement[], cell: { w: number; h: number }) {
    const next = new Map<string, HTMLElement>();
    const drawn = new Map<number, number>();
    let pixels = 0;
    const now = Date.now();
    const missing = new Map<number, number>();
    let due = Infinity;
    for (const placement of found) {
      const picture = this.kept.get(placement.id);
      const times = drawn.get(placement.id) ?? 0;
      if (!picture) {
        const since = this.missing.get(placement.id) ?? missing.get(placement.id) ?? now;
        missing.set(placement.id, since);
        if (now - since < MISSING_AFTER) due = Math.min(due, since + MISSING_AFTER);
        else if (times < MAX_PER_PICTURE) {
          drawn.set(placement.id, times + 1);
          this.frame(placement, cell, next);
        }
        continue;
      }
      if (times >= MAX_PER_PICTURE) continue;
      // A picture drawn already costs nothing more; a new one only while the pixels allow.
      if (times === 0) {
        if (pixels + picture.pixels > MAX_DRAWN_PIXELS) continue;
        pixels += picture.pixels;
      }
      drawn.set(placement.id, times + 1);
      // The picture's box, as the program sized it; only the cells of its placeholders show it.
      const cols = Math.min(picture.cols || placement.cols, MAX_CELLS);
      const rows = Math.min(picture.rows || placement.rows, MAX_CELLS);
      for (const area of placement.areas) {
        if (next.size >= MAX_SHOWN) break;
        const key = `${picture.url} ${placement.row} ${placement.col} ${area.top} ${area.left} ${area.bottom} ${area.right}`;
        let box = this.shown.get(key) ?? next.get(key);
        if (!box) {
          box = document.createElement("div");
          box.className = "term-picture-area";
          const img = document.createElement("img");
          img.className = "term-picture";
          img.alt = "";
          img.draggable = false;
          img.src = picture.url;
          box.append(img);
          this.layer.append(box);
        }
        box.style.left = `${area.left * cell.w}px`;
        box.style.top = `${area.top * cell.h}px`;
        box.style.width = `${(area.right - area.left) * cell.w}px`;
        box.style.height = `${(area.bottom - area.top) * cell.h}px`;
        const img = box.firstElementChild as HTMLElement;
        img.style.left = `${(placement.col - area.left) * cell.w}px`;
        img.style.top = `${(placement.row - area.top) * cell.h}px`;
        img.style.width = `${cols * cell.w}px`;
        img.style.height = `${rows * cell.h}px`;
        next.set(key, box);
      }
    }
    for (const [key, box] of this.shown) if (!next.has(key)) box.remove();
    this.shown = next;
    this.missing = missing;
    if (due === Infinity) {
      this.cancelTimer();
    } else if ((!this.timer || due < this.timerDue) && this.later) {
      this.cancelTimer();
      this.timerDue = due;
      this.timer = setTimeout(() => {
        this.timer = null;
        this.timerDue = Infinity;
        this.later?.();
      }, Math.max(0, due - now));
    }
  }

  /** A light frame over the cells of a picture the page does not have, saying how to get it.
   *  Clicking or tapping it asks the server to redraw the pane at once. */
  private frame(placement: Placement, cell: { w: number; h: number }, next: Map<string, HTMLElement>) {
    for (const area of placement.areas) {
      if (next.size >= MAX_SHOWN) break;
      const key = `missing ${placement.id} ${area.top} ${area.left} ${area.bottom} ${area.right}`;
      let box = this.shown.get(key) ?? next.get(key);
      if (!box) {
        const button = document.createElement("button");
        button.type = "button";
        button.className = "term-picture-missing";
        button.textContent = strings.terminal.pictureMissing;
        button.title = strings.terminal.pictureMissing;
        button.addEventListener("click", (event) => {
          event.stopPropagation();
          this.onRedraw?.();
        });
        box = button;
        this.layer.append(box);
      }
      box.style.left = `${area.left * cell.w}px`;
      box.style.top = `${area.top * cell.h}px`;
      box.style.width = `${(area.right - area.left) * cell.w}px`;
      box.style.height = `${(area.bottom - area.top) * cell.h}px`;
      next.set(key, box);
    }
  }
}
