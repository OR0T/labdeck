// The colours of the app and of the terminal, chosen per device.

import type { ITheme } from "@xterm/xterm";
import { readPref, writePref } from "./prefs";

/** The themes there are, in the order the settings list them. */
export const THEMES = ["light", "dark", "night", "warm", "owl", "owl-light"] as const;
export type Shown = (typeof THEMES)[number];
export type Theme = "system" | Shown;
export type TerminalTheme = "app" | Shown;
/** labdeck's own look, or one that looks like the Mac's own tools. */
export type Design = "labdeck" | "raw";

export const THEME_CHANGED = "labdeck-theme";

const known = (value: string): value is Shown => (THEMES as readonly string[]).includes(value);

export function shown(theme: Theme, deviceDark: boolean): Shown {
  if (known(theme)) return theme;
  return deviceDark ? "dark" : "light";
}

export function shownTerminal(terminal: TerminalTheme, app: Shown): Shown {
  return known(terminal) ? terminal : app;
}

/** Whether a shown theme is dark, for embedded pages that know only light and dark. */
export function isDarkTheme(value: string | undefined): boolean {
  return value === "dark" || value === "night" || value === "owl";
}

export function shownDesign(design: Design): Design {
  return design === "raw" ? "raw" : "labdeck";
}

export const theme = () => readPref<Theme>("theme", "system");
export const terminalTheme = () => readPref<TerminalTheme>("terminal-theme", "app");
export const design = () => shownDesign(readPref<Design>("design", "labdeck"));

const asks = (query: string) => (typeof matchMedia === "function" ? matchMedia(query) : null);
const device = () => asks("(prefers-color-scheme: dark)");
const plain = () => asks("(prefers-reduced-transparency: reduce)");

/** Puts the chosen themes on the page; the style sheets and open terminals follow. */
export function applyTheme() {
  const app = shown(theme(), device()?.matches ?? false);
  const root = document.documentElement;
  root.dataset.theme = app;
  root.dataset.term = shownTerminal(terminalTheme(), app);
  root.dataset.design = design();
  root.toggleAttribute("data-glass", design() === "raw" && !plain()?.matches);
  // The browser's own bars (and the home-screen app's status bar) take the page's colour.
  const bg = getComputedStyle(root).getPropertyValue("--bg").trim();
  if (bg) document.querySelector('meta[name="theme-color"]')?.setAttribute("content", bg);
  window.dispatchEvent(new Event(THEME_CHANGED));
}

export function chooseTheme(key: "theme" | "terminal-theme" | "design", value: string) {
  writePref(key, value);
  applyTheme();
}

/** Applies the themes now and whenever the device switches between light and dark, or asks for less transparency. */
export function followDevice() {
  applyTheme();
  device()?.addEventListener("change", applyTheme);
  plain()?.addEventListener("change", applyTheme);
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

// ANSI colours tuned for the navy night terminal; every colour other than black keeps
// at least 4.5:1 contrast on the navy background, with a lifted blue that stands out.
export const NIGHT_COLOURS: ITheme = {
  black: "#192440",
  red: "#ff7b82",
  green: "#68da94",
  yellow: "#f0c665",
  blue: "#6ea8ff",
  magenta: "#cf93ff",
  cyan: "#5cd6e5",
  white: "#dce4f5",
  brightBlack: "#8c9bbd",
  brightRed: "#ffa1a6",
  brightGreen: "#8febae",
  brightYellow: "#f8dc8c",
  brightBlue: "#9ec5ff",
  brightMagenta: "#e1b8ff",
  brightCyan: "#8ce8f2",
  brightWhite: "#f5f8ff",
  selectionBackground: "#2e4578",
};

// The owl pair comes from Night Owl and Light Owl by Sarah Drasner (MIT License,
// github.com/sdras/night-owl-vscode-theme). Colours too pale to read on their ground are
// moved in lightness alone, until every one but black has a contrast of 4.5:1. The light one
// stands on a slightly warm ground, and its greys are warm too.
export const OWL_COLOURS: ITheme = {
  black: "#1d3b53",
  red: "#ef5350",
  green: "#22da6e",
  yellow: "#c5e478",
  blue: "#82aaff",
  magenta: "#c792ea",
  cyan: "#21c7a8",
  white: "#d6deeb",
  brightBlack: "#7f9bb3",
  brightRed: "#ff8a87",
  brightGreen: "#6ee7a0",
  brightYellow: "#ffeb95",
  brightBlue: "#a9c5ff",
  brightMagenta: "#dcb8f5",
  brightCyan: "#7fdbca",
  brightWhite: "#ffffff",
  selectionBackground: "#1d4a70",
};

export const OWL_LIGHT_COLOURS: ITheme = {
  black: "#403f53",
  red: "#d62624",
  green: "#077e5c",
  yellow: "#886a01",
  blue: "#2174b0",
  magenta: "#cb2c79",
  cyan: "#207c74",
  white: "#6e6a64",
  brightBlack: "#5f5b56",
  brightRed: "#ba211f",
  brightGreen: "#066d50",
  brightYellow: "#765c01",
  brightBlue: "#1c6396",
  brightMagenta: "#b02669",
  brightCyan: "#1c6b65",
  brightWhite: "#403f53",
  selectionBackground: "#d9dfe6",
};

/** A colour of a style sheet, #rgb or #rrggbb, with nothing of it left but its hue. */
export const clear = (colour: string) => (/^#[0-9a-f]{3}$/i.test(colour) ? colour.replace(/[0-9a-f]/gi, "$&$&") : colour) + "00";

/** The terminal's colours as the page shows them right now. */
export function terminalColours(): ITheme {
  const root = document.documentElement;
  const style = getComputedStyle(root);
  const foreground = style.getPropertyValue("--term-fg").trim();
  const palettes: Record<Shown, ITheme> = {
    light: LIGHT_COLOURS,
    dark: root.dataset.design === "raw" ? RAW_COLOURS : {},
    night: NIGHT_COLOURS,
    warm: LIGHT_COLOURS,
    owl: OWL_COLOURS,
    "owl-light": OWL_LIGHT_COLOURS,
  };
  const palette = palettes[root.dataset.term as Shown] ?? LIGHT_COLOURS;
  const ground = style.getPropertyValue("--term-bg").trim();
  // On glass the terminal's own ground is left out, and what lies under it paints a thinner one
  // (glass.css). The colour itself stays, for the contrast of the text is reckoned from it.
  const background = root.hasAttribute("data-glass") ? clear(ground) : ground;
  return {
    ...palette,
    background,
    // The edge of the scrollbar's strip, white if nothing is said.
    overviewRulerBorder: background,
    foreground,
    cursor: foreground,
  };
}

/** The terminal's face as the page shows it right now. */
export const terminalFont = () => getComputedStyle(document.documentElement).getPropertyValue("--font-term").trim();
