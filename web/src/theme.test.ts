import { describe, expect, it } from "vitest";
import { shown, shownTerminal } from "./theme";

describe("shown", () => {
  it("follows the device unless a theme is chosen", () => {
    expect(shown("system", false)).toBe("light");
    expect(shown("system", true)).toBe("dark");
    expect(shown("light", true)).toBe("light");
    expect(shown("dark", false)).toBe("dark");
  });
  it("falls back to the device for a value it does not know", () => {
    expect(shown("purple" as never, true)).toBe("dark");
  });
});

describe("shownTerminal", () => {
  it("follows the app unless the terminal has its own choice", () => {
    expect(shownTerminal("app", "light")).toBe("light");
    expect(shownTerminal("app", "dark")).toBe("dark");
    expect(shownTerminal("dark", "light")).toBe("dark");
    expect(shownTerminal("light", "dark")).toBe("light");
  });
});
