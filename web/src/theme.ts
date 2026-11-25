// The colours of the app and of the terminal, chosen per device.

import type { ITheme } from "@xterm/xterm";
import { readPref, writePref } from "./prefs";

export type Theme = "system" | "light" | "dark";
export type TerminalTheme = "app" | "light" | "dark";
export type Shown = "light" | "dark";

export const THEME_CHANGED = "labdeck-theme";

export function shown(theme: Theme, deviceDark: boolean): Shown {
  if (theme === "light" || theme === "dark") return theme;
  return deviceDark ? "dark" : "light";
}

export function shownTerminal(terminal: TerminalTheme, app: Shown): Shown {
  return terminal === "light" || terminal === "dark" ? terminal : app;
}

export const theme = () => readPref<Theme>("theme", "system");
export const terminalTheme = () => readPref<TerminalTheme>("terminal-theme", "app");

const device = () => (typeof matchMedia === "function" ? matchMedia("(prefers-color-scheme: dark)") : null);

/** Puts the chosen themes on the page; the style sheets and open terminals follow. */
export function applyTheme() {
  const app = shown(theme(), device()?.matches ?? false);
  const root = document.documentElement;
  root.dataset.theme = app;
  root.dataset.term = shownTerminal(terminalTheme(), app);
  window.dispatchEvent(new Event(THEME_CHANGED));
}

export function chooseTheme(key: "theme" | "terminal-theme", value: string) {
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

/** The terminal's colours as the page shows them right now. */
export function terminalColours(): ITheme {
  const root = document.documentElement;
  const style = getComputedStyle(root);
  const foreground = style.getPropertyValue("--term-fg").trim();
  return {
    ...(root.dataset.term === "light" ? LIGHT_COLOURS : {}),
    background: style.getPropertyValue("--term-bg").trim(),
    foreground,
    cursor: foreground,
  };
}
