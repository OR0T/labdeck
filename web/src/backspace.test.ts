// @vitest-environment jsdom
import { beforeEach, expect, it } from "vitest";
import { keepBackspace } from "./backspace";

keepBackspace();

function press(element: Element, init: KeyboardEventInit = {}) {
  const event = new KeyboardEvent("keydown", { key: "Backspace", bubbles: true, cancelable: true, composed: true, ...init });
  element.dispatchEvent(event);
  return event.defaultPrevented;
}

beforeEach(() => {
  document.body.innerHTML = `<button></button><input id="text"><input id="box" type="checkbox"><textarea></textarea><div contenteditable="true"><b></b></div>`;
});

it("keeps Backspace outside a place to type from leaving the page", () => {
  expect(press(document.body)).toBe(true);
  expect(press(document.querySelector("button")!)).toBe(true);
  expect(press(document.querySelector("#box")!)).toBe(true);
});

it("leaves Backspace alone where text is typed, and other keys everywhere", () => {
  expect(press(document.querySelector("#text")!)).toBe(false);
  expect(press(document.querySelector("textarea")!)).toBe(false);
  expect(press(document.querySelector("b")!)).toBe(false);
  expect(press(document.body, { key: "a" })).toBe(false);
});
