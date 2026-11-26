import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { prefixKeys, tmuxKey, type PrefixKeys } from "./prefix";

const press = (key: string, code = "", mods: { ctrl?: boolean; alt?: boolean; shift?: boolean } = {}) =>
  tmuxKey({ key, code, ctrlKey: Boolean(mods.ctrl), altKey: Boolean(mods.alt), shiftKey: Boolean(mods.shift) });

it("names a key the way tmux does", () => {
  expect(press("b", "KeyB", { ctrl: true })).toBe("C-b");
  expect(press("%", "Digit5", { shift: true })).toBe("%");
  expect(press('"', "Quote", { shift: true })).toBe('"');
  expect(press("q", "KeyQ")).toBe("q");
  expect(press("D", "KeyD", { shift: true })).toBe("D");
  expect(press("ArrowUp", "ArrowUp")).toBe("Up");
  expect(press("ArrowLeft", "ArrowLeft", { ctrl: true })).toBe("C-Left");
  expect(press("ArrowDown", "ArrowDown", { alt: true })).toBe("M-Down");
  expect(press("ArrowDown", "ArrowDown", { shift: true })).toBe("S-Down");
  expect(press(" ", "Space")).toBe("Space");
  expect(press("PageUp", "PageUp")).toBe("PPage");
  expect(press("Backspace", "Backspace")).toBe("BSpace");
  expect(press("Delete", "Delete")).toBe("DC");
  expect(press("F5", "F5")).toBe("F5");
  expect(press("Escape", "Escape")).toBe("Escape");
  expect(press("Enter", "Enter")).toBe("Enter");
});

it("names the key printed on the keyboard, whatever the layout types", () => {
  // A Korean layout: Ctrl+ㅠ is Ctrl+b, and ㅂ after the prefix is q.
  expect(press("ㅠ", "KeyB", { ctrl: true })).toBe("C-b");
  expect(press("ㅂ", "KeyQ")).toBe("q");
  expect(press("ㅃ", "KeyQ", { shift: true })).toBe("Q");
  // Option on a Mac types a character of its own.
  expect(press("¡", "Digit1", { alt: true })).toBe("M-1");
  expect(press("å", "KeyA", { alt: true })).toBe("M-a");
});

it("has no name for a modifier pressed alone", () => {
  expect(press("Control", "ControlLeft", { ctrl: true })).toBeNull();
  expect(press("Shift", "ShiftLeft", { shift: true })).toBeNull();
  expect(press("Unidentified", "")).toBeNull();
});

let pressed: string[];
let armed: boolean[];
let keys: PrefixKeys;
beforeEach(() => {
  vi.useFakeTimers();
  pressed = [];
  armed = [];
  keys = prefixKeys({ keys: () => ["C-b", "C-a"], press: (name) => pressed.push(name), onArmed: (on) => armed.push(on) });
});
afterEach(() => vi.useRealTimers());

it("takes the key after a prefix, and nothing else", () => {
  expect(keys.key("q")).toBe(false);
  expect(keys.key("C-a")).toBe(true);
  expect(keys.armed()).toBe(true);
  expect(keys.key("%")).toBe(true);
  expect(pressed).toEqual(["%"]);
  expect(keys.armed()).toBe(false);
  expect(keys.key("%")).toBe(false);
  expect(armed).toEqual([true, false]);
});

it("waits for the key as long as it takes, and Escape calls it off", () => {
  keys.key("C-b");
  vi.advanceTimersByTime(60_000);
  expect(keys.armed()).toBe(true);
  expect(keys.key("Escape")).toBe(true);
  expect(pressed).toEqual([]);
  expect(keys.armed()).toBe(false);
});

it("sends the prefix itself when it is pressed twice", () => {
  keys.key("C-b");
  expect(keys.key("C-b")).toBe(true);
  expect(pressed).toEqual(["C-b"]);
});

it("is armed by a button as well", () => {
  keys.arm();
  expect(keys.key("c")).toBe(true);
  expect(pressed).toEqual(["c"]);
  keys.arm();
  keys.arm();
  expect(keys.armed()).toBe(false);
});

it("lets a repeatable key be pressed again for a moment without the prefix", () => {
  keys.key("C-b");
  keys.key("C-Up");
  keys.repeat("C-Up");
  expect(keys.armed()).toBe(true);
  vi.advanceTimersByTime(500);
  expect(keys.key("C-Up")).toBe(true);
  keys.repeat("C-Up");
  // Another key that repeated before goes too; a key that never did is typed as usual.
  keys.repeat("C-Down");
  expect(keys.key("C-Down")).toBe(true);
  keys.repeat("C-Down");
  expect(keys.key("x")).toBe(false);
  expect(keys.armed()).toBe(false);
  expect(pressed).toEqual(["C-Up", "C-Up", "C-Down"]);

  keys.key("C-b");
  keys.key("C-Up");
  keys.repeat("C-Up");
  vi.advanceTimersByTime(700);
  expect(keys.armed()).toBe(false);
  expect(keys.key("C-Up")).toBe(false);
});
