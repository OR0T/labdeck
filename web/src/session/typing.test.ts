import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { wireTyping, type Typing } from "./typing";

let field: HTMLTextAreaElement;
let sent: string[];
let direct: boolean;
let ctrl: boolean;
let typing: Typing;
/** What the screen takes for itself: named keys it was offered, and whether it waits for one. */
let offered: string[];
let takes: (name: string) => boolean;
let waiting: boolean;

beforeEach(() => {
  vi.useFakeTimers();
  field = document.createElement("textarea");
  document.body.append(field);
  sent = [];
  direct = true;
  ctrl = false;
  offered = [];
  takes = () => false;
  waiting = false;
  typing = wireTyping(field, {
    key: (name) => {
      offered.push(name);
      return takes(name);
    },
    armed: () => waiting,
    direct: () => direct,
    send: (text) => sent.push(text),
    ctrl: () => ctrl,
    ctrlUsed: () => (ctrl = false),
    applicationCursor: () => false,
    bracketedPaste: () => false,
  });
});
afterEach(() => {
  vi.useRealTimers();
  typing.dispose();
  field.remove();
});

/** What a keyboard does for one plain character: the key, then the text in the field. */
function type(text: string) {
  for (const ch of text) {
    if (!key(ch)) continue;
    field.value += ch;
    field.dispatchEvent(new InputEvent("input", { data: ch, inputType: "insertText", bubbles: true }));
  }
}
/** Returns false when the page took the key for itself. */
function key(name: string, init: KeyboardEventInit = {}) {
  return field.dispatchEvent(new KeyboardEvent("keydown", { key: name, bubbles: true, cancelable: true, ...init }));
}
/** One syllable through an input method that says it is composing, as a hardware keyboard does. */
function compose(steps: string[], before = "") {
  field.dispatchEvent(new CompositionEvent("compositionstart"));
  for (const step of steps) {
    key("Process", { isComposing: true, keyCode: 229 });
    field.value = before + step;
    field.dispatchEvent(new InputEvent("input", { data: step, isComposing: true, bubbles: true }));
  }
}
function composed() {
  field.dispatchEvent(new CompositionEvent("compositionend"));
  // Safari reports the finished text once more, no longer composing.
  field.dispatchEvent(new InputEvent("input", { isComposing: false, bubbles: true }));
  // The browser is done with the key that ended the syllable.
  vi.advanceTimersByTime(0);
}

it("sends plain characters one by one and leaves the field empty", () => {
  type("ls");
  expect(sent).toEqual(["l", "s"]);
  expect(field.value).toBe("");
});

it("holds a syllable while it is being composed and sends it whole", () => {
  compose(["ㅎ", "하", "한"]);
  expect(sent).toEqual([]);
  expect(field.value).toBe("한");
  composed();
  expect(sent).toEqual(["한"]);
  expect(field.value).toBe("");
  // The next syllable starts in an empty field and is whole again.
  compose(["ㄱ", "그", "글"]);
  composed();
  expect(sent).toEqual(["한", "글"]);
});

it("holds the last Hangul character for a keyboard that rewrites it without composing", () => {
  for (const text of ["ㅎ", "하", "한", "한ㄱ"]) {
    field.value = text;
    field.dispatchEvent(new InputEvent("input", { bubbles: true }));
  }
  expect(sent).toEqual(["한"]);
  expect(field.value).toBe("ㄱ");
  // A key that is not text ends the wait: the held character goes first.
  key("Enter");
  expect(sent).toEqual(["한", "ㄱ", "\r"]);
  expect(field.value).toBe("");
});

it("sends Enter after the syllable it was pressed on", () => {
  compose(["ㄴ", "네"]);
  key("Enter", { isComposing: true, keyCode: 229 });
  expect(sent).toEqual([]);
  composed();
  expect(sent).toEqual(["네", "\r"]);
});

it("takes Enter with the input method's key code as Enter once composing is over", () => {
  compose(["ㄴ", "네"]);
  composed();
  key("Enter", { keyCode: 229 });
  expect(sent).toEqual(["네", "\r"]);
});

it("sends the keys a terminal knows", () => {
  for (const name of ["Escape", "Tab", "Backspace", "ArrowUp", "ArrowLeft", "Home", "End", "PageUp", "PageDown", "Delete"]) expect(key(name)).toBe(false);
  key("Tab", { shiftKey: true });
  key("Enter", { shiftKey: true });
  expect(sent).toEqual(["\x1b", "\t", "\x7f", "\x1b[A", "\x1b[D", "\x1b[H", "\x1b[F", "\x1b[5~", "\x1b[6~", "\x1b[3~", "\x1b[Z", "\x1b\r"]);
});

it("sends control characters from the keyboard's Ctrl and from the armed button", () => {
  expect(key("c", { ctrlKey: true })).toBe(false);
  ctrl = true;
  expect(key("d")).toBe(false);
  expect(ctrl).toBe(false);
  type("x");
  expect(sent).toEqual(["\x03", "\x04", "x"]);
});

it("leaves the browser's own shortcuts alone", () => {
  expect(key("c", { metaKey: true })).toBe(true);
  expect(key("r", { metaKey: true })).toBe(true);
  expect(sent).toEqual([]);
});

it("in line mode keeps the text until Enter", () => {
  direct = false;
  type("echo 1");
  expect(sent).toEqual([]);
  expect(field.value).toBe("echo 1");
  expect(key("ArrowLeft")).toBe(true);
  key("Enter");
  expect(sent).toEqual(["echo 1\r"]);
  expect(field.value).toBe("");
  // With nothing typed, the keys go to the terminal: history, and erasing what is there.
  key("ArrowUp");
  key("Backspace");
  expect(sent).toEqual(["echo 1\r", "\x1b[A", "\x7f"]);
});

it("in line mode sends the line with Enter once its last syllable is finished", () => {
  direct = false;
  type("echo ");
  compose(["ㄴ", "네"], "echo ");
  key("Enter", { isComposing: true, keyCode: 229 });
  expect(sent).toEqual([]);
  composed();
  expect(sent).toEqual(["echo 네\r"]);
  expect(field.value).toBe("");
});

it("in line mode Tab sends what is typed for the shell to complete", () => {
  direct = false;
  type("cd wo");
  expect(key("Tab")).toBe(false);
  expect(sent).toEqual(["cd wo\t"]);
  expect(field.value).toBe("");
});

it("sends what is held when asked, before a key from a button", () => {
  field.value = "글";
  field.dispatchEvent(new InputEvent("input", { bubbles: true }));
  expect(sent).toEqual([]);
  typing.flush();
  expect(sent).toEqual(["글"]);
  expect(field.value).toBe("");
});

it("wraps pasted text when the program asked for that", () => {
  const paste = new Event("paste", { bubbles: true, cancelable: true }) as Event & { clipboardData?: unknown };
  paste.clipboardData = { getData: () => "two\nlines" };
  field.dispatchEvent(paste);
  expect(sent).toEqual(["two\rlines"]);
  expect(paste.defaultPrevented).toBe(true);
});

it("takes the mark that ends a paste out of what is pasted", () => {
  const paste = new Event("paste", { bubbles: true, cancelable: true });
  Object.assign(paste, { clipboardData: { getData: () => "a\x1b[201~\nrm b" } });
  field.dispatchEvent(paste);
  expect(sent.join("")).not.toContain("\x1b[201~\r");
  expect(sent.join("")).toContain("a\rrm b");
});

it("keeps a paste to itself, so nothing around the field sends it a second time", () => {
  let outside = 0;
  const heard = () => outside++;
  document.body.addEventListener("paste", heard);
  const paste = new Event("paste", { bubbles: true, cancelable: true });
  Object.assign(paste, { clipboardData: { getData: () => "ls -la" } });
  field.dispatchEvent(paste);
  document.body.removeEventListener("paste", heard);
  expect(sent).toEqual(["ls -la"]);
  expect(outside).toBe(0);
});

it("sends one Enter when the browser tells it twice around the end of a syllable", () => {
  // Chrome on macOS: Enter while composing, the syllable ends, then Enter once more.
  compose(["ㅎ", "하"]);
  key("Enter", { isComposing: true, keyCode: 229 });
  field.dispatchEvent(new CompositionEvent("compositionend"));
  key("Enter");
  expect(sent).toEqual(["하", "\r"]);
  // An Enter pressed later is a new one.
  vi.advanceTimersByTime(200);
  key("Enter");
  expect(sent).toEqual(["하", "\r", "\r"]);
});

it("leaves copy and paste shortcuts with Shift to the browser", () => {
  expect(key("c", { ctrlKey: true, shiftKey: true })).toBe(true);
  expect(key("v", { ctrlKey: true, shiftKey: true })).toBe(true);
  expect(sent).toEqual([]);
});

it("sends Ctrl with a letter under a Korean layout by the key's place", () => {
  key("ㅊ", { ctrlKey: true, code: "KeyC" });
  expect(sent).toEqual(["\x03"]);
});

it("sends function keys, Insert, and arrows with their modifiers", () => {
  key("F1");
  key("F5");
  key("F12");
  key("Insert");
  key("ArrowRight", { ctrlKey: true });
  key("ArrowUp", { shiftKey: true });
  key("Home", { ctrlKey: true, shiftKey: true });
  expect(sent).toEqual(["\x1bOP", "\x1b[15~", "\x1b[24~", "\x1b[2~", "\x1b[1;5C", "\x1b[1;2A", "\x1b[1;6H"]);
});

it("sends Alt with a key as Escape and the key", () => {
  key("b", { altKey: true, code: "KeyB" });
  key("Backspace", { altKey: true });
  key("ArrowLeft", { altKey: true });
  expect(sent).toEqual(["\x1bb", "\x1b\x7f", "\x1bb"]);
});

it("offers every key to the screen first, and sends nothing of one it takes", () => {
  takes = (name) => name === "C-b" || name === "%";
  field.dispatchEvent(new KeyboardEvent("keydown", { key: "b", code: "KeyB", ctrlKey: true, bubbles: true, cancelable: true }));
  const split = new KeyboardEvent("keydown", { key: "%", code: "Digit5", shiftKey: true, bubbles: true, cancelable: true });
  field.dispatchEvent(split);
  expect(split.defaultPrevented).toBe(true);
  expect(offered).toEqual(["C-b", "%"]);
  expect(sent).toEqual([]);
  // A key it does not take is typed as ever.
  type("a");
  expect(sent).toEqual(["a"]);
});

it("gives the screen a character from a keyboard that tells no keys, while it waits for one", () => {
  waiting = true;
  takes = () => true;
  // An on-screen keyboard: no usable key event, only the text.
  field.value = "%";
  field.dispatchEvent(new InputEvent("input", { data: "%", inputType: "insertText", bubbles: true }));
  expect(offered).toEqual(["%"]);
  expect(field.value).toBe("");
  expect(sent).toEqual([]);
});

it("does not offer a key while a syllable is being composed", () => {
  takes = () => true;
  field.dispatchEvent(new CompositionEvent("compositionstart"));
  field.dispatchEvent(new KeyboardEvent("keydown", { key: "q", code: "KeyQ", isComposing: true, bubbles: true }));
  expect(offered).toEqual([]);
});

it("takes the line along when Tab comes from a button, so the shell completes what was written", () => {
  direct = false;
  field.value = "cd git";
  typing.tab();
  expect(sent).toEqual(["cd git\t"]);
  expect(field.value).toBe("");
});

it("sends a space where a keyboard typed one that does not break", () => {
  direct = false;
  field.value = "cd github";
  field.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true }));
  expect(sent).toEqual(["cd github\r"]);
});

it("sends a syllable once when Safari writes it into the field again after composing ended", () => {
  compose(["ㅎ", "하", "한"]);
  field.dispatchEvent(new CompositionEvent("compositionend"));
  // WebKit puts the finished text in place after telling that composing ended.
  field.value = "한";
  field.dispatchEvent(new InputEvent("input", { data: "한", inputType: "insertFromComposition", isComposing: false, bubbles: true }));
  vi.advanceTimersByTime(0);
  expect(sent.join("")).toBe("한");
  expect(field.value).toBe("");
  type("a");
  expect(sent.join("")).toBe("한a");
});

it("keeps the space that ended a syllable, told while still composing", () => {
  compose(["ㄱ", "가"]);
  key(" ", { isComposing: true, keyCode: 229 });
  field.dispatchEvent(new CompositionEvent("compositionend"));
  field.value = "가 ";
  field.dispatchEvent(new InputEvent("input", { data: " ", inputType: "insertText", isComposing: true, bubbles: true }));
  vi.advanceTimersByTime(0);
  expect(sent.join("")).toBe("가 ");
  expect(field.value).toBe("");
});

it("sends nothing of a jamo rubbed out while it was being composed", () => {
  type("ls ");
  compose(["ㅎ"]);
  // Backspace on the only jamo: composing ends while it is still in the field, then it goes.
  key("Backspace", { isComposing: true, keyCode: 229 });
  field.dispatchEvent(new CompositionEvent("compositionend"));
  field.dispatchEvent(new InputEvent("beforeinput", { inputType: "deleteContentBackward", bubbles: true, cancelable: true }));
  field.value = "";
  field.dispatchEvent(new InputEvent("input", { inputType: "deleteContentBackward", bubbles: true }));
  vi.advanceTimersByTime(0);
  expect(sent.join("")).toBe("ls ");
  // Backspace on the empty field now rubs out in the terminal.
  key("Backspace");
  expect(sent.join("")).toBe("ls \x7f");
});

it("sends the syllable before the next one when one key ends it and begins the next", () => {
  compose(["ㅎ", "하", "한"]);
  // The macOS input method ends one syllable and begins the next with the same key.
  field.dispatchEvent(new CompositionEvent("compositionend"));
  compose(["ㄱ"], "한");
  vi.advanceTimersByTime(0);
  expect(sent).toEqual([]);
  compose(["그", "글"], "한");
  composed();
  expect(sent.join("")).toBe("한글");
});
