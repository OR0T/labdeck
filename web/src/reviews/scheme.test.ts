import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { expect, it } from "vitest";

// The script the relay puts first in a tool's page.
const source = readFileSync(resolve(__dirname, "../../public/scheme.js"), "utf8");

/** A frame named `name` whose browser answers every question for the colour scheme with light,
 *  as Safari does in a frame on a dark Mac, with the script run in it. */
function framed(name: string) {
  const frame = document.createElement("iframe");
  document.body.append(frame);
  const inner = frame.contentWindow as Window & typeof globalThis;
  inner.name = name;
  inner.matchMedia = ((media: string) => ({ media, matches: false, addEventListener() {}, removeEventListener() {} })) as never;
  new Function("window", "EventTarget", "Event", source)(inner, inner.EventTarget, inner.Event);
  return inner;
}

const told = (inner: Window, dark: boolean, source: Window) =>
  inner.dispatchEvent(new MessageEvent("message", { data: { type: "labdeck-scheme", dark }, source }));

it("answers a page in labdeck's frame with labdeck's scheme, and tells it when that changes", () => {
  const inner = framed("labdeck-dark");
  const asked = inner.matchMedia("(prefers-color-scheme: dark)");
  expect(asked.matches).toBe(true);
  expect(inner.matchMedia("( prefers-color-scheme : light )").matches).toBe(false);
  const seen: boolean[] = [];
  asked.addEventListener("change", (event) => seen.push((event as MediaQueryListEvent).matches));
  told(inner, false, inner.parent);
  expect(asked.matches).toBe(false);
  expect(seen).toEqual([false]);
  // Told by anything but the page around it, it does not change.
  told(inner, true, inner);
  expect(asked.matches).toBe(false);
  // Every other question goes to the browser.
  expect(inner.matchMedia("(min-width: 600px)").media).toBe("(min-width: 600px)");
});

it("leaves a page outside labdeck's frame to the browser", () => {
  const inner = framed("");
  expect(inner.matchMedia("(prefers-color-scheme: dark)").matches).toBe(false);
  told(inner, true, inner.parent);
  expect(inner.matchMedia("(prefers-color-scheme: dark)").matches).toBe(false);
});
