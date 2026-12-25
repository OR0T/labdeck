import { createServer, type Server } from "node:http";
import type { AddressInfo } from "node:net";
import { inflateSync } from "node:zlib";
import type { Locator, Page } from "@playwright/test";
import { expect, keyHeader, test, type Lab } from "./fixtures";

// Desktop overview and spaces tests run on wide screens (tablet Chromium + desktop WebKit).
test.skip(({ viewport }) => (viewport?.width ?? 0) < 900, "wide screens only");

const bar = (page: Page) => page.getByRole("banner", { name: "메뉴 막대" });
const dock = (page: Page) => page.getByRole("navigation", { name: "Dock" });
const win = (page: Page, title: string | RegExp) => page.getByRole("dialog", { name: title });
const menuSpaces = (page: Page) => bar(page).getByRole("group", { name: "데스크톱" });
const strip = (page: Page) => page.locator(".spaces-strip");

/** Starts a local HTTP server returning an HTML page (and tracks how many times `/` was fetched). */
async function startMockTool(html: string, paperMeta?: Record<string, unknown>): Promise<{ server: Server; port: number; hits: () => number }> {
  let count = 0;
  const server = createServer((req, res) => {
    if (paperMeta && req.url === "/paper") {
      res.setHeader("content-type", "application/json");
      res.end(JSON.stringify(paperMeta));
      return;
    }
    if (req.url === "/" || req.url?.startsWith("/?")) count++;
    res.setHeader("content-type", "text/html; charset=utf-8");
    res.end(html);
  });
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
  return { server, port: (server.address() as AddressInfo).port, hits: () => count };
}

/** Minimal 8-bit PNG decoder (RGB/RGBA) to verify real rendered pixels in Chromium and WebKit screenshots. */
function decodePng(buf: Buffer): { width: number; height: number; rgba: Uint8Array } {
  let offset = 8;
  let width = 0;
  let height = 0;
  let colorType = 6;
  const idat: Buffer[] = [];
  while (offset < buf.length) {
    const length = buf.readUInt32BE(offset);
    const type = buf.subarray(offset + 4, offset + 8).toString("ascii");
    const data = buf.subarray(offset + 8, offset + 8 + length);
    if (type === "IHDR") {
      width = data.readUInt32BE(0);
      height = data.readUInt32BE(4);
      colorType = data[9];
    } else if (type === "IDAT") {
      idat.push(data);
    }
    offset += 12 + length;
  }
  const bpp = colorType === 6 ? 4 : 3;
  const raw = inflateSync(Buffer.concat(idat));
  const stride = width * bpp;
  const out = new Uint8Array(width * height * 4);
  const prev = new Uint8Array(stride);
  const curr = new Uint8Array(stride);
  const paeth = (a: number, b: number, c: number) => {
    const p = a + b - c;
    const pa = Math.abs(p - a);
    const pb = Math.abs(p - b);
    const pc = Math.abs(p - c);
    return pa <= pb && pa <= pc ? a : pb <= pc ? b : c;
  };
  let pos = 0;
  for (let y = 0; y < height; y++) {
    const filter = raw[pos++];
    for (let x = 0; x < stride; x++) {
      const byte = raw[pos++];
      const a = x >= bpp ? curr[x - bpp] : 0;
      const b = prev[x];
      const c = x >= bpp ? prev[x - bpp] : 0;
      curr[x] = (byte + (filter === 0 ? 0 : filter === 1 ? a : filter === 2 ? b : filter === 3 ? (a + b) >> 1 : paeth(a, b, c))) & 0xff;
    }
    for (let x = 0; x < width; x++) {
      const dst = (y * width + x) * 4;
      const src = x * bpp;
      out[dst] = curr[src];
      out[dst + 1] = curr[src + 1];
      out[dst + 2] = curr[src + 2];
      out[dst + 3] = bpp === 4 ? curr[src + 3] : 255;
    }
    prev.set(curr);
  }
  return { width, height, rgba: out };
}

/** Counts pixels in a CSS bounding box matching a color predicate. */
function countMatchingPixels(
  png: { width: number; height: number; rgba: Uint8Array },
  box: { x: number; y: number; width: number; height: number },
  dpr: number,
  match: (r: number, g: number, b: number) => boolean,
): number {
  const x0 = Math.max(0, Math.floor(box.x * dpr));
  const y0 = Math.max(0, Math.floor(box.y * dpr));
  const x1 = Math.min(png.width, Math.ceil((box.x + box.width) * dpr));
  const y1 = Math.min(png.height, Math.ceil((box.y + box.height) * dpr));
  let hits = 0;
  for (let y = y0; y < y1; y += 2) {
    for (let x = x0; x < x1; x += 2) {
      const idx = (y * png.width + x) * 4;
      if (match(png.rgba[idx], png.rgba[idx + 1], png.rgba[idx + 2])) hits++;
    }
  }
  return hits;
}

/** Keeps the Dock out by clicking the brand button in the menu bar. */
async function dockOut(page: Page) {
  const d = page.locator(".desk");
  if ((await d.getAttribute("data-dock-out")) !== "true") await bar(page).getByRole("button", { name: "labdeck" }).click();
  await expect(d).toHaveAttribute("data-dock-out", "true");
  await expect.poll(() => dock(page).evaluate((el) => el.getAnimations().length)).toBe(0);
}

/** Opens the desktop layout on `lab.oneSite` (which relays review tools through subdomains). */
async function openDesktopOneSite(lab: Lab, page: Page, path = "/sessions") {
  await lab.signInOneSite(page);
  await page.goto(`${lab.oneSite}/api/desk`);
  await page.evaluate(() => localStorage.setItem("labdeck.layout", '"desktop"'));
  await page.goto(`${lab.oneSite}${path}`);
  await expect(dock(page)).toBeVisible();
}

async function openOverview(page: Page) {
  await bar(page).getByRole("button", { name: "모든 창" }).click();
  await expect(page.locator(".desk-area")).toHaveAttribute("data-overview", "true");
  await expect(strip(page)).toBeVisible();
  await expect(page.locator(".desk-area")).toHaveAttribute("data-moving", "false");
}

async function closeOverview(page: Page) {
  await bar(page).getByRole("button", { name: "모든 창" }).click();
  await expect(page.locator(".desk-area")).not.toHaveAttribute("data-overview", "true");
  await expect(strip(page)).toHaveCount(0);
}

/** Opens a review tool via quick search (`Ctrl+Alt+K`). */
async function openReviewBySearch(page: Page, query: string, optionPattern: RegExp) {
  await page.keyboard.press("Control+Alt+KeyK");
  const search = page.getByRole("dialog", { name: "검색" });
  await search.getByRole("combobox").fill(query);
  await search.getByRole("option", { name: optionPattern }).first().click();
}

/** Drag a locator horizontally by `dx` using mouse events. */
async function dragHorizontally(page: Page, target: Locator, dx: number, release = true) {
  const b = (await target.boundingBox())!;
  const [x, y] = [b.x + b.width / 2, b.y + b.height / 2];
  await page.mouse.move(x, y);
  await page.mouse.down();
  await page.mouse.move(x + dx / 2, y, { steps: 6 });
  await page.mouse.move(x + dx, y, { steps: 6 });
  if (release) await page.mouse.up();
}

test("overview cards and spread windows render real cross-origin iframe contents without reloading, losing scroll, typing, or terminal size", async ({ lab, signedIn: _setup, page }) => {
  // Distinctive bright RGB banners so pixel verification works cleanly in both Chromium and WebKit.
  const htmlPage = await startMockTool(`<!doctype html><html><body style="margin:0;background:#dc3048;color:#fff;font-family:sans-serif">
    <div style="height:260px;background:#dc3048;padding:20px"><h1>PAGES REPORT</h1><input id="note" type="text" value="" style="font-size:24px;width:300px" /></div>
    <div style="height:4000px;background:#dc3048">Tall scrollable HTML report</div>
  </body></html>`);
  const texPage = await startMockTool(
    `<!doctype html><html><body style="margin:0;background:#18b080;color:#fff;font-family:sans-serif">
      <div style="height:260px;background:#18b080;padding:20px"><h1>TEX MANUSCRIPT</h1></div>
      <div style="height:3000px;background:#18b080">TeX preview body</div>
    </body></html>`,
    { main_file: "main.tex", watch_dir: "/work/paper-tex", compiling: false, comments: { open: 0, resolved: 0, archived: 0, stale: 0 } },
  );
  try {
    lab.review(101, "html-mcp", htmlPage.port);
    lab.review(102, "tex-mcp", texPage.port);
    await openDesktopOneSite(lab, page, "/");

    // Desktop 0: PAGES (html-mcp cross-origin iframe)
    await menuSpaces(page).getByRole("button", { name: "데스크톱 1" }).dblclick();
    await page.getByRole("dialog", { name: "데스크톱 이름 바꾸기" }).getByLabel("이름").fill("PAGES");
    await page.getByRole("dialog", { name: "데스크톱 이름 바꾸기" }).getByRole("button", { name: "저장" }).click();
    await openReviewBySearch(page, "html", /html-mcp · HTML/);
    const pagesFrame = () => page.frames().find((f) => f.url().startsWith(`http://p${htmlPage.port}-`) && new URL(f.url()).pathname === "/");
    await expect.poll(() => pagesFrame()?.evaluate(() => document.readyState)).toBe("complete");

    // Scroll the cross-origin iframe and type into its input!
    await pagesFrame()!.evaluate(() => {
      const input = document.getElementById("note") as HTMLInputElement;
      input.value = "keep-my-typing";
      window.scrollTo(0, 620);
    });
    await expect.poll(() => pagesFrame()!.evaluate(() => [window.scrollY, (document.getElementById("note") as HTMLInputElement).value])).toEqual([620, "keep-my-typing"]);
    const htmlHitsBefore = htmlPage.hits();

    // Desktop 1: TEX (tex-mcp cross-origin iframe)
    await menuSpaces(page).getByRole("button", { name: "새 데스크톱" }).click();
    await menuSpaces(page).getByRole("button", { name: "데스크톱 2" }).dblclick();
    await page.getByRole("dialog", { name: "데스크톱 이름 바꾸기" }).getByLabel("이름").fill("TEX");
    await page.getByRole("dialog", { name: "데스크톱 이름 바꾸기" }).getByRole("button", { name: "저장" }).click();
    await openReviewBySearch(page, "paper-tex", /paper-tex · TeX/);
    const texFrame = () => page.frames().find((f) => f.url().startsWith(`http://p${texPage.port}-`) && new URL(f.url()).pathname === "/");
    await expect.poll(() => texFrame()?.evaluate(() => document.readyState)).toBe("complete");
    const texHitsBefore = texPage.hits();

    // Desktop 2: TERMINAL (live xterm in full-screen mode to verify terminal size never changes!)
    await menuSpaces(page).getByRole("button", { name: "새 데스크톱" }).click();
    await menuSpaces(page).getByRole("button", { name: "데스크톱 3" }).dblclick();
    await page.getByRole("dialog", { name: "데스크톱 이름 바꾸기" }).getByLabel("이름").fill("TERMINAL");
    await page.getByRole("dialog", { name: "데스크톱 이름 바꾸기" }).getByRole("button", { name: "저장" }).click();
    await page.keyboard.press("Control+Alt+KeyK");
    const search = page.getByRole("dialog", { name: "검색" });
    await search.getByRole("combobox").fill("main");
    await search.getByRole("option", { name: /main/ }).first().click();
    const termWin = win(page, "main");
    const term = termWin.getByTestId("terminal");
    await expect(term).toHaveAttribute("data-rows", /\d+/);
    await page.keyboard.press("Control+Alt+KeyF");
    await expect(termWin).toHaveAttribute("data-full", "true");
    await page.waitForTimeout(250);
    const colsBefore = await term.getAttribute("data-cols");
    const rowsBefore = await term.getAttribute("data-rows");

    // While overview is closed, draw nothing of the cards.
    await expect(strip(page)).toHaveCount(0);
    await expect(page.locator(".win[data-in-card]")).toHaveCount(0);

    // Open overview while on TERMINAL: PAGES and TEX cards must show live scaled iframes!
    await openOverview(page);
    await expect(page.locator('.win[data-in-card="0"]')).toHaveCount(1);
    await expect(page.locator('.win[data-in-card="1"]')).toHaveCount(1);

    // Cards are larger than old 160x90 when there is room, and live scaled windows align pixel-for-pixel inside their cards!
    const card0Box = (await strip(page).locator('[data-space-card="0"] .space-pick').boundingBox())!;
    const card1Box = (await strip(page).locator('[data-space-card="1"] .space-pick').boundingBox())!;
    expect(card0Box.width).toBeGreaterThan(190);
    expect(card0Box.height).toBeGreaterThan(115);
    const live0Box = (await page.locator('.win[data-in-card="0"]').boundingBox())!;
    const live1Box = (await page.locator('.win[data-in-card="1"]').boundingBox())!;
    expect(Math.abs(live0Box.x - (card0Box.x + 2))).toBeLessThan(2);
    expect(Math.abs(live0Box.y - (card0Box.y + 2))).toBeLessThan(2);
    expect(Math.abs(live1Box.x - (card1Box.x + 2))).toBeLessThan(2);
    expect(Math.abs(live1Box.y - (card1Box.y + 2))).toBeLessThan(2);

    // Pixel-verify real cross-origin iframe pixels in card 0 (crimson) and card 1 (emerald)!
    const dpr = await page.evaluate(() => window.devicePixelRatio || 1);
    const shot1 = decodePng(await page.screenshot());
    const redInCard0 = countMatchingPixels(shot1, card0Box, dpr, (r, g, b) => r > 170 && g < 90 && b < 110);
    const greenInCard1 = countMatchingPixels(shot1, card1Box, dpr, (r, g, b) => g > 130 && r < 80 && b > 80 && b < 170);
    expect(redInCard0).toBeGreaterThan(100);
    expect(greenInCard1).toBeGreaterThan(100);

    // Close overview: verify terminal size is UNCHANGED!
    await closeOverview(page);
    await page.waitForTimeout(250);
    expect(await term.getAttribute("data-cols")).toBe(colsBefore);
    expect(await term.getAttribute("data-rows")).toBe(rowsBefore);

    // Switch back to PAGES (desktop 0): verify ZERO reloads, scroll place kept, typing kept!
    await menuSpaces(page).getByRole("button", { name: /PAGES/ }).click();
    await expect(win(page, /html-mcp/)).toBeVisible();
    expect(htmlPage.hits()).toBe(htmlHitsBefore);
    expect(texPage.hits()).toBe(texHitsBefore);
    expect(await pagesFrame()!.evaluate(() => (document.getElementById("note") as HTMLInputElement).value)).toBe("keep-my-typing");
    // Open overview while on PAGES: verify the spread window BELOW shows the real crimson iframe pixels in both WebKit and Chromium!
    await openOverview(page);
    const spreadBox = (await win(page, /html-mcp/).boundingBox())!;
    const shot2 = decodePng(await page.screenshot());
    const redInSpread = countMatchingPixels(shot2, spreadBox, dpr, (r, g, b) => r > 170 && g < 90 && b < 110);
    expect(redInSpread).toBeGreaterThan(500);
    // And close overview: still zero reloads and typing/scroll intact.
    await closeOverview(page);
    expect(htmlPage.hits()).toBe(htmlHitsBefore);
    expect(await pagesFrame()!.evaluate(() => [window.scrollY, (document.getElementById("note") as HTMLInputElement).value])).toEqual([620, "keep-my-typing"]);
  } finally {
    htmlPage.server.close();
    texPage.server.close();
  }
});

test("unloaded windows on other desktops show app icon and title on their surface colour, never blank and without loading iframes", async ({ lab, signedIn: _setup, page }) => {
  const htmlPage = await startMockTool(`<!doctype html><html><body style="background:#dc3048"><h1>HTML</h1></body></html>`);
  try {
    lab.review(103, "html-mcp", htmlPage.port);
    await openDesktopOneSite(lab, page, "/");
    // Open html-mcp on desktop 0, then add desktop 1 with machine screen, wait for desk save.
    await openReviewBySearch(page, "html", /html-mcp · HTML/);
    await expect(win(page, /html-mcp/)).toBeVisible();
    await menuSpaces(page).getByRole("button", { name: "새 데스크톱" }).click();
    await dockOut(page);
    await dock(page).getByRole("button", { name: "서버", exact: true }).click();
    await expect(win(page, "서버")).toBeVisible();
    await expect.poll(async () => (await (await page.request.get(`${lab.oneSite}/api/desk`, { headers: await keyHeader(page) })).json()).desk?.spaces?.length).toBe(2);

    // Reload on desktop 1: desktop 0's html-mcp window has NOT been loaded yet!
    const hitsBeforeReload = htmlPage.hits();
    await page.reload();
    await expect(win(page, "서버")).toBeVisible();

    await openOverview(page);
    // Desktop 0's card shows the stub with app icon + title, and did NOT load the iframe!
    const stub = strip(page).locator('[data-space-card="0"] .space-win-stub');
    await expect(stub).toHaveCount(1);
    await expect(stub.locator(".app-mark svg")).toBeVisible();
    await expect(stub.locator(".space-win-stub-title")).toContainText("html-mcp");
    expect(htmlPage.hits()).toBe(hitsBeforeReload);
    // Never empty <i> placeholders.
    await expect(strip(page).locator(".space-mini > i")).toHaveCount(0);
  } finally {
    htmlPage.server.close();
  }
});

test("desktops reorder by dragging cards, menu bar names, touch hold-drag, and keyboard/menu with announcements, syncing across reloads and devices", async ({ lab, signedIn: _setup, page, browser, browserName }) => {
  await openDesktopOneSite(lab, page, "/sessions");
  // Set up 4 named desktops with distinct apps: PAGES (files), TEX (papers), SUNLIGHT (machine), TERMINAL (terminal).
  await menuSpaces(page).getByRole("button", { name: "데스크톱 1" }).dblclick();
  await page.getByRole("dialog", { name: "데스크톱 이름 바꾸기" }).getByLabel("이름").fill("TERMINAL");
  await page.getByRole("dialog", { name: "데스크톱 이름 바꾸기" }).getByRole("button", { name: "저장" }).click();

  const createNamed = async (name: string, app: string) => {
    await menuSpaces(page).getByRole("button", { name: "새 데스크톱" }).click();
    const count = await menuSpaces(page).locator(".menubar-space").count();
    await menuSpaces(page).locator(".menubar-space").nth(count - 1).dblclick();
    await page.getByRole("dialog", { name: "데스크톱 이름 바꾸기" }).getByLabel("이름").fill(name);
    await page.getByRole("dialog", { name: "데스크톱 이름 바꾸기" }).getByRole("button", { name: "저장" }).click();
    await dockOut(page);
    await dock(page).getByRole("button", { name: app, exact: true }).click();
    await expect(win(page, app)).toBeVisible();
  };
  await createNamed("PAGES", "파일");
  await createNamed("TEX", "논문");
  await createNamed("SUNLIGHT", "서버");

  const barOrder = () => menuSpaces(page).locator(".menubar-space").allTextContents();
  const cardOrder = () => strip(page).locator(".space-card:not(.space-card-add) .space-label").allTextContents();
  expect(await barOrder()).toEqual(["TERMINAL", "PAGES", "TEX", "SUNLIGHT"]);

  // 1. Open overview and drag SUNLIGHT (index 3, current) left to index 1; verify Escape cancels drag first!
  await openOverview(page);
  const card3 = strip(page).locator('[data-space-card="3"]');
  const card1 = strip(page).locator('[data-space-card="1"]');
  const b3 = (await card3.boundingBox())!;
  const b1 = (await card1.boundingBox())!;
  const dragDx = b1.x - b3.x;

  // Mid-drag: verify sibling card 2 shifted aside to make room, then press Escape to cancel drag (overview stays open!).
  await dragHorizontally(page, card3, dragDx, false);
  await expect(card3).toHaveAttribute("data-dragging", "true");
  const shiftedTransform = await strip(page).locator('[data-space-card="2"]').evaluate((el) => getComputedStyle(el).transform);
  expect(shiftedTransform).not.toBe("none");
  await page.keyboard.press("Escape");
  await page.mouse.up();
  await expect(page.locator(".desk-area")).toHaveAttribute("data-overview", "true");
  await expect.poll(() => strip(page).locator(".space-card").evaluateAll((els) => els.reduce((n, el) => n + el.getAnimations().length, 0))).toBe(0);
  expect(await cardOrder()).toEqual(["TERMINAL", "PAGES", "TEX", "SUNLIGHT"]);

  // Now drag SUNLIGHT (3) to index 1 and release!
  await dragHorizontally(page, card3, dragDx, true);
  expect(await cardOrder()).toEqual(["TERMINAL", "SUNLIGHT", "PAGES", "TEX"]);
  expect(await barOrder()).toEqual(["TERMINAL", "SUNLIGHT", "PAGES", "TEX"]);
  // Current desktop stays SUNLIGHT (now at index 1).
  await expect(strip(page).locator('[data-space-card="1"]')).toHaveAttribute("data-current", "true");
  await expect(menuSpaces(page).locator(".menubar-space").nth(1)).toHaveAttribute("aria-pressed", "true");
  // Live region announced the move!
  await expect(page.locator('.desk > [role="status"][aria-live="polite"]')).toContainText("SUNLIGHT");

  // 2. Touch: press-and-hold on PAGES (index 2), then drag left to index 0!
  await expect.poll(() => strip(page).locator(".space-card").evaluateAll((els) => els.reduce((n, el) => n + el.getAnimations().length, 0))).toBe(0);
  const card2 = strip(page).locator('[data-space-card="2"]');
  const card0 = strip(page).locator('[data-space-card="0"]');
  const p2 = (await card2.boundingBox())!;
  const p0 = (await card0.boundingBox())!;
  const startX = p2.x + p2.width / 2;
  const startY = p2.y + p2.height / 2;
  const endX = p0.x + p0.width / 2;
  await card2.dispatchEvent("pointerdown", { pointerType: "touch", pointerId: 7, isPrimary: true, clientX: startX, clientY: startY, bubbles: true });
  await page.waitForTimeout(340);
  await expect(card2).toHaveAttribute("data-dragging", "true");
  await page.evaluate(
    ([x1, x2, y]) => {
      window.dispatchEvent(new PointerEvent("pointermove", { pointerType: "touch", pointerId: 7, isPrimary: true, clientX: (x1 + x2) / 2, clientY: y, bubbles: true }));
      window.dispatchEvent(new PointerEvent("pointermove", { pointerType: "touch", pointerId: 7, isPrimary: true, clientX: x2, clientY: y, bubbles: true }));
      window.dispatchEvent(new PointerEvent("pointerup", { pointerType: "touch", pointerId: 7, isPrimary: true, clientX: x2, clientY: y, bubbles: true }));
    },
    [startX, endX, startY],
  );
  expect(await cardOrder()).toEqual(["PAGES", "TERMINAL", "SUNLIGHT", "TEX"]);
  // Current desktop is STILL SUNLIGHT (now at index 2).
  await expect(strip(page).locator('[data-space-card="2"]')).toHaveAttribute("data-current", "true");

  // Plain click on card 0 (PAGES) still opens PAGES (which still holds its 파일 window!) and closes overview.
  await strip(page).locator('[data-space-card="0"] .space-pick').click();
  await expect(strip(page)).toHaveCount(0);
  await expect(win(page, "파일")).toBeVisible();

  // 3. Drag desktop name in the top menu bar: drag PAGES (0) right past TERMINAL (1).
  const name0 = menuSpaces(page).locator(".menubar-space").nth(0);
  const name1 = menuSpaces(page).locator(".menubar-space").nth(1);
  const n0 = (await name0.boundingBox())!;
  const n1 = (await name1.boundingBox())!;
  await dragHorizontally(page, name0, n1.x + n1.width - n0.x, true);
  expect(await barOrder()).toEqual(["TERMINAL", "PAGES", "SUNLIGHT", "TEX"]);
  await expect(menuSpaces(page).locator(".menubar-space").nth(1)).toHaveAttribute("aria-pressed", "true");
  await expect(win(page, "파일")).toBeVisible();

  // 4. Keyboard & menu reordering with announcement.
  await bar(page).getByRole("button", { name: "창", exact: true }).click();
  await page.getByRole("menuitem", { name: /데스크톱 오른쪽으로 옮기기/ }).click();
  expect(await barOrder()).toEqual(["TERMINAL", "SUNLIGHT", "PAGES", "TEX"]);
  await expect(page.locator('.desk > [role="status"][aria-live="polite"]')).toContainText("PAGES");

  await page.keyboard.press("Control+Alt+Shift+ArrowLeft");
  expect(await barOrder()).toEqual(["TERMINAL", "PAGES", "SUNLIGHT", "TEX"]);

  // 5. Persisted after reload and synced to another device!
  await expect.poll(async () => (await (await page.request.get(`${lab.oneSite}/api/desk`, { headers: await keyHeader(page) })).json()).desk?.spaces).toEqual(["TERMINAL", "PAGES", "SUNLIGHT", "TEX"]);
  await page.reload();
  expect(await barOrder()).toEqual(["TERMINAL", "PAGES", "SUNLIGHT", "TEX"]);
  await expect(win(page, "파일")).toBeVisible();

  // Another device checks synced order (Chromium only to keep WebKit fast).
  if (browserName === "chromium") {
    const otherCtx = await browser.newContext({ viewport: page.viewportSize()! });
    try {
      const other = await otherCtx.newPage();
      await openDesktopOneSite(lab, other, "/");
      expect(await menuSpaces(other).locator(".menubar-space").allTextContents()).toEqual(["TERMINAL", "PAGES", "SUNLIGHT", "TEX"]);
      await expect(win(other, "파일")).toBeVisible();
    } finally {
      await otherCtx.close();
    }
  }
});

test("terminal session tabs and review tabs reorder by dragging", async ({ lab, signedIn: _setup, page }) => {
  const pageA = await startMockTool("<h1>Alpha</h1>");
  const pageB = await startMockTool("<h1>Beta</h1>");
  try {
    lab.tmux("new-session", "-d", "-s", "alpha", "-x", "100", "-y", "30", "/bin/sh");
    lab.tmux("new-session", "-d", "-s", "zeta", "-x", "100", "-y", "30", "/bin/sh");
    lab.review(201, "html-mcp", pageA.port);
    lab.review(202, "html-mcp", pageB.port);
    await lab.signInOneSite(page);
    await page.goto(`${lab.oneSite}/api/desk`);
    // Pin terminal and review tabs so they stay visible for drag checks on mouse viewports too.
    await page.evaluate(() => {
      localStorage.setItem("labdeck.layout", '"desktop"');
      localStorage.setItem("labdeck.terminal-tabs-pinned", "true");
      localStorage.setItem("labdeck.review-tabs-pinned", "true");
    });
    await page.goto(`${lab.oneSite}/s/main`);
    await expect(dock(page)).toBeVisible();
    await expect.poll(() => page.getByTestId("window").first().evaluate((el) => el.getAnimations().length)).toBe(0);

    const termTabs = page.locator(".session-tabs [role='tablist'][aria-label='세션'] [role='tab']");
    await expect(termTabs).toHaveText(["alpha", "main", "zeta"]);
    const first = termTabs.nth(0);
    const last = termTabs.nth(2);
    const fb = (await first.boundingBox())!;
    const lb = (await last.boundingBox())!;
    await dragHorizontally(page, first, lb.x + lb.width - fb.x, true);
    await expect(termTabs).toHaveText(["main", "zeta", "alpha"]);
    // Plain click still switches tab.
    await termTabs.nth(2).click();
    await expect(page).toHaveURL(/\/s\/alpha$/);
    // Persisted after reload.
    await page.reload();
    await expect(termTabs).toHaveText(["main", "zeta", "alpha"]);

    // Review tabs reorder too.
    await openReviewBySearch(page, "html", /html-mcp · HTML/);
    await expect.poll(() => page.getByTestId("window").last().evaluate((el) => el.getAnimations().length)).toBe(0);
    const revTabs = page.locator(".review-tabs [role='tablist'] [role='tab']");
    await expect(revTabs).toHaveCount(2);
    const before = await revTabs.evaluateAll((els) => els.map((e) => e.getAttribute("href")));
    const r0 = (await revTabs.nth(0).boundingBox())!;
    const r1 = (await revTabs.nth(1).boundingBox())!;
    await dragHorizontally(page, revTabs.nth(0), r1.x + r1.width - r0.x, true);
    const after = await revTabs.evaluateAll((els) => els.map((e) => e.getAttribute("href")));
    expect(after).toEqual([before[1], before[0]]);
  } finally {
    pageA.server.close();
    pageB.server.close();
  }
});

test("opening overview stays smooth with 4 desktops and 12 windows while terminals actively print", async ({ lab, signedIn: _setup, page, browserName }) => {
  test.skip(browserName !== "chromium", "performance measurement runs in Chromium");
  await page.setViewportSize({ width: 1440, height: 900 });
  // Start 3 printing tmux sessions.
  for (const name of ["p1", "p2", "p3"]) {
    lab.tmux("new-session", "-d", "-s", name, "-x", "100", "-y", "30", "/bin/sh", "-c", `i=0; while true; do i=$((i+1)); echo "${name} line $i $(date +%H:%M:%S)"; sleep 0.05; done`);
  }
  // Seed 4 desktops with 12 windows before mounting Desktop so no pending save can overwrite it.
  await lab.signInOneSite(page);
  await page.goto(`${lab.oneSite}/api/desk`);
  await page.evaluate(() => localStorage.setItem("labdeck.layout", '"desktop"'));
  const seedDesk = {
    spaces: ["PAGES", "TEX", "SUNLIGHT", "TERMINAL"],
    space: 3,
    next: 13,
    windows: [
      { id: 1, path: "/s/p1?view=term", x: 0, y: 0, w: 720, h: 430, min: false, full: false, space: 0 },
      { id: 2, path: "/files", x: 720, y: 0, w: 720, h: 430, min: false, full: false, space: 0 },
      { id: 3, path: "/machine", x: 0, y: 430, w: 1440, h: 440, min: false, full: false, space: 0 },
      { id: 4, path: "/s/p2?view=term", x: 0, y: 0, w: 720, h: 870, min: false, full: false, space: 1 },
      { id: 5, path: "/files", x: 720, y: 0, w: 720, h: 435, min: false, full: false, space: 1 },
      { id: 6, path: "/settings", x: 720, y: 435, w: 720, h: 435, min: false, full: false, space: 1 },
      { id: 7, path: "/s/p3?view=term", x: 0, y: 0, w: 720, h: 870, min: false, full: false, space: 2 },
      { id: 8, path: "/machine", x: 720, y: 0, w: 720, h: 435, min: false, full: false, space: 2 },
      { id: 9, path: "/papers", x: 720, y: 435, w: 720, h: 435, min: false, full: false, space: 2 },
      { id: 10, path: "/s/p1?view=term", x: 0, y: 0, w: 720, h: 870, min: false, full: false, space: 3 },
      { id: 11, path: "/s/p2?view=term", x: 720, y: 0, w: 720, h: 435, min: false, full: false, space: 3 },
      { id: 12, path: "/s/p3?view=term", x: 720, y: 435, w: 720, h: 435, min: false, full: false, space: 3 },
    ],
  };
  await page.request.put(`${lab.oneSite}/api/desk`, { headers: await keyHeader(page), data: { desk: seedDesk } });
  await page.goto(`${lab.oneSite}/`);
  await expect(page.getByTestId("window")).toHaveCount(12);

  // Visit every desktop briefly so all 12 windows are mounted and printing live!
  for (const idx of [0, 1, 2, 3]) {
    await menuSpaces(page).locator(".menubar-space").nth(idx).click();
    await page.waitForTimeout(180);
  }
  await expect(page.locator('.win[data-in-card]')).toHaveCount(0);

  // Measure time to first painted frame and 20 frame times while opening overview.
  const perf = await page.evaluate(async () => {
    const button = document.querySelector<HTMLButtonElement>('button[aria-label="모든 창"]')!;
    const t0 = performance.now();
    button.click();
    const firstFrame = await new Promise<number>((resolve) => {
      requestAnimationFrame(() => requestAnimationFrame(() => resolve(performance.now() - t0)));
    });
    const deltas: number[] = [];
    let prev = performance.now();
    for (let i = 0; i < 20; i++) {
      const now = await new Promise<number>((resolve) => requestAnimationFrame(resolve));
      deltas.push(now - prev);
      prev = now;
    }
    deltas.sort((a, b) => a - b);
    const median = deltas[Math.floor(deltas.length / 2)];
    const p95 = deltas[Math.floor(deltas.length * 0.95)];
    const max = deltas[deltas.length - 1];
    return { firstFrame, median, p95, max };
  });
  console.log(`OVERVIEW_PERF_12WIN firstFrame=${perf.firstFrame.toFixed(1)}ms median=${perf.median.toFixed(1)}ms p95=${perf.p95.toFixed(1)}ms max=${perf.max.toFixed(1)}ms`);
  // All 9 non-current windows are live in their cards!
  await expect(page.locator(".win[data-in-card]")).toHaveCount(9);
  expect(perf.firstFrame).toBeLessThan(350);
  expect(perf.median).toBeLessThan(50);
});
