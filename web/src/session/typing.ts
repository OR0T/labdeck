// Typing into a terminal from a text field of our own.
//
// The terminal emulator's hidden field loses Hangul on iPad: syllables arrive as separate
// jamo. So the keyboard is read from a plain field here, and the rule is the one that works
// across browsers and keyboards: while an input method says it is composing, nothing leaves;
// when it is done, the whole field is sent and emptied in one step. That step waits until the
// browser is through with the key that ended the composing: Safari writes the finished text,
// or the space that ended it, into the field after it says composing ended, and a field
// emptied before then gets that text again (typed twice) or keeps the space (lost). A keyboard
// that rewrites the last syllable in place without saying so gets its last Hangul character
// held back until the next key shows it is finished.

import { arrowSequence, ctrlByte, held, type Arrow } from "./keys";
import { tmuxKey } from "./prefix";

export interface TypingHost {
  /** Each key leaves at once (true), or the line waits for Enter (false). */
  direct(): boolean;
  send(text: string): void;
  /** Whether the on-screen Ctrl button is armed for the next character. */
  ctrl(): boolean;
  ctrlUsed(): void;
  applicationCursor(): boolean;
  bracketedPaste(): boolean;
  /** Offered every key by its tmux name before it is typed; true when the screen took it. */
  key?(name: string): boolean;
  /** The screen waits for one key (after tmux's prefix), also from a keyboard that tells none. */
  armed?(): boolean;
}

export interface Typing {
  /** Sends what the field still holds; for keys that come from buttons. */
  flush(): void;
  /** Tab from a button: the line being written goes with it, for the shell to complete. */
  tab(): void;
  dispose(): void;
}

const ARROWS: Record<string, Arrow> = { ArrowUp: "up", ArrowDown: "down", ArrowLeft: "left", ArrowRight: "right" };
/** Keys that move in the field's own text while a line is being written. */
const EDITING: Record<string, string> = { Home: "\x1b[H", End: "\x1b[F", PageUp: "\x1b[5~", PageDown: "\x1b[6~", Delete: "\x1b[3~" };
/** Keys that are never text. */
const FUNCTION: Record<string, string> = {
  F1: "\x1bOP", F2: "\x1bOQ", F3: "\x1bOR", F4: "\x1bOS", F5: "\x1b[15~", F6: "\x1b[17~", F7: "\x1b[18~", F8: "\x1b[19~",
  F9: "\x1b[20~", F10: "\x1b[21~", F11: "\x1b[23~", F12: "\x1b[24~", Insert: "\x1b[2~",
};
/** Two Enter keys this close together are one press told twice. */
const SAME_ENTER_MS = 50;

/** The Latin letter printed on a key, whatever the layout types with it. */
const latin = (code: string) => /^Key[A-Z]$/.exec(code)?.[0].slice(3).toLowerCase() ?? "";
/** On Apple keyboards Option types characters of its own, so it is not taken as Meta. */
const apple = () => typeof navigator !== "undefined" && /Mac|iPhone|iPad/.test(navigator.platform);

/** A key with Shift, Alt or Ctrl held, the way xterm tells it: `ESC [ 1 ; m A`. */
function modified(sequence: string, modifiers: number): string {
  if (modifiers === 1) return sequence;
  const tilde = /^\x1b\[(\d+)~$/.exec(sequence);
  return tilde ? `\x1b[${tilde[1]};${modifiers}~` : `\x1b[1;${modifiers}${sequence.slice(-1)}`;
}

export function wireTyping(field: HTMLInputElement | HTMLTextAreaElement, given: TypingHost): Typing {
  // Some keyboards type a space that does not break (Option and Space on a Mac); a shell
  // reads it as part of the word, and "cd folder" becomes one unknown command.
  const host: TypingHost = { ...given, send: (text) => given.send(text.replaceAll("\u00a0", " ")) };
  let composing = false;
  /** Settling once the browser is through with the key that ended composing. */
  let after: ReturnType<typeof setTimeout> | undefined;
  // Enter pressed on an unfinished syllable: it follows the syllable.
  let enterWaits = false;
  let enterSent = -Infinity;

  const take = () => {
    const text = field.value;
    field.value = "";
    return text;
  };
  const flush = () => {
    if (!composing && host.direct() && field.value) host.send(take());
  };
  const enter = (end = "\r") => {
    if (host.direct()) {
      flush();
      host.send(end);
    } else {
      host.send(take() + end);
    }
  };
  const control = (ch: string): boolean => {
    const code = ctrlByte(ch);
    if (code === null) return false;
    flush();
    host.send(String.fromCharCode(code));
    return true;
  };

  /** After the field changed and nothing is being composed. */
  const settle = (fromInputMethod: boolean) => {
    if (host.direct() && field.value) {
      if (fromInputMethod) {
        host.send(take());
      } else {
        const [ready, waits] = held(field.value);
        if (ready) host.send(ready);
        if (field.value !== waits) field.value = waits;
      }
    }
    if (enterWaits) {
      enterWaits = false;
      enterSent = Date.now();
      enter();
    }
  };

  const onKeyDown = (event: Event) => {
    const key = event as KeyboardEvent;
    // Only `isComposing` tells: Safari gives the input method's key code (229) to an Enter
    // that comes after the syllable is already done.
    if (key.isComposing) {
      if (key.key === "Enter") enterWaits = true;
      return;
    }
    if (key.metaKey) return;
    const name = host.key ? tmuxKey(key) : null;
    if (name && host.key!(name)) {
      key.preventDefault();
      return;
    }
    const direct = host.direct();
    const empty = field.value === "";
    const say = (text: string) => {
      key.preventDefault();
      flush();
      host.send(text);
    };
    const modifiers = 1 + (key.shiftKey ? 1 : 0) + (key.altKey ? 2 : 0) + (key.ctrlKey ? 4 : 0);
    if (key.key.length === 1 && !key.altKey && (key.ctrlKey || host.ctrl())) {
      // With Shift these are the browser's own: copy, paste.
      if (key.ctrlKey && key.shiftKey) return;
      // A Korean layout tells the jamo; Ctrl means the letter printed on the key.
      if (control(ctrlByte(key.key) === null ? latin(key.code) || key.key : key.key)) {
        key.preventDefault();
        if (!key.ctrlKey) host.ctrlUsed();
      }
      return;
    }
    if (key.altKey && !key.ctrlKey) {
      // Alt is Meta: Escape, then the key. Readline and editors move by words with it.
      const meta =
        key.key === "Backspace" ? "\x7f" : key.key === "ArrowLeft" ? "b" : key.key === "ArrowRight" ? "f" : key.key.length === 1 && !apple() ? latin(key.code) || key.key : "";
      if (meta) {
        say(`\x1b${meta}`);
        return;
      }
    }
    if (key.key === "Enter") {
      key.preventDefault();
      // Chrome on macOS tells the Enter that ended a syllable a second time.
      if (Date.now() - enterSent < SAME_ENTER_MS) {
        enterSent = -Infinity;
        return;
      }
      // Told again before the syllable it ended was sent: that Enter, once, after the syllable.
      if (enterWaits) {
        enterWaits = false;
        enterSent = Date.now();
        enter();
        return;
      }
      // Shift+Enter is a new line inside the program's own input, where it has one.
      enter(key.shiftKey ? "\x1b\r" : "\r");
    } else if (key.key === "Escape") {
      say("\x1b");
    } else if (key.key === "Tab") {
      key.preventDefault();
      // The shell completes what was typed, so a line being written goes along.
      if (key.shiftKey) say("\x1b[Z");
      else host.send(`${take()}\t`);
    } else if (key.key === "Backspace") {
      if (empty) say("\x7f");
    } else if (key.key in FUNCTION) {
      say(modified(FUNCTION[key.key], modifiers));
    } else if (key.key === "ArrowUp" || key.key === "ArrowDown") {
      say(modified(arrowSequence(ARROWS[key.key], host.applicationCursor() && modifiers === 1), modifiers));
    } else if (key.key in ARROWS) {
      if (direct || empty) say(modified(arrowSequence(ARROWS[key.key], host.applicationCursor() && modifiers === 1), modifiers));
    } else if (key.key in EDITING) {
      if (direct || empty) say(modified(EDITING[key.key], modifiers));
    }
  };

  // On-screen keyboards do not always send a key event for these.
  const onBeforeInput = (event: Event) => {
    const input = event as InputEvent;
    if (composing || input.isComposing) return;
    if (input.inputType === "deleteContentBackward" && field.value === "") {
      input.preventDefault();
      host.send("\x7f");
    } else if (input.inputType === "insertLineBreak" || input.inputType === "insertParagraph") {
      input.preventDefault();
      enter();
    }
  };

  const onInput = (event: Event) => {
    const input = event as InputEvent;
    if (composing || input.isComposing) return;
    // The key after tmux's prefix, from a keyboard that sent no usable key event.
    if (host.armed?.() && input.data && [...input.data].length === 1 && field.value.endsWith(input.data)) {
      field.value = field.value.slice(0, -input.data.length);
      host.key?.(input.data === " " ? "Space" : input.data);
      return;
    }
    // The armed Ctrl button, for a keyboard that sent no usable key event.
    if (host.ctrl() && input.data?.length === 1 && field.value.endsWith(input.data) && ctrlByte(input.data) !== null) {
      field.value = field.value.slice(0, -1);
      control(input.data);
      host.ctrlUsed();
      return;
    }
    settle(false);
  };

  const onCompositionStart = () => {
    // One key may end a syllable and begin the next: the field is sent once both are done.
    if (after === undefined) enterWaits = false;
    clearTimeout(after);
    after = undefined;
    composing = true;
  };
  const onCompositionEnd = () => {
    composing = false;
    clearTimeout(after);
    after = setTimeout(() => {
      after = undefined;
      if (!composing) settle(true);
    }, 0);
  };

  const onPaste = (event: Event) => {
    // The terminal around the field listens for a paste as well and would send it again.
    event.stopPropagation();
    if (!host.direct()) return;
    const text = (event as ClipboardEvent).clipboardData?.getData("text/plain");
    if (text === undefined) return;
    event.preventDefault();
    flush();
    // The mark that ends a paste, inside what is pasted, would let the rest of it be typed as commands.
    const lines = text.replace(/\x1b\[20[01]~/g, "").replace(/\r?\n/g, "\r");
    host.send(host.bracketedPaste() ? `\x1b[200~${lines}\x1b[201~` : lines);
  };

  const listeners: [string, (event: Event) => void][] = [
    ["keydown", onKeyDown],
    ["beforeinput", onBeforeInput],
    ["input", onInput],
    ["compositionstart", onCompositionStart],
    ["compositionend", onCompositionEnd],
    ["paste", onPaste],
    ["blur", flush],
  ];
  for (const [name, listener] of listeners) field.addEventListener(name, listener);
  return {
    flush,
    tab: () => host.send(`${take()}\t`),
    dispose() {
      clearTimeout(after);
      for (const [name, listener] of listeners) field.removeEventListener(name, listener);
    },
  };
}
