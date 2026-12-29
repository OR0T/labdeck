// Text on a coloured ground (a program's selection, a grey line, reversed colours) can be read in
// every theme, whichever renderer draws it.
import type { Page } from "@playwright/test";
import { expect, test } from "./fixtures";

type View = { rows: string[] };

/** The highest contrast between the ground of the row holding `word` and anything drawn on it. */
async function contrastOf(page: Page, word: string): Promise<number> {
  const host = page.locator(".term-host").first();
  const { rows } = await host.evaluate((host) => (host as HTMLElement & { labdeckView(): View }).labdeckView());
  const y = rows.findIndex((row) => row.startsWith(word));
  if (y < 0) return 0;
  const screen = (await page.locator(".xterm-screen").first().boundingBox())!;
  const height = screen.height / rows.length;
  // The word is eight letters wide; the edges of its cells are left out.
  const width = (screen.width / Number(await page.getByTestId("terminal").getAttribute("data-cols"))) * 8;
  const clip = { x: screen.x + 2, y: screen.y + y * height + 2, width: width - 4, height: height - 4 };
  const shot = (await page.screenshot({ clip })).toString("base64");
  return page.evaluate(async (shot) => {
    const img = new Image();
    img.src = `data:image/png;base64,${shot}`;
    await img.decode();
    const canvas = document.createElement("canvas");
    [canvas.width, canvas.height] = [img.width, img.height];
    const context = canvas.getContext("2d")!;
    context.drawImage(img, 0, 0);
    const { data } = context.getImageData(0, 0, img.width, img.height);
    const seen = new Map<string, number>();
    for (let i = 0; i < data.length; i += 4) {
      const key = `${data[i]},${data[i + 1]},${data[i + 2]}`;
      seen.set(key, (seen.get(key) ?? 0) + 1);
    }
    const light = (key: string) => {
      const [r, g, b] = key.split(",").map((v) => (Number(v) / 255 <= 0.03928 ? Number(v) / 255 / 12.92 : ((Number(v) / 255 + 0.055) / 1.055) ** 2.4));
      return 0.2126 * r + 0.7152 * g + 0.0722 * b;
    };
    const ground = light([...seen].sort((a, b) => b[1] - a[1])[0][0]);
    return Math.max(...[...seen.keys()].map((key) => (Math.max(light(key), ground) + 0.05) / (Math.min(light(key), ground) + 0.05)));
  }, shot);
}

// WebGL sizes its canvas by the device's own pixels, which an emulated scale leaves out.
test.use({ deviceScaleFactor: 1 });

const GROUNDS: [word: string, sgr: string][] = [
  ["SELECTED", "30;43"], // tmux's own selection and menu
  ["FOUNDONE", "30;46"], // tmux's search match
  ["GREYLINE", "48;5;254"], // a light program's ground under the terminal's own text colour
  ["BLUELINE", "48;2;180;213;255"],
  ["DARKLINE", "48;2;55;55;55"],
  ["REVERSED", "7"],
];

for (const renderer of ["dom", "webgl"] as const)
  for (const theme of ["light", "dark", "night", "warm", "owl", "owl-light"] as const)
    test(`${renderer}: text on a coloured ground can be read in the ${theme} theme`, async ({ lab, signedIn: page }) => {
      await page.addInitScript(
        ([renderer, theme]) => {
          localStorage.setItem("labdeck.terminal-renderer", JSON.stringify(renderer));
          localStorage.setItem("labdeck.terminal-theme", JSON.stringify(theme));
        },
        [renderer, theme],
      );
      await page.goto(`${lab.url}/s/main`);
      await expect(page.locator("html")).toHaveAttribute("data-term", theme);
      await expect(page.locator(".term-host").first()).toHaveAttribute("data-renderer", renderer);
      const lines = GROUNDS.map(([word, sgr]) => `\\033[${sgr}m${word}\\033[0m\\n`).join("");
      lab.tmux("send-keys", "-t", "main:0.0", `clear; printf '${lines}'; sleep 60`, "Enter");
      for (const [word] of GROUNDS)
        // Reversed text is as clear as the terminal's own; the others are made readable.
        await expect.poll(() => contrastOf(page, word), { message: word }).toBeGreaterThanOrEqual(word === "REVERSED" ? 9 : 4.4);
    });

for (const renderer of ["dom", "webgl"] as const)
  test(`${renderer}: reversed text stays clear when the theme changes under it`, async ({ lab, signedIn: page }) => {
    await page.addInitScript((renderer) => localStorage.setItem("labdeck.terminal-renderer", JSON.stringify(renderer)), renderer);
    await page.emulateMedia({ colorScheme: "light" });
    await page.goto(`${lab.url}/s/main`);
    await expect(page.locator(".term-host").first()).toHaveAttribute("data-renderer", renderer);
    lab.tmux("send-keys", "-t", "main:0.0", "clear; printf '\\033[7mREVERSED\\033[0m\\n'; sleep 60", "Enter");
    await expect.poll(() => contrastOf(page, "REVERSED")).toBeGreaterThanOrEqual(9);
    await page.emulateMedia({ colorScheme: "dark" });
    await expect(page.locator("html")).toHaveAttribute("data-term", "dark");
    await page.waitForTimeout(300);
    expect(await contrastOf(page, "REVERSED")).toBeGreaterThanOrEqual(9);
  });
