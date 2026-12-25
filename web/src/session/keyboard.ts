// Which terminal the keyboard goes to. With a mouse there is a keyboard, and what is typed is
// meant for the terminal in front unless something else is being typed into. So it has the
// keyboard as soon as it is in front, and has it back when a press, a menu or a dialog took it.

export interface Taker {
  field: HTMLElement;
  /** Its window is in front, and it is the pane typed into there. */
  wanted(): boolean;
  take(): void;
  /** Told whether what is typed goes to it. */
  lead(on: boolean): void;
}

/** The one typed into last is the last. */
const takers: Taker[] = [];
let pressed = false;
let timer: ReturnType<typeof setTimeout> | undefined;

/** With a finger the keyboard on the screen would come up unasked. */
export const typesUnasked = () => matchMedia("(pointer: fine)").matches;

const inFront = (element: Element) => {
  const win = element.closest<HTMLElement>(".win");
  return !win || (win.dataset.front === "true" && !win.hidden);
};

/** Whether `active` is being typed into, or was gone to with the keyboard. */
function holds(active: Element | null): boolean {
  if (!active || active === document.body || active === document.documentElement || !inFront(active)) return false;
  const taker = takers.find((one) => one.field === active);
  if (taker) return taker.wanted();
  return active.matches("input, textarea, select, iframe") || (active as HTMLElement).isContentEditable || active.matches(":focus-visible");
}

/** A menu or a dialog hears keys that have no field of their own. The Dock's lists are always
 *  there, shown only under the pointer, and hear none. */
const asked = () => [...document.querySelectorAll('.veil, [role="menu"]:not(.dock-list), [role="dialog"]:not(.win)')].some(inFront);

/** Text marked on the page would lose its mark. */
function marking(): boolean {
  const selection = getSelection();
  const at = selection?.anchorNode;
  const element = at instanceof Element ? at : at?.parentElement;
  return selection?.type === "Range" && Boolean(element && inFront(element));
}

function settle() {
  if (!typesUnasked()) return;
  const active = document.activeElement;
  const held = holds(active);
  const own = held ? takers.find((one) => one.field === active) : undefined;
  const next = own ?? [...takers].reverse().find((one) => one.wanted());
  for (const one of takers) one.lead(one === next);
  if (held || pressed) return;
  if (next && !asked() && !marking()) next.take();
  // A terminal that is no longer in front does not hear what is typed.
  else if (takers.some((one) => one.field === active && !one.wanted())) (active as HTMLElement).blur();
}

/** Looks again who has the keyboard, once what is happening now is over. */
export function settleKeyboard() {
  clearTimeout(timer);
  timer = setTimeout(settle);
}

const press = () => {
  pressed = true;
};
const release = () => {
  pressed = false;
  settleKeyboard();
};
const focused = (event: Event) => {
  const at = takers.findIndex((one) => one.field === event.target);
  if (at >= 0) takers.push(...takers.splice(at, 1));
  settleKeyboard();
};
/** A key pressed before the look that is due comes to the right terminal all the same. */
const key = () => {
  clearTimeout(timer);
  settle();
};
const LISTENERS: [string, (event: Event) => void][] = [
  ["pointerdown", press],
  ["pointerup", release],
  ["pointercancel", release],
  ["dragend", release],
  ["click", settleKeyboard],
  ["keydown", key],
  ["keyup", settleKeyboard],
  ["focusin", focused],
  ["focusout", settleKeyboard],
];

/** A press inside a frame tells this page only that it lost the keyboard to it. */
const left = () =>
  setTimeout(() => {
    const target = document.activeElement;
    if (target?.matches("iframe")) focused({ target } as unknown as Event);
  });

/** Adds a terminal, until what this answers is called. An `asked` one has the keyboard only once
 *  it was gone to, or when nothing else wants it. */
export function addTaker(taker: Taker, asked = false): () => void {
  if (!takers.length) {
    pressed = false;
    for (const [name, listener] of LISTENERS) document.addEventListener(name, listener, true);
    window.addEventListener("focus", settleKeyboard);
    window.addEventListener("blur", left);
  }
  if (asked) takers.unshift(taker);
  else takers.push(taker);
  settleKeyboard();
  return () => {
    takers.splice(takers.indexOf(taker), 1);
    settleKeyboard();
    if (takers.length) return;
    for (const [name, listener] of LISTENERS) document.removeEventListener(name, listener, true);
    window.removeEventListener("focus", settleKeyboard);
    window.removeEventListener("blur", left);
  };
}
