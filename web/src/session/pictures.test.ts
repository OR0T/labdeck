import { Unicode11Addon } from "@xterm/addon-unicode11";
import { Terminal } from "@xterm/xterm";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { strings } from "../strings";
import { Concealer, MAX_BYTES, MAX_CELLS, MAX_DRAWN_PIXELS, MAX_PER_PICTURE, MAX_SHOWN, MISSING_AFTER, Pictures, placements } from "./pictures";

const PNG = "iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAIAAAD91JpzAAAAEklEQVR4nGP4z8DAAMIg4j8DAB7wA/1vQZA5AAAAAElFTkSuQmCC";
const PLACEHOLDER = "\u{10EEEE}";
// The first row/column diacritics of the kitty protocol: 0, 1, 2.
const MARK = ["̅", "̍", "̎"];

/** A terminal that measures characters as the page's does. */
function terminal(): Terminal {
  const term = new Terminal({ cols: 40, rows: 10, allowProposedApi: true });
  term.loadAddon(new Unicode11Addon());
  term.unicode.activeVersion = "11";
  return term;
}

function write(term: Terminal, text: string): Promise<void> {
  return new Promise((done) => term.write(text, done));
}

/** The cells Claude Code prints for a picture `cols` × `rows` at row `y`, column `x`. */
function block(colour: string, x: number, y: number, cols: number, rows: number, firstRow = 0): string {
  let out = "";
  for (let r = firstRow; r < rows; r++) {
    out += `\x1b[${y + r - firstRow + 1};${x + 1}H\x1b[${colour}m`;
    for (let c = 0; c < cols; c++) out += PLACEHOLDER + MARK[r] + MARK[c];
    out += "\x1b[39m";
  }
  return out;
}

/** One area of cells, from `top`/`left` to just before `bottom`/`right`. */
const area = (top: number, left: number, bottom: number, right: number) => ({ top, left, bottom, right });

describe("placements", () => {
  it("finds where a picture's placeholders put it, its id from their colour, and the cells they fill", async () => {
    const term = terminal();
    await write(term, "text " + block("38;5;42", 5, 2, 3, 2) + "\x1b[8;1Hmore");
    expect(placements(term)).toEqual([{ id: 42, row: 2, col: 5, cols: 3, rows: 2, areas: [area(2, 5, 4, 8)] }]);
  });

  it("puts a picture whose top has scrolled away above the screen, drawn in the cells still there", async () => {
    const term = terminal();
    await write(term, block("38;5;7", 0, 0, 2, 3, 1));
    expect(placements(term)).toEqual([{ id: 7, row: -1, col: 0, cols: 2, rows: 3, areas: [area(0, 0, 2, 2)] }]);
  });

  it("reads a 24-bit colour as the id, and fills in a column a cell leaves out", async () => {
    const term = terminal();
    await write(term, `\x1b[3;4H\x1b[38;2;0;1;2m${PLACEHOLDER}${MARK[0]}${MARK[0]}${PLACEHOLDER}${MARK[0]}${PLACEHOLDER}${MARK[0]}\x1b[39m`);
    expect(placements(term)).toEqual([{ id: 258, row: 2, col: 3, cols: 3, rows: 1, areas: [area(2, 3, 3, 6)] }]);
  });

  it("keeps cells that claim one picture far apart as areas of their own", async () => {
    const term = terminal();
    // Row 0, column 0 claimed at the top left, and row 2, column 2 claimed far below: the
    // cells between hold no placeholder and get no picture.
    await write(term, `\x1b[1;1H\x1b[38;5;5m${PLACEHOLDER}${MARK[0]}${MARK[0]}\x1b[10;3H${PLACEHOLDER}${MARK[2]}${MARK[2]}\x1b[39m`);
    const found = placements(term);
    expect(found).toHaveLength(2);
    expect(found.flatMap((one) => one.areas)).toEqual([area(0, 0, 1, 1), area(9, 2, 10, 3)]);
  });

  it("finds nothing on an ordinary screen", async () => {
    const term = terminal();
    await write(term, "\x1b[31mhello\x1b[0m 한글");
    expect(placements(term)).toEqual([]);
  });
});

describe("Pictures", () => {
  const cell = { w: 10, h: 20 };
  let made: string[] = [];
  let revoked: string[] = [];
  beforeEach(() => {
    made = [];
    revoked = [];
    vi.stubGlobal("URL", Object.assign(Object.create(URL), {
      createObjectURL: (blob: Blob) => {
        expect(blob.type).toBe("image/png");
        made.push(`blob:picture-${made.length}`);
        return made[made.length - 1];
      },
      revokeObjectURL: (url: string) => revoked.push(url),
    }));
  });
  afterEach(() => vi.unstubAllGlobals());

  const at = (id: number, row: number, col: number, cols: number, rows: number, areas = [area(row, col, row + rows, col + cols)]) => ({ id, row, col, cols, rows, areas });

  it("draws a picture over the cells that hold its placeholders and takes it away when it is gone", () => {
    const layer = document.createElement("div");
    const pictures = new Pictures(layer);
    pictures.add({ id: 42, cols: 3, rows: 2, png: PNG });
    expect(made).toEqual(["blob:picture-0"]);
    pictures.draw([at(42, 2, 5, 3, 2)], cell);
    const box = layer.querySelector<HTMLElement>(".term-picture-area")!;
    expect([box.style.left, box.style.top, box.style.width, box.style.height]).toEqual(["50px", "40px", "30px", "40px"]);
    const img = box.querySelector("img")!;
    expect(img.src).toBe("blob:picture-0");
    expect(img.className).toBe("term-picture");
    expect([img.style.left, img.style.top, img.style.width, img.style.height]).toEqual(["0px", "0px", "30px", "40px"]);

    // Its placeholders scrolled out of sight.
    pictures.draw([], cell);
    expect(layer.querySelector("img")).toBeNull();

    // Its top has scrolled away: the picture is cut at the screen's top.
    pictures.draw([at(42, -1, 0, 3, 2, [area(0, 0, 1, 3)])], cell);
    expect(layer.querySelector<HTMLElement>(".term-picture-area")!.style.height).toBe("20px");
    expect(layer.querySelector("img")!.style.top).toBe("-20px");
    pictures.remove(42);
    expect(revoked).toEqual(["blob:picture-0"]);
    pictures.draw([at(42, -1, 0, 3, 2)], cell);
    expect(layer.querySelector("img")).toBeNull();
  });

  it("decodes a picture once, however many placements and screens show it", () => {
    const layer = document.createElement("div");
    const pictures = new Pictures(layer);
    pictures.add({ id: 1, cols: 2, rows: 1, png: PNG });
    for (let i = 0; i < 5; i++) pictures.draw([at(1, 0, 0, 2, 1), at(1, 3, 0, 2, 1)], cell);
    pictures.place(1, 4, 2);
    pictures.draw([at(1, 0, 0, 4, 2)], cell);
    expect(made).toHaveLength(1);
    expect([...layer.querySelectorAll("img")].map((img) => img.src)).toEqual(["blob:picture-0"]);
    expect(layer.querySelector("img")!.style.width).toBe("40px");
    // Sent again under its id: the new one is shown, and the old one let go.
    pictures.add({ id: 1, cols: 2, rows: 1, png: PNG });
    pictures.draw([at(1, 0, 0, 2, 1)], cell);
    expect(revoked).toEqual(["blob:picture-0"]);
    expect(layer.querySelector("img")!.src).toBe("blob:picture-1");
  });

  it("a lone placeholder cell shows one cell of its picture, whatever size the picture claims", () => {
    const layer = document.createElement("div");
    const pictures = new Pictures(layer);
    pictures.add({ id: 3, cols: 500, rows: 500, png: PNG });
    pictures.draw([at(3, -296, -296, 297, 297, [area(0, 0, 1, 1)])], cell);
    const box = layer.querySelector<HTMLElement>(".term-picture-area")!;
    expect([box.style.width, box.style.height]).toEqual(["10px", "20px"]);
    // The picture's own box is no larger than the protocol can number.
    expect(layer.querySelector("img")!.style.width).toBe(`${MAX_CELLS * 10}px`);
  });

  it("draws a bounded number of placements", () => {
    const layer = document.createElement("div");
    const pictures = new Pictures(layer);
    pictures.add({ id: 1, cols: 1, rows: 1, png: PNG });
    pictures.add({ id: 2, cols: 1, rows: 1, png: PNG });
    // A screen of single cells, each claiming to be row 0, column 0 of the picture.
    const screen = (id: number) => Array.from({ length: 80 * 24 }, (_, i) => at(id, Math.floor(i / 80), i % 80, 1, 1));
    pictures.draw(screen(1), cell);
    expect(layer.querySelectorAll("img")).toHaveLength(MAX_PER_PICTURE);
    pictures.draw([...screen(1), ...screen(2), ...Array.from({ length: 10 }, (_, n) => screen(n + 3)).flat()], cell);
    expect(layer.querySelectorAll("img").length).toBeLessThanOrEqual(MAX_SHOWN);
    expect(made).toHaveLength(2);
  });

  it("draws nothing for placeholders of a picture it does not have, and lets every picture go on clear", () => {
    const layer = document.createElement("div");
    const pictures = new Pictures(layer);
    pictures.draw([at(9, 0, 0, 1, 1)], cell);
    expect(layer.children).toHaveLength(0);
    expect(pictures.wanted()).toBe(false);
    pictures.add({ id: 9, cols: 1, rows: 1, png: PNG });
    pictures.add({ id: 10, cols: 1, rows: 1, png: PNG });
    expect(pictures.wanted()).toBe(true);
    pictures.keep([10]);
    expect(revoked).toEqual(["blob:picture-0"]);
    pictures.clear();
    expect(revoked).toEqual(["blob:picture-0", "blob:picture-1"]);
    expect(pictures.wanted()).toBe(false);
  });

  it("frames the cells of a picture it does not have, quietly and only once it has had time to come", () => {
    vi.useFakeTimers();
    try {
      const layer = document.createElement("div");
      const later = vi.fn();
      const pictures = new Pictures(layer, later);
      expect(pictures.wanted()).toBe(false);
      // The screen has had placeholders: they are looked for from now on.
      pictures.saw();
      expect(pictures.wanted()).toBe(true);
      pictures.draw([at(9, 1, 2, 3, 2)], cell);
      expect(layer.children).toHaveLength(0);
      vi.advanceTimersByTime(MISSING_AFTER);
      expect(later).toHaveBeenCalledTimes(1);
      pictures.draw([at(9, 1, 2, 3, 2)], cell);
      const frame = layer.querySelector<HTMLElement>(".term-picture-missing")!;
      expect(frame.textContent).toBe(strings.terminal.pictureMissing);
      expect(frame.title).toBe(strings.terminal.pictureMissing);
      expect([frame.style.left, frame.style.top, frame.style.width, frame.style.height]).toEqual(["20px", "20px", "30px", "40px"]);
      expect(layer.querySelector("img")).toBeNull();
      // The picture comes after all: it takes the frame's place.
      pictures.add({ id: 9, cols: 3, rows: 2, png: PNG });
      pictures.draw([at(9, 1, 2, 3, 2)], cell);
      expect(layer.querySelector(".term-picture-missing")).toBeNull();
      expect(layer.querySelector("img")).not.toBeNull();
      // A new connection, whose pictures are on their way, waits again before it frames any.
      pictures.clear();
      pictures.saw();
      pictures.draw([at(9, 1, 2, 3, 2)], cell);
      expect(layer.querySelector(".term-picture-missing")).toBeNull();
      // Placeholders that went before their time leave nothing to frame, and cancel the timer.
      later.mockClear();
      pictures.draw([], cell);
      vi.advanceTimersByTime(MISSING_AFTER);
      expect(later).not.toHaveBeenCalled();
      pictures.draw([at(9, 1, 2, 3, 2)], cell);
      expect(layer.querySelector(".term-picture-missing")).toBeNull();
      // Clearing cancels a pending timer so unmounting or reconnecting never fires it late.
      pictures.clear();
      vi.advanceTimersByTime(MISSING_AFTER);
      expect(later).not.toHaveBeenCalled();
      // Two missing pictures seen at different times each trigger when their own wait elapses.
      pictures.saw();
      pictures.draw([at(10, 0, 0, 2, 1)], cell);
      vi.advanceTimersByTime(1000);
      pictures.draw([at(10, 0, 0, 2, 1), at(11, 2, 0, 2, 1)], cell);
      vi.advanceTimersByTime(MISSING_AFTER - 1000);
      expect(later).toHaveBeenCalledTimes(1);
      pictures.draw([at(10, 0, 0, 2, 1), at(11, 2, 0, 2, 1)], cell);
      expect(layer.querySelectorAll(".term-picture-missing")).toHaveLength(1);
      vi.advanceTimersByTime(1000);
      expect(later).toHaveBeenCalledTimes(2);
      pictures.draw([at(10, 0, 0, 2, 1), at(11, 2, 0, 2, 1)], cell);
      expect(layer.querySelectorAll(".term-picture-missing")).toHaveLength(2);
    } finally {
      vi.useRealTimers();
    }
  });

  it("clicking the missing frame asks for a redraw at once", () => {
    vi.useFakeTimers();
    try {
      const layer = document.createElement("div");
      const later = vi.fn();
      const redraw = vi.fn();
      const pictures = new Pictures(layer, later, redraw);
      pictures.saw();
      pictures.draw([at(9, 1, 2, 3, 2)], cell);
      vi.advanceTimersByTime(MISSING_AFTER);
      pictures.draw([at(9, 1, 2, 3, 2)], cell);
      const frame = layer.querySelector<HTMLButtonElement>("button.term-picture-missing");
      expect(frame).not.toBeNull();
      frame!.click();
      expect(redraw).toHaveBeenCalledTimes(1);
    } finally {
      vi.useRealTimers();
    }
  });

  it("draws pictures together of no more pixels than a bound, whatever few bytes claim them", () => {
    const layer = document.createElement("div");
    const pictures = new Pictures(layer);
    // Each a few bytes claiming 8192 × 3906 pixels, which a browser decodes to 128 MB.
    for (let id = 1; id <= 20; id++) pictures.add({ id, cols: 1, rows: 1, width: 8192, height: 3906, png: PNG });
    pictures.draw(Array.from({ length: 20 }, (_, n) => at(n + 1, 0, n, 1, 1)), cell);
    const drawn = new Set([...layer.querySelectorAll("img")].map((img) => img.src));
    expect(drawn.size).toBeGreaterThan(0);
    expect(drawn.size * 8192 * 3906).toBeLessThanOrEqual(MAX_DRAWN_PIXELS);
  });

  it("a picture that cannot be decoded leaves the one under its id as it was", () => {
    const layer = document.createElement("div");
    const pictures = new Pictures(layer);
    pictures.add({ id: 1, cols: 1, rows: 1, png: PNG });
    expect(() => pictures.add({ id: 1, cols: 1, rows: 1, png: "AAAAA" })).not.toThrow();
    pictures.draw([at(1, 0, 0, 1, 1)], cell);
    expect(layer.querySelector("img")!.src).toBe("blob:picture-0");
    expect(revoked).toEqual([]);
  });

  it("keeps a bounded number of bytes, the newest first", () => {
    const layer = document.createElement("div");
    const pictures = new Pictures(layer);
    const big = PNG + "A".repeat(Math.floor((MAX_BYTES * 4) / 3 / 3));
    for (let id = 1; id <= 5; id++) pictures.add({ id, cols: 1, rows: 1, png: big });
    expect(pictures.bytes()).toBeLessThanOrEqual(MAX_BYTES);
    expect(revoked.length).toBeGreaterThan(0);
    pictures.draw([at(1, 0, 1, 1, 1), at(5, 0, 5, 1, 1)], cell);
    expect(layer.querySelectorAll("img")).toHaveLength(1);
    expect(layer.querySelector<HTMLElement>(".term-picture-area")!.style.left).toBe("50px");
  });
});

describe("Concealer", () => {
  const bytes = (text: string) => new TextEncoder().encode(text);

  it("marks placeholder cells invisible, so no renderer draws their glyphs, and leaves them placeable", async () => {
    const term = terminal();
    const concealer = new Concealer();
    const text = `\x1b[38;5;42m${PLACEHOLDER}${MARK[0]}${MARK[0]}${PLACEHOLDER}${MARK[0]}${MARK[1]}\x1b[39mAFTER`;
    // Split inside a placeholder's bytes, as a socket may split it.
    const all = bytes(text);
    for (const part of [all.slice(0, 7), all.slice(7, 13), all.slice(13)]) {
      await new Promise<void>((done) => term.write(concealer.feed(part), done));
    }
    const line = term.buffer.active.getLine(0)!;
    expect([0, 1].map((x) => [line.getCell(x)!.isInvisible(), line.getCell(x)!.getChars()])).toEqual([
      [1073741824, `${PLACEHOLDER}${MARK[0]}${MARK[0]}`],
      [1073741824, `${PLACEHOLDER}${MARK[0]}${MARK[1]}`],
    ]);
    expect(line.getCell(2)!.isInvisible()).toBe(0);
    expect(line.translateToString(true).endsWith("AFTER")).toBe(true);
    expect(placements(term)).toEqual([{ id: 42, row: 0, col: 0, cols: 2, rows: 1, areas: [area(0, 0, 1, 2)] }]);
  });

  /** Writes `parts` through one Concealer into a fresh terminal, and gives the terminal. */
  async function through(parts: string[] | Uint8Array[]) {
    const term = terminal();
    const concealer = new Concealer();
    for (const part of parts) {
      const data = typeof part === "string" ? bytes(part) : part;
      await new Promise<void>((done) => term.write(concealer.feed(data), done));
    }
    return term;
  }

  it("tells whether the output has had a placeholder", () => {
    const concealer = new Concealer();
    concealer.feed(new TextEncoder().encode("plain \x1b[31mred\x1b[0m"));
    expect(concealer.seen).toBe(false);
    const cell = new TextEncoder().encode(`\x1b[38;5;9m${PLACEHOLDER}${MARK[0]}${MARK[0]}\x1b[39m`);
    concealer.feed(cell.subarray(0, 8));
    concealer.feed(cell.subarray(8));
    expect(concealer.seen).toBe(true);
  });

  it("leaves text hidden that the program itself hid", async () => {
    const term = await through([`\x1b[8m${PLACEHOLDER}${MARK[0]}${MARK[0]}SECRET\x1b[28mshown`]);
    const line = term.buffer.active.getLine(0)!;
    const hidden = (x: number) => line.getCell(x)!.isInvisible() !== 0;
    expect([0, 1, 6, 7].map(hidden)).toEqual([true, true, true, false]);
    // And text after a placeholder the program did not hide is shown again.
    const shown = await through([`${PLACEHOLDER}${MARK[0]}${MARK[0]}x`]);
    expect(shown.buffer.active.getLine(0)!.getCell(1)!.isInvisible()).toBe(0);
  });

  it("puts nothing inside a title, a link or another string", async () => {
    const titled = vi.fn();
    const term = terminal();
    term.onTitleChange(titled);
    const concealer = new Concealer();
    const text = `\x1b]0;a ${PLACEHOLDER}${MARK[0]} title\x07\x1bP1$r${PLACEHOLDER}\x1b\\after`;
    const all = bytes(text);
    // Split in the middle of the title and of the placeholder in it.
    for (const part of [all.slice(0, 5), all.slice(5, 8), all.slice(8)]) {
      const out = concealer.feed(part);
      expect(new TextDecoder().decode(out)).not.toContain("\x1b[8m");
      await new Promise<void>((done) => term.write(out, done));
    }
    expect(titled).toHaveBeenCalledWith(`a ${PLACEHOLDER}${MARK[0]} title`);
    expect(term.buffer.active.getLine(0)!.translateToString(true)).toBe("after");
  });

  it("reads marks of every UTF-8 length, split anywhere", async () => {
    // U+0483 (two bytes), U+A66F (three) and U+1D242 (four) are row and column marks too.
    const text = `\x1b[38;5;9m${PLACEHOLDER}\u0483\uA66F${PLACEHOLDER}\u{1D242}\u{1D242}x`;
    const all = bytes(text);
    for (let cut = 1; cut < all.length; cut++) {
      const term = await through([all.slice(0, cut), all.slice(cut)]);
      const line = term.buffer.active.getLine(0)!;
      expect([line.getCell(0)!.getChars(), line.getCell(0)!.isInvisible() !== 0], `cut at ${cut}`).toEqual([`${PLACEHOLDER}\u0483\uA66F`, true]);
      expect([line.getCell(1)!.getChars(), line.getCell(1)!.isInvisible() !== 0], `cut at ${cut}`).toEqual([`${PLACEHOLDER}\u{1D242}\u{1D242}`, true]);
      expect(line.getCell(2)!.isInvisible(), `cut at ${cut}`).toBe(0);
    }
  });

  it("takes a burst of colour in about the time a plain copy of it takes", () => {
    // 4 MiB of characters each with a colour of its own, as a full-screen program draws, in the
    // 64 KiB frames the server sends.
    let text = "";
    for (let i = 0; text.length < 4 * 1024 * 1024; i++) text += `\x1b[38;5;${i % 256}m${String.fromCharCode(33 + (i % 90))}`;
    const all = bytes(text);
    const frames: Uint8Array[] = [];
    for (let at = 0; at < all.length; at += 64 * 1024) frames.push(all.subarray(at, at + 64 * 1024));
    const time = (run: () => void) => {
      const start = performance.now();
      run();
      return performance.now() - start;
    };
    const concealer = new Concealer();
    const concealing = time(() => frames.forEach((frame) => concealer.feed(frame)));
    // A copy loop over the same bytes, byte by byte: the scale of one pass.
    const copying = time(() =>
      frames.forEach((frame) => {
        const out = new Uint8Array(frame.length);
        for (let n = 0; n < frame.length; n++) out[n] = frame[n];
      }),
    );
    expect(concealing, `${concealing.toFixed(0)} ms against ${copying.toFixed(0)} ms`).toBeLessThan(20 * Math.max(copying, 5));
  });

  it("takes broken UTF-8 after a placeholder as a byte of its own, and an escape after it whole", async () => {
    // A lead byte (CD) whose next byte is no continuation: the ESC after it is an ESC.
    const concealer = new Concealer();
    const input = Uint8Array.from([...bytes(PLACEHOLDER + MARK[0] + MARK[0]), 0xcd, ...bytes("\x1b[31mred")]);
    const out = new TextDecoder().decode(concealer.feed(input));
    expect(out).toContain("\x1b[31mred");
    expect(out).not.toContain("\x1b\x1b[28m");
  });

  it("follows the program's own hiding across a save and restore, a screen switch and a soft reset", async () => {
    const placeholder = `${PLACEHOLDER}${MARK[0]}${MARK[0]}`;
    // Hidden, saved, shown, restored: after the restore the program's text is hidden again,
    // and nothing of ours may show it.
    for (const [save, restore] of [
      ["\x1b7", "\x1b8"],
      ["\x1b[s", "\x1b[u"],
      ["\x1b[?1049h", "\x1b[?1049l"],
    ]) {
      const term = await through([`\x1b[8m${save}\x1b[28m${restore}${placeholder}SECRET`]);
      const line = term.buffer.active.getLine(0)!;
      expect([line.getCell(0)!.isInvisible() !== 0, line.getCell(1)!.isInvisible() !== 0], `${JSON.stringify(save)}`).toEqual([true, true]);
    }
    // A soft reset ends the program's hiding: a placeholder after it is hidden by us, the text after shown.
    const term = await through([`\x1b[8m\x1b[!p${placeholder}shown`]);
    const line = term.buffer.active.getLine(0)!;
    expect([line.getCell(0)!.isInvisible() !== 0, line.getCell(1)!.isInvisible() !== 0]).toEqual([true, false]);
  });

  it("follows 8-bit controls as the terminal does", async () => {
    const titled = vi.fn();
    const term = terminal();
    term.onTitleChange(titled);
    const concealer = new Concealer();
    // OSC and ST as C1 characters, a placeholder inside the title, then SGR 8 as a C1 CSI.
    const text = `\u009d0;t ${PLACEHOLDER}\u009c\u009b8m${PLACEHOLDER}${MARK[0]}${MARK[0]}SECRET`;
    const out = concealer.feed(bytes(text));
    await new Promise<void>((done) => term.write(out, done));
    expect(titled).toHaveBeenCalledWith(`t ${PLACEHOLDER}`);
    const line = term.buffer.active.getLine(0)!;
    expect([line.getCell(0)!.isInvisible() !== 0, line.getCell(1)!.isInvisible() !== 0]).toEqual([true, true]);
  });

  it("reads an SGR's parameters as the terminal does", async () => {
    const placeholder = `${PLACEHOLDER}${MARK[0]}${MARK[0]}`;
    const hiddenAfter = async (sgr: string) => {
      const term = await through([`${sgr}${placeholder}x`]);
      return term.buffer.active.getLine(0)!.getCell(1)!.isInvisible() !== 0;
    };
    // Colours whose numbers hold an 8 hide nothing; an 8 among other attributes does.
    expect(await hiddenAfter("\x1b[38;5;8m")).toBe(false);
    expect(await hiddenAfter("\x1b[38;2;8;8;8m")).toBe(false);
    expect(await hiddenAfter("\x1b[38:5:8m")).toBe(false);
    expect(await hiddenAfter("\x1b[1;8;31m")).toBe(true);
    expect(await hiddenAfter("\x1b[8;0m")).toBe(false);
    expect(await hiddenAfter("\x1b[?8m")).toBe(false);
  });

  it("passes other output through as it is", () => {
    const concealer = new Concealer();
    const plain = bytes("\x1b[31mred 한글 \u{1F600}\x1b[0m");
    expect(concealer.feed(plain)).toEqual(plain);
    // A byte that only starts the sequence is held until the rest shows what it is.
    expect(concealer.feed(Uint8Array.of(0xf4))).toEqual(new Uint8Array());
    expect(concealer.feed(Uint8Array.of(0x8f, 0x80, 0x80))).toEqual(Uint8Array.of(0xf4, 0x8f, 0x80, 0x80));
  });
});
