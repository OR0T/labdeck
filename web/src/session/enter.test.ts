import { describe, expect, it } from "vitest";
import { enterSends } from "./enter";

describe("enterSends", () => {
  it("is a new line on a narrow screen", () => {
    expect(enterSends(false, { inner: 844, visible: 844, scale: 1 })).toBe(false);
  });
  it("sends on a wide screen with a hardware keyboard", () => {
    expect(enterSends(true, { inner: 820, visible: 820, scale: 1 })).toBe(true);
    // An iPad with a hardware keyboard still shows a thin shortcut bar.
    expect(enterSends(true, { inner: 820, visible: 765, scale: 1 })).toBe(true);
  });
  it("is a new line on a wide screen while the on-screen keyboard is up", () => {
    // iPadOS keeps the page height and shrinks the visible part by the keyboard.
    expect(enterSends(true, { inner: 820, visible: 420, scale: 1 })).toBe(false);
  });
  it("does not mistake pinch zoom for a keyboard", () => {
    expect(enterSends(true, { inner: 820, visible: 410, scale: 2 })).toBe(true);
  });
  it("sends on a wide screen when the browser reports no visible area", () => {
    expect(enterSends(true, null)).toBe(true);
  });
});
