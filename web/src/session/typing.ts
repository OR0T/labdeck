// Typing into a terminal from a text field of our own.
//
// The terminal emulator's hidden field loses Hangul on iPad: syllables arrive as separate
// jamo. So the keyboard is read from a plain field here, and the rule is the one that works
// across browsers and keyboards: while an input method says it is composing, nothing leaves;
// when it is done, the whole field is sent and emptied in one step. A keyboard that rewrites
// the last syllable in place without saying so gets its last Hangul character held back
// until the next key shows it is finished.

import { arrowSequence, ctrlByte, held, type Arrow } from "./keys";

export interface TypingHost {
  /** Each key leaves at once (true), or the line waits for Enter (false). */
  direct(): boolean;
  send(text: string): void;
  /** Whether the on-screen Ctrl button is armed for the next character. */
  ctrl(): boolean;
  ctrlUsed(): void;
  applicationCursor(): boolean;
  bracketedPaste(): boolean;
}

export interface Typing {
  /** Sends what the field still holds; for keys that come from buttons. */
  flush(): void;
  dispose(): void;
}

const ARROWS: Record<string, Arrow> = { ArrowUp: "up", ArrowDown: "down", ArrowLeft: "left", ArrowRight: "right" };
/** Keys that move in the field's own text while a line is being written. */
const EDITING: Record<string, string> = { Home: "\x1b[H", End: "\x1b[F", PageUp: "\x1b[5~", PageDown: "\x1b[6~", Delete: "\x1b[3~" };

export function wireTyping(field: HTMLInputElement | HTMLTextAreaElement, host: TypingHost): Typing {
  let composing = false;
  // Enter pressed on an unfinished syllable: it follows the syllable.
  let enterWaits = false;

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
    const direct = host.direct();
    const empty = field.value === "";
    const say = (text: string) => {
      key.preventDefault();
      flush();
      host.send(text);
    };
    if (key.key.length === 1 && !key.altKey && (key.ctrlKey || host.ctrl())) {
      if (control(key.key)) {
        key.preventDefault();
        if (!key.ctrlKey) host.ctrlUsed();
      }
      return;
    }
    if (key.key === "Enter") {
      key.preventDefault();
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
    } else if (key.key === "ArrowUp" || key.key === "ArrowDown") {
      say(arrowSequence(ARROWS[key.key], host.applicationCursor()));
    } else if (key.key in ARROWS) {
      if (direct || empty) say(arrowSequence(ARROWS[key.key], host.applicationCursor()));
    } else if (key.key in EDITING) {
      if (direct || empty) say(EDITING[key.key]);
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
    composing = true;
    enterWaits = false;
  };
  const onCompositionEnd = () => {
    composing = false;
    settle(true);
  };

  const onPaste = (event: Event) => {
    if (!host.direct()) return;
    const text = (event as ClipboardEvent).clipboardData?.getData("text/plain");
    if (text === undefined) return;
    event.preventDefault();
    flush();
    const lines = text.replace(/\r?\n/g, "\r");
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
    dispose() {
      for (const [name, listener] of listeners) field.removeEventListener(name, listener);
    },
  };
}
