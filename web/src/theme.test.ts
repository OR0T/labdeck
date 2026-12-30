import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { afterEach, describe, expect, it, vi } from "vitest";
import { applyTheme, isDarkTheme, NIGHT_COLOURS, OWL_COLOURS, OWL_LIGHT_COLOURS, shown, shownDesign, shownTerminal, terminalColours } from "./theme";

const tokensCss = readFileSync(resolve(__dirname, "tokens.css"), "utf8");

function readBlock(css: string, selector: string): Record<string, string> {
  const escaped = selector.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  const match = new RegExp(`${escaped}\\s*\\{([^}]*)\\}`).exec(css);
  if (!match) return {};
  const vars: Record<string, string> = {};
  for (const [, name, value] of match[1].matchAll(/(--[\w-]+)\s*:\s*([^;]+);/g)) {
    vars[name] = value.trim();
  }
  return vars;
}

function luminance(hex: string): number {
  const clean = hex.replace(/^#/, "");
  const channels = [0, 2, 4].map((i) => {
    const v = parseInt(clean.slice(i, i + 2), 16) / 255;
    return v <= 0.03928 ? v / 12.92 : Math.pow((v + 0.055) / 1.055, 2.4);
  });
  return 0.2126 * channels[0] + 0.7152 * channels[1] + 0.0722 * channels[2];
}

function contrast(a: string, b: string): number {
  const [hi, lo] = [luminance(a), luminance(b)].sort((x, y) => y - x);
  return (hi + 0.05) / (lo + 0.05);
}

describe("shown", () => {
  it("follows the device unless a theme is chosen", () => {
    expect(shown("system", false)).toBe("light");
    expect(shown("system", true)).toBe("dark");
    expect(shown("light", true)).toBe("light");
    expect(shown("dark", false)).toBe("dark");
  });
  it("has a warm theme that is chosen, never followed", () => {
    expect(shown("warm", true)).toBe("warm");
    expect(shown("warm", false)).toBe("warm");
  });
  it("has a night theme that is chosen, never followed by system", () => {
    expect(shown("night", true)).toBe("night");
    expect(shown("night", false)).toBe("night");
    expect(shown("system", true)).toBe("dark");
  });
  it("has an owl pair that is chosen, never followed", () => {
    for (const owl of ["owl", "owl-light"] as const) {
      expect(shown(owl, true)).toBe(owl);
      expect(shown(owl, false)).toBe(owl);
      expect(shownTerminal(owl, "light")).toBe(owl);
      expect(shownTerminal("app", owl)).toBe(owl);
    }
    expect(isDarkTheme("owl")).toBe(true);
    expect(isDarkTheme("owl-light")).toBe(false);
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
    expect(shownTerminal("app", "warm")).toBe("warm");
    expect(shownTerminal("warm", "dark")).toBe("warm");
    expect(shownTerminal("app", "night")).toBe("night");
    expect(shownTerminal("night", "light")).toBe("night");
    expect(shownTerminal("night", "dark")).toBe("night");
    expect(shownTerminal("dark", "night")).toBe("dark");
    expect(shownTerminal("light", "night")).toBe("light");
  });
});

describe("shownDesign", () => {
  it("is labdeck's own unless the raw one is chosen", () => {
    expect(shownDesign("raw")).toBe("raw");
    expect(shownDesign("labdeck")).toBe("labdeck");
    expect(shownDesign("glass" as never)).toBe("labdeck");
  });
});

describe("glass", () => {
  afterEach(() => {
    vi.unstubAllGlobals();
    localStorage.clear();
  });
  const worn = (design: string, less: boolean) => {
    vi.stubGlobal("matchMedia", (query: string) => ({ matches: less && query.includes("transparency") }));
    localStorage.setItem("labdeck.design", JSON.stringify(design));
    applyTheme();
    return document.documentElement.hasAttribute("data-glass");
  };
  it("comes with the Mac's own look, unless the device asks for less transparency", () => {
    expect(worn("raw", false)).toBe(true);
    expect(worn("raw", true)).toBe(false);
    expect(worn("labdeck", false)).toBe(false);
  });
});

describe("isDarkTheme", () => {
  it("treats dark and night as dark schemes for embedded pages", () => {
    expect(isDarkTheme("dark")).toBe(true);
    expect(isDarkTheme("night")).toBe(true);
    expect(isDarkTheme("light")).toBe(false);
    expect(isDarkTheme("warm")).toBe(false);
    expect(isDarkTheme(undefined)).toBe(false);
  });
});

describe("terminalColours", () => {
  it("returns the navy ANSI palette when the terminal theme is night", () => {
    const root = document.documentElement;
    root.dataset.term = "night";
    root.dataset.design = "labdeck";
    root.style.setProperty("--term-bg", "#101930");
    root.style.setProperty("--term-fg", "#e8edf9");
    const colours = terminalColours();
    expect(colours.blue).toBe(NIGHT_COLOURS.blue);
    expect(colours.red).toBe(NIGHT_COLOURS.red);
    expect(colours.background).toBe("#101930");
    expect(colours.foreground).toBe("#e8edf9");
    expect(colours.cursor).toBe("#e8edf9");
  });
});

describe("night contrast", () => {
  const night = readBlock(tokensCss, ':root[data-theme="night"]');
  const nightTerm = readBlock(tokensCss, ':root[data-term="night"]');
  const rawNight = readBlock(tokensCss, ':root[data-design="raw"][data-theme="night"]');
  const rawNightTerm = readBlock(tokensCss, ':root[data-design="raw"][data-term="night"]');

  it("keeps ink, muted, and accent readable on bg and surface (>= 4.5:1)", () => {
    for (const [label, block] of [
      ["night", night],
      ["raw night", rawNight],
    ] as const) {
      expect(block["--bg"], `${label} --bg`).toMatch(/^#[0-9a-f]{6}$/i);
      expect(block["--surface"], `${label} --surface`).toMatch(/^#[0-9a-f]{6}$/i);
      for (const fg of ["--ink", "--muted", "--accent"] as const) {
        for (const bg of ["--bg", "--surface"] as const) {
          expect(contrast(block[fg], block[bg]), `${label} ${fg} on ${bg}`).toBeGreaterThanOrEqual(4.5);
        }
      }
      expect(contrast(block["--on-accent"], block["--accent"]), `${label} --on-accent on --accent`).toBeGreaterThanOrEqual(4.5);
    }
    expect(contrast(night["--good-ink"], night["--good-bg"]), "night --good-ink on --good-bg").toBeGreaterThanOrEqual(4.5);
    expect(contrast(night["--accent"], night["--good-bg"]), "night --accent on --good-bg").toBeGreaterThanOrEqual(4.5);
    expect(contrast(night["--bad-ink"], night["--bad-bg"]), "night --bad-ink on --bad-bg").toBeGreaterThanOrEqual(4.5);
    expect(contrast(night["--danger"], night["--bad-bg"]), "night --danger on --bad-bg").toBeGreaterThanOrEqual(4.5);
    expect(contrast(night["--danger"], night["--line"]), "night --danger on --line").toBeGreaterThanOrEqual(4.5);
    expect(contrast(night["--waiting"], night["--warn-bg"]), "night --waiting on --warn-bg").toBeGreaterThanOrEqual(4.5);
  });

  it("keeps all ANSI colours other than black readable on the night terminal background (>= 4.5:1)", () => {
    const ansiKeys = [
      "red",
      "green",
      "yellow",
      "blue",
      "magenta",
      "cyan",
      "white",
      "brightBlack",
      "brightRed",
      "brightGreen",
      "brightYellow",
      "brightBlue",
      "brightMagenta",
      "brightCyan",
      "brightWhite",
    ] as const;

    for (const [label, termBlock] of [
      ["night", nightTerm],
      ["raw night", rawNightTerm],
    ] as const) {
      const bg = termBlock["--term-bg"];
      expect(bg, `${label} --term-bg`).toMatch(/^#[0-9a-f]{6}$/i);
      expect(contrast(termBlock["--term-fg"], bg), `${label} --term-fg on --term-bg`).toBeGreaterThanOrEqual(4.5);
      for (const key of ansiKeys) {
        const colour = NIGHT_COLOURS[key];
        expect(colour, `NIGHT_COLOURS.${key}`).toMatch(/^#[0-9a-f]{6}$/i);
        expect(contrast(colour!, bg), `${label} ANSI ${key} on --term-bg`).toBeGreaterThanOrEqual(4.5);
      }
    }
  });
});

describe("owl contrast", () => {
  for (const [name, palette] of [
    ["owl", OWL_COLOURS],
    ["owl-light", OWL_LIGHT_COLOURS],
  ] as const) {
    it(`keeps words readable in ${name} (>= 4.5:1)`, () => {
      const app = readBlock(tokensCss, `:root[data-theme="${name}"]`);
      const term = readBlock(tokensCss, `:root[data-term="${name}"]`);
      const pairs: [string, string][] = [
        ...["--ink", "--muted", "--accent", "--waiting", "--danger"].flatMap((ink) => [[app[ink], app["--bg"]], [app[ink], app["--surface"]]] as [string, string][]),
        [app["--on-accent"], app["--accent"]],
        [app["--good-ink"], app["--good-bg"]],
        [app["--accent"], app["--good-bg"]],
        [app["--bad-ink"], app["--bad-bg"]],
        [app["--danger"], app["--bad-bg"]],
        [app["--waiting"], app["--warn-bg"]],
        [term["--term-fg"], term["--term-bg"]],
        [term["--term-muted"], term["--term-bg"]],
      ];
      for (const [key, colour] of Object.entries(palette)) if (key !== "black" && key !== "selectionBackground") pairs.push([colour as string, term["--term-bg"]]);
      pairs.push([term["--term-fg"], palette.selectionBackground!]);
      for (const [ink, ground] of pairs) expect(contrast(ink, ground), `${ink} on ${ground}`).toBeGreaterThanOrEqual(4.5);
    });
  }
});
