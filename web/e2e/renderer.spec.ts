// Which renderer draws the terminal, and what happens when it has to change.
import type { Page } from "@playwright/test";
import { expect, test, type Lab } from "./fixtures";

type View = { rows: string[]; fontSize: number; selection: string; cursor: string; atlasClears: number };
const view = (page: Page) => page.locator(".term-host").first().evaluate((host) => (host as HTMLElement & { labdeckView(): View }).labdeckView());
const renderer = (page: Page) => page.locator(".term-host").first();

async function open(lab: Lab, page: Page) {
  await page.goto(`${lab.url}/s/main`);
  await expect(page.getByTestId("terminal")).toHaveAttribute("data-cols", /\d+/);
}

/**
 * Makes WebGL2 here look as a browser with the GPU `name` sees it: headless Chromium draws on
 * SwiftShader, which says so. `name` null takes the GPU's name away, as some browsers do.
 */
async function gpu(page: Page, name: string | null) {
  await page.addInitScript((name) => {
    const real = HTMLCanvasElement.prototype.getContext;
    HTMLCanvasElement.prototype.getContext = function (this: HTMLCanvasElement, type: string, attributes?: object) {
      const given = type === "webgl2" && attributes ? { ...attributes, failIfMajorPerformanceCaveat: false } : attributes;
      const gl = (real as (type: string, attributes?: object) => RenderingContext | null).call(this, type, given);
      if (gl && type === "webgl2") {
        const context = gl as WebGL2RenderingContext;
        const extension = context.getExtension.bind(context);
        const parameter = context.getParameter.bind(context);
        context.getExtension = ((which: string) => (which === "WEBGL_debug_renderer_info" && name === null ? null : extension(which))) as typeof context.getExtension;
        context.getParameter = ((which: number) => (which === 0x9246 && name !== null ? name : parameter(which))) as typeof context.getParameter;
      }
      return gl;
    } as typeof real;
  }, name);
}

test("left to itself, the terminal draws with WebGL on a GPU and with the DOM otherwise", async ({ lab, signedIn: page }) => {
  // Seven browsers one after another, drawing on the processor.
  test.slow();
  // SwiftShader, as headless Chromium has it: WebGL on the processor, slower than the DOM.
  await open(lab, page);
  await expect(renderer(page)).toHaveAttribute("data-renderer", "dom");
  for (const [name, drawn] of [
    ["ANGLE (NVIDIA, NVIDIA GeForce RTX 2080 Ti (0x00001E07) Direct3D11)", "webgl"],
    ["Apple GPU", "webgl"],
    ["Microsoft Basic Render Driver", "dom"],
    ["llvmpipe (LLVM 15.0.7, 256 bits)", "dom"],
    ["WebKit WebGL", "dom"],
    [null, "dom"],
  ] as const) {
    const context = await page.context().browser()!.newContext({ viewport: page.viewportSize()! });
    const other = await context.newPage();
    await lab.signIn(other);
    await gpu(other, name);
    await open(lab, other);
    await expect(renderer(other), String(name)).toHaveAttribute("data-renderer", drawn);
    await context.close();
  }
});

test("the renderer can be chosen in the browser's storage, with or without quotes", async ({ lab, signedIn: page }) => {
  await gpu(page, "Apple GPU");
  for (const [stored, drawn] of [
    ["dom", "dom"],
    ['"dom"', "dom"],
    ["webgl", "webgl"],
    ['"webgl"', "webgl"],
    ["auto", "webgl"],
  ]) {
    await page.evaluate((stored) => localStorage.setItem("labdeck.terminal-renderer", stored), stored);
    await open(lab, page);
    await expect(renderer(page), stored).toHaveAttribute("data-renderer", drawn);
  }
});

test("a terminal whose GPU context is lost goes on drawing with the DOM", async ({ lab, signedIn: page }) => {
  await page.addInitScript(() => localStorage.setItem("labdeck.terminal-renderer", "webgl"));
  await open(lab, page);
  await expect(renderer(page)).toHaveAttribute("data-renderer", "webgl");
  // As a browser short of memory takes it back.
  await page.locator(".xterm-screen canvas").evaluateAll((canvases) => {
    for (const canvas of canvases) (canvas as HTMLCanvasElement).getContext("webgl2")?.getExtension("WEBGL_lose_context")?.loseContext();
  });
  await expect(renderer(page)).toHaveAttribute("data-renderer", "dom", { timeout: 8000 });
  lab.tmux("send-keys", "-t", "main:0.0", "echo AFTER-LOSS-$((1+1))", "Enter");
  await expect.poll(async () => (await view(page)).rows.join("\n")).toContain("AFTER-LOSS-2");
  await expect(page.locator(".xterm-rows")).toContainText("AFTER-LOSS-2");
});

test("glyphs drawn before the terminal's font came are drawn again once it is there", async ({ lab, signedIn: page }) => {
  await page.addInitScript(() => localStorage.setItem("labdeck.terminal-renderer", "webgl"));
  // The bold face comes late, after the terminal has opened and drawn.
  let delayed = 0;
  await page.route(/jetbrains-mono-latin-700-normal[^/]*\.woff2/, async (route) => {
    delayed++;
    await new Promise((done) => setTimeout(done, 3000));
    await route.continue();
  });
  await open(lab, page);
  await expect(renderer(page)).toHaveAttribute("data-renderer", "webgl");
  const before = (await view(page)).atlasClears;
  expect(await page.evaluate(() => document.fonts.check('bold 14px "JetBrains Mono"'))).toBe(false);
  lab.tmux("send-keys", "-t", "main:0.0", "printf '\\033[1mBold ABC\\033[0m Regular ABC\\n'", "Enter");
  await expect.poll(async () => (await view(page)).atlasClears, { timeout: 10_000 }).toBeGreaterThan(before);
  await expect.poll(() => page.evaluate(() => document.fonts.check('bold 14px "JetBrains Mono"'))).toBe(true);
  expect(delayed).toBeGreaterThan(0);

  // Another family the page loads (as a PDF brings its own) leaves the terminal's glyphs alone.
  const cleared = (await view(page)).atlasClears;
  await page.evaluate(async () => {
    const url = performance.getEntriesByType("resource").map((entry) => entry.name).find((name) => name.includes("jetbrains-mono-latin-400"))!;
    const face = new FontFace("Somewhere Else", `url(${url})`);
    document.fonts.add(face);
    await face.load();
    await document.fonts.ready;
    await new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)));
  });
  expect((await view(page)).atlasClears).toBe(cleared);
});
