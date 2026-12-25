import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { gzipSync } from "node:zlib";
import type { Locator, Page } from "@playwright/test";
import { expect, test, type Lab } from "./fixtures";
import { pptx, xlsx } from "./office-files";

/** One GDSII record. */
function record(kind: number, data: Buffer = Buffer.alloc(0)) {
  const head = Buffer.alloc(4);
  head.writeUInt16BE(data.length + 4);
  head[2] = kind;
  return Buffer.concat([head, data]);
}
const shorts = (...v: number[]) => Buffer.from(v.flatMap((n) => [(n >> 8) & 255, n & 255]));
const ints = (...v: number[]) => {
  const out = Buffer.alloc(v.length * 4);
  v.forEach((n, i) => out.writeInt32BE(n, i * 4));
  return out;
};
const name = (text: string) => Buffer.from(text.length % 2 ? `${text}\0` : text);
// 0.001 and 1e-9 as GDSII's 8-byte reals.
const UNITS = Buffer.from("3e4189374bc6a7f03944b82fa09b5a54", "hex");
const rect = (layer: number, x0: number, y0: number, x1: number, y1: number) =>
  Buffer.concat([record(0x08), record(0x0d, shorts(layer)), record(0x0e, shorts(0)), record(0x10, ints(x0, y0, x1, y0, x1, y1, x0, y1, x0, y0)), record(0x11)]);
const cell = (cellName: string, ...body: Buffer[]) =>
  Buffer.concat([record(0x05, shorts(...Array<number>(12).fill(0))), record(0x06, name(cellName)), ...body, record(0x07)]);
const place = (cellName: string, x: number, y: number) =>
  Buffer.concat([record(0x0a), record(0x12, name(cellName)), record(0x10, ints(x, y)), record(0x11)]);

/** A top cell of four inverters and a wire over them. */
const layout = Buffer.concat([
  record(0x00, shorts(600)),
  record(0x01, shorts(...Array<number>(12).fill(0))),
  record(0x02, name("LIB")),
  record(0x03, UNITS),
  cell("INV", rect(1, 0, 0, 400, 600), rect(2, 100, 100, 300, 500)),
  cell("TOP", ...[0, 500, 1000, 1500].map((x) => place("INV", x, 0)), rect(3, 0, 250, 1900, 350)),
  record(0x04),
]);

function tree(lab: Lab): string {
  const root = join(lab.dir, "work");
  mkdirSync(root, { recursive: true });
  writeFileSync(join(root, "chip.gds"), layout);
  writeFileSync(join(root, "chip.lyp"), "<layer-properties><properties><name>metal one</name><source>3/0@1</source></properties></layer-properties>");
  writeFileSync(join(root, "chip.gds.gz"), gzipSync(layout));
  writeFileSync(join(root, "broken.gds"), layout.subarray(0, 60));
  writeFileSync(join(root, "mask.oas"), "%SEMI-OASIS\r\n");
  return root;
}

const view = (lab: Lab, path: string) => `${lab.url}/files/view?path=${encodeURIComponent(path)}`;
const drawn = (page: Page) => expect(page.locator(".gds")).not.toHaveAttribute("data-drawn", "0");

async function panel(page: Page, which: "셀" | "레이어"): Promise<Locator> {
  const button = page.getByRole("toolbar").getByRole("button", { name: which, exact: true });
  if ((await button.getAttribute("aria-pressed")) !== "true") await button.click();
  return page.locator(".gds-panel, .gds-sheet");
}

async function closeSheet(page: Page) {
  const close = page.locator(".gds-sheet").getByRole("button", { name: "닫기" });
  if (await close.count()) await close.click();
}

test("a layout opens from its row, with its layers, cells and measurements", async ({ lab, signedIn: page }, testInfo) => {
  const root = tree(lab);
  await page.goto(`${lab.url}/files?path=${encodeURIComponent(root)}`);
  const row = page.getByTestId("file-row").filter({ hasText: /^chip\.gds(?!\.gz)/ });
  if (testInfo.project.name === "phone") await row.click();
  else await row.dblclick();
  await expect(page).toHaveURL(/files\/view/);
  await drawn(page);

  const stage = page.locator(".gds-stage");
  const whole = await stage.screenshot();
  const layers = await panel(page, "레이어");
  await expect(layers.getByRole("button", { name: /^metal one · 3\/0$/ })).toHaveAttribute("aria-pressed", "true");
  await layers.getByRole("button", { name: "metal one · 3/0만 보기" }).click();
  await expect(layers.getByRole("button", { name: "1/0", exact: true })).toHaveAttribute("aria-pressed", "false");
  await closeSheet(page);
  await expect.poll(async () => (await stage.screenshot()).equals(whole)).toBe(false);
  await (await panel(page, "레이어")).getByRole("button", { name: "모두 켜기" }).click();
  await closeSheet(page);

  const cells = await panel(page, "셀");
  await expect(cells.getByRole("button", { name: /TOP/ })).toContainText("1.9 µm × 600 nm");
  await expect(cells.getByRole("button", { name: /INV/ })).toHaveCount(0);
  await cells.getByRole("button", { name: "전체", exact: true }).click();
  await cells.getByRole("button", { name: /INV/ }).click();
  await expect(page.locator(".gds-cell")).toHaveText("INV");
  await closeSheet(page);
  await (await panel(page, "셀")).getByRole("button", { name: /TOP/ }).click();
  await closeSheet(page);
  await page.getByRole("combobox", { name: "계층" }).selectOption("0");

  // A ruler from corner to corner of the first inverter snaps to them.
  await page.getByRole("combobox", { name: "계층" }).selectOption({ label: "모두" });
  await page.getByRole("button", { name: "맞춤" }).click();
  await page.getByRole("button", { name: "자", exact: true }).click();
  const box = (await stage.boundingBox())!;
  const scale = 0.95 * Math.min(box.width / 1900, box.height / 600);
  const at = (x: number, y: number) => [box.x + box.width / 2 + (x - 950) * scale, box.y + box.height / 2 - (y - 300) * scale] as const;
  await page.mouse.move(...at(0, 0));
  await page.mouse.down();
  await page.mouse.move(...at(400, 0), { steps: 5 });
  await page.mouse.up();
  await expect(page.getByRole("button", { name: "자 지우기" })).toBeVisible();

  await page.getByRole("button", { name: "영역 확대" }).click();
  const before = await stage.screenshot();
  await page.mouse.move(box.x + box.width * 0.4, box.y + box.height * 0.4);
  await page.mouse.down();
  await page.mouse.move(box.x + box.width * 0.6, box.y + box.height * 0.6, { steps: 5 });
  await page.mouse.up();
  await expect.poll(async () => (await stage.screenshot()).equals(before)).toBe(false);
  await expect(page.locator(".gds-readout")).toContainText("µm");

  if (testInfo.project.name !== "desktop") {
    for (const button of await page.getByRole("toolbar").getByRole("button").all()) {
      expect((await button.boundingBox())!.height).toBeGreaterThanOrEqual(44);
    }
  }
});

test("gzipped layouts open, and what cannot be shown says why", async ({ lab, signedIn: page }) => {
  const root = tree(lab);
  await page.goto(view(lab, join(root, "chip.gds.gz")));
  await drawn(page);
  await page.goto(view(lab, join(root, "broken.gds")));
  await expect(page.getByRole("alert")).toContainText("GDSII 파일로 읽을 수 없습니다");
  await page.goto(view(lab, join(root, "mask.oas")));
  await expect(page.getByText("OASIS 파일은 아직")).toBeVisible();
});

test("a layout in the quick look", async ({ lab, signedIn: page }, testInfo) => {
  test.skip(testInfo.project.name === "phone", "there is no Space key on a phone");
  const root = tree(lab);
  await page.goto(`${lab.url}/files?path=${encodeURIComponent(root)}`);
  await page.getByTestId("file-row").filter({ hasText: /^chip\.gds(?!\.gz)/ }).click();
  await page.keyboard.press("Space");
  await drawn(page);
  const box = (await page.locator(".gds-stage").boundingBox())!;
  expect(box.width).toBeGreaterThan(200);
  expect(box.height).toBeGreaterThan(150);
});

// A tablet takes the graphics context away from a page in the background and gives it back later.
test("the picture comes back after the graphics context is lost", async ({ lab, signedIn: page }) => {
  const root = tree(lab);
  await page.goto(view(lab, join(root, "chip.gds")));
  await drawn(page);
  const stage = page.locator(".gds-stage");
  const shot = async () => stage.screenshot();
  await page.waitForTimeout(500);
  const whole = await shot();
  await page.locator(".gds-stage canvas").first().evaluate(async (canvas: HTMLCanvasElement) => {
    const lose = canvas.getContext("webgl2")!.getExtension("WEBGL_lose_context")!;
    lose.loseContext();
    await new Promise((done) => setTimeout(done, 200));
    lose.restoreContext();
  });
  await expect.poll(async () => (await shot()).equals(whole)).toBe(true);
});

test("the wheel and two fingers zoom about the point they are on", async ({ lab, signedIn: page }) => {
  const root = tree(lab);
  await page.goto(view(lab, join(root, "chip.gds")));
  await drawn(page);
  const box = (await page.locator(".gds-stage").boundingBox())!;
  const centre = { x: Math.round(box.x + box.width * 0.4), y: Math.round(box.y + box.height * 0.5) };
  const away = { x: centre.x + 60, y: centre.y };
  const read = async (p: { x: number; y: number }) => {
    await page.mouse.move(p.x + 1, p.y);
    await page.mouse.move(p.x, p.y);
    const [x, y] = (await page.locator(".gds-readout").textContent())!.match(/-?\d+\.\d+/g)!.map(Number);
    return { x, y };
  };
  /** How far apart, in µm, the two points are on the layout. */
  const span = async () => (await read(away)).x - (await read(centre)).x;

  const [under, wide] = [await read(centre), await span()];
  await page.mouse.move(centre.x, centre.y);
  await page.mouse.wheel(0, -200);
  await expect.poll(span).toBeLessThan(wide * 0.9);
  expect((await read(centre)).x).toBeCloseTo(under.x, 2);

  const before = await span();
  const touch = await page.context().newCDPSession(page);
  const fingers = (type: "touchStart" | "touchMove" | "touchEnd", gap: number) =>
    touch.send("Input.dispatchTouchEvent", {
      type,
      touchPoints: type === "touchEnd" ? [] : [{ x: centre.x - gap, y: centre.y, id: 1 }, { x: centre.x + gap, y: centre.y, id: 2 }],
    });
  await fingers("touchStart", 30);
  for (const gap of [40, 50, 60]) await fingers("touchMove", gap);
  await fingers("touchEnd", 0);
  await expect.poll(span).toBeLessThan(before * 0.6);
  expect((await read(centre)).x).toBeCloseTo(under.x, 2);
});

test("arrows in the quick look stay with what has the focus", async ({ lab, signedIn: page }, testInfo) => {
  test.skip(testInfo.project.name === "phone", "there is no Space key on a phone");
  const root = join(lab.dir, "arrows");
  mkdirSync(root, { recursive: true });
  writeFileSync(join(root, "a.gds"), layout);
  writeFileSync(join(root, "b.pptx"), pptx());
  writeFileSync(join(root, "c.json"), JSON.stringify({ a: 1, b: [2, 3] }));
  writeFileSync(join(root, "d.xlsx"), xlsx(50));
  await page.goto(`${lab.url}/files?path=${encodeURIComponent(root)}`);
  await page.getByTestId("file-row").filter({ hasText: "a.gds" }).click();
  await page.keyboard.press("Space");
  const dialog = page.getByRole("dialog");
  const counter = dialog.locator(".ql-counter");
  const next = dialog.getByRole("button", { name: "다음 항목" });
  await drawn(page);
  for (const stays of [dialog.locator(".gds-over"), dialog.getByRole("combobox", { name: "계층" })]) {
    await stays.focus();
    await page.keyboard.press("ArrowRight");
    await page.keyboard.press("ArrowDown");
    await expect(counter).toHaveText("1 / 4");
  }
  await next.click();
  await dialog.getByRole("button", { name: "슬라이드 1", exact: true }).click();
  await page.keyboard.press("ArrowDown");
  await expect(dialog.locator(".slides-stage")).toContainText("Flow and results");
  await expect(counter).toHaveText("2 / 4");
  await next.click();
  await dialog.getByRole("tree").focus();
  await page.keyboard.press("ArrowDown");
  await expect(counter).toHaveText("3 / 4");
  await next.click();
  await dialog.getByRole("grid").focus();
  await page.keyboard.press("ArrowDown");
  await expect(counter).toHaveText("4 / 4");
  // On the window's own buttons they still step from file to file.
  await next.focus();
  await page.keyboard.press("ArrowLeft");
  await expect(counter).toHaveText("3 / 4");
});

// A browser keeps only so many graphics contexts, and drops the oldest: that may be a terminal's.
test("layouts opened one after another leave one graphics context, and the terminal its own", async ({ lab, signedIn: page }, testInfo) => {
  test.skip(testInfo.project.name === "phone", "there is no Space key on a phone");
  test.setTimeout(90_000);
  const root = join(lab.home, "many");
  mkdirSync(root, { recursive: true });
  for (let n = 0; n < 20; n++) writeFileSync(join(root, `chip${String(n).padStart(2, "0")}.gds`), layout);
  await page.addInitScript(() => {
    localStorage.setItem("labdeck.terminal-renderer", "webgl");
    const made = new Map<WebGL2RenderingContext, HTMLCanvasElement>();
    Object.assign(window, { made });
    const real = HTMLCanvasElement.prototype.getContext as (this: HTMLCanvasElement, type: string, attributes?: object) => RenderingContext | null;
    HTMLCanvasElement.prototype.getContext = function (this: HTMLCanvasElement, type: string, attributes?: object) {
      const context = real.call(this, type, attributes);
      if (context && type === "webgl2") made.set(context as WebGL2RenderingContext, this);
      return context;
    } as typeof HTMLCanvasElement.prototype.getContext;
  });
  /** The contexts not given back: the terminal's, and the rest. */
  const live = () =>
    page.evaluate(() => {
      const made = (window as unknown as { made: Map<WebGL2RenderingContext, HTMLCanvasElement> }).made;
      const alive = [...made].filter(([context]) => !context.isContextLost());
      const terminal = alive.filter(([, canvas]) => canvas.closest(".xterm")).length;
      return { terminal, others: alive.length - terminal };
    });
  await page.goto(`${lab.url}/api/desk`);
  await page.evaluate(() => localStorage.setItem("labdeck.layout", '"desktop"'));
  await page.goto(`${lab.url}/s/main`);
  await expect(page.locator(".term-host").first()).toHaveAttribute("data-renderer", "webgl");
  const own = (await live()).terminal;
  expect(own).toBeGreaterThan(0);
  // Side by side: a terminal wholly under another window gives its context back by design.
  await page.keyboard.press("Control+Alt+ArrowLeft");

  const desk = page.locator(".desk");
  if ((await desk.getAttribute("data-dock-out")) !== "true") await page.getByRole("banner", { name: "메뉴 막대" }).getByRole("button", { name: "labdeck" }).click();
  await page.getByRole("navigation", { name: "Dock" }).getByRole("button", { name: "파일", exact: true }).click();
  const files = page.getByRole("dialog", { name: "파일" });
  await expect(files).toBeVisible();
  await page.keyboard.press("Control+Alt+ArrowRight");
  await files.getByTestId("file-row").filter({ hasText: "many" }).dblclick();
  await files.getByTestId("file-row").filter({ hasText: "chip00.gds" }).click();
  await page.keyboard.press("Space");
  const look = page.getByRole("dialog", { name: /chip\d+\.gds/ });
  for (let n = 0; n < 20; n++) {
    await expect(look.locator(".ql-counter")).toHaveText(`${n + 1} / 20`);
    await drawn(page);
    if (n < 19) await look.getByRole("button", { name: "다음 항목" }).click();
  }
  // Longer than the wait after which an unseen terminal lets go.
  await page.waitForTimeout(6000);
  expect(await live()).toEqual({ terminal: own, others: 1 });
  await page.keyboard.press("Escape");
  await expect.poll(live).toEqual({ terminal: own, others: 0 });
  await expect(page.locator(".term-host").first()).toHaveAttribute("data-renderer", "webgl");
  // Wholly under the files window it lets go, and seen again it has its context back.
  await page.keyboard.press("Control+Alt+KeyF");
  await expect.poll(async () => (await live()).terminal, { timeout: 10_000 }).toBe(0);
  await page.getByRole("button", { name: "검색", exact: true }).click();
  await page.keyboard.type("main");
  await page.keyboard.press("Enter");
  await expect.poll(live).toEqual({ terminal: own, others: 0 });
  await expect(page.locator(".term-host").first()).toHaveAttribute("data-renderer", "webgl");
});
