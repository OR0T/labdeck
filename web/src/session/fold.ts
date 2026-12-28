// Claude Code, in its standard renderer, draws a menu under the prompt: the screen scrolls up to
// make room, and once the menu closes its rows stay blank below the prompt, as a program cannot
// bring back what scrolled away. The view goes back over it instead, so the prompt is at the
// bottom again.
import type { Terminal } from "@xterm/xterm";

/** Rows have to stay blank this long: a screen drawn again is blank for a moment too. */
const QUIET_MS = 120;

export interface Fold {
  /** Shows the end of what was written, from wherever the user went. */
  end(): void;
  /** The user moved the view. */
  looked(): void;
  /** The screen starts anew. */
  reset(): void;
  /** How many rows further down than on the program's own screen everything shows. */
  shift(): number;
  dispose(): void;
}

export function foldBlank(term: Terminal, wanted: () => boolean, moved: () => void): Fold {
  let shift = 0;
  let atEnd = true;
  /** The view was moved, from here or by the user. The emulator then takes the user to be reading above and does
   *  not follow the output, until the view is moved to the end again. */
  let held = false;
  let timer: ReturnType<typeof setTimeout> | undefined;
  /** The fewest blank rows seen while waiting. */
  let least = 0;

  /** The blank rows at the bottom that lines from above can take the place of. */
  const blank = () => {
    const buffer = term.buffer.active;
    if (buffer.type !== "normal" || !wanted()) return 0;
    let row = term.rows - 1;
    while (row > buffer.cursorY && !buffer.getLine(buffer.baseY + row)?.translateToString(true).trim()) row--;
    return Math.min(term.rows - 1 - row, buffer.baseY);
  };
  const show = () => {
    const buffer = term.buffer.active;
    const to = buffer.baseY - shift;
    if (buffer.viewportY !== to) {
      term.scrollToLine(to);
      // It counts from where its scrollbar stood, which is not the view's place once lines were
      // cleared above; the first move puts the two together.
      if (buffer.viewportY !== to) term.scrollToLine(to);
      held = shift > 0 || buffer.viewportY !== to;
    }
    moved();
  };
  const forget = () => {
    clearTimeout(timer);
    timer = undefined;
  };
  const settle = () => {
    const rows = blank();
    if (rows <= shift) {
      forget();
      shift = rows;
    } else {
      least = timer === undefined ? rows : Math.min(least, rows);
      timer ??= setTimeout(() => {
        timer = undefined;
        shift = least;
        if (atEnd) show();
        // More of them are blank by now, and nothing more may be written: they wait their turn.
        settle();
      }, QUIET_MS);
    }
    if (atEnd && (shift > 0 || held)) show();
  };
  const written = term.onWriteParsed(settle);

  return {
    end() {
      atEnd = true;
      show();
    },
    looked() {
      const buffer = term.buffer.active;
      atEnd = buffer.viewportY >= buffer.baseY - shift;
      if (!atEnd) held = true;
      else if (shift > 0) show();
      // With nothing above, the emulator has not noticed that the user is back at the end.
      else if (buffer.baseY > 0) held = false;
    },
    reset() {
      forget();
      shift = 0;
      atEnd = true;
    },
    shift: () => (atEnd ? shift : 0),
    dispose() {
      forget();
      written.dispose();
    },
  };
}
