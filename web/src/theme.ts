// The colours of the app and of the terminal, chosen per device.

import type { ITheme } from "@xterm/xterm";
import { readPref, writePref } from "./prefs";

export type Theme = "system" | "light" | "dark" | "warm";
export type TerminalTheme = "app" | "light" | "dark" | "warm";
export type Shown = "light" | "dark" | "warm";
/** labdeck's own look, or one that looks like the Mac's own tools. */
export type Design = "labdeck" | "raw";

export const THEME_CHANGED = "labdeck-theme";

export function shown(theme: Theme, deviceDark: boolean): Shown {
  if (theme === "light" || theme === "dark" || theme === "warm") return theme;
  return deviceDark ? "dark" : "light";
}

export function shownTerminal(terminal: TerminalTheme, app: Shown): Shown {
  return terminal === "light" || terminal === "dark" || terminal === "warm" ? terminal : app;
}

export function shownDesign(design: Design): Design {
  return design === "raw" ? "raw" : "labdeck";
}

export const theme = () => readPref<Theme>("theme", "system");
export const terminalTheme = () => readPref<TerminalTheme>("terminal-theme", "app");
export const design = () => shownDesign(readPref<Design>("design", "labdeck"));

const device = () => (typeof matchMedia === "function" ? matchMedia("(prefers-color-scheme: dark)") : null);

/** Puts the chosen themes on the page; the style sheets and open terminals follow. */
export function applyTheme() {
  const app = shown(theme(), device()?.matches ?? false);
  const root = document.documentElement;
  root.dataset.theme = app;
  root.dataset.term = shownTerminal(terminalTheme(), app);
  root.dataset.design = design();
  // The browser's own bars (and the home-screen app's status bar) take the page's colour.
  const bg = getComputedStyle(root).getPropertyValue("--bg").trim();
  if (bg) document.querySelector('meta[name="theme-color"]')?.setAttribute("content", bg);
  window.dispatchEvent(new Event(THEME_CHANGED));
}

export function chooseTheme(key: "theme" | "terminal-theme" | "design", value: string) {
  writePref(key, value);
  applyTheme();
}

/** Applies the themes now and whenever the device switches between light and dark. */
export function followDevice() {
  applyTheme();
  device()?.addEventListener("change", applyTheme);
}

// The 16 colours programs print with. The dark ones are xterm's own; on a light
// background those are too pale to read, so the light theme brings its own.
const LIGHT_COLOURS: ITheme = {
  black: "#24292f",
  red: "#cf222e",
  green: "#116329",
  yellow: "#7d4e00",
  blue: "#0969da",
  magenta: "#8250df",
  cyan: "#1b7c83",
  white: "#6e7781",
  brightBlack: "#57606a",
  brightRed: "#a40e26",
  brightGreen: "#1a7f37",
  brightYellow: "#633c01",
  brightBlue: "#218bff",
  brightMagenta: "#a475f9",
  brightCyan: "#3192aa",
  brightWhite: "#8c959f",
  selectionBackground: "#b6d7ff",
};

// Close to iTerm's default dark colours; its blue is lifted, since the original cannot be
// read on black.
const RAW_COLOURS: ITheme = {
  black: "#000000",
  red: "#c91b00",
  green: "#00c200",
  yellow: "#c7c400",
  blue: "#2f6fed",
  magenta: "#ca30c7",
  cyan: "#00c5c7",
  white: "#c7c7c7",
  brightBlack: "#686868",
  brightRed: "#ff6e67",
  brightGreen: "#5ffa68",
  brightYellow: "#fffc67",
  brightBlue: "#6871ff",
  brightMagenta: "#ff77ff",
  brightCyan: "#60fdff",
  brightWhite: "#ffffff",
};

/** The terminal's colours as the page shows them right now. */
export function terminalColours(): ITheme {
  const root = document.documentElement;
  const style = getComputedStyle(root);
  const foreground = style.getPropertyValue("--term-fg").trim();
  return {
    ...(root.dataset.term !== "dark" ? LIGHT_COLOURS : root.dataset.design === "raw" ? RAW_COLOURS : {}),
    background: style.getPropertyValue("--term-bg").trim(),
    foreground,
    cursor: foreground,
  };
}

/** The terminal's face as the page shows it right now. */
export const terminalFont = () => getComputedStyle(document.documentElement).getPropertyValue("--font-term").trim();
