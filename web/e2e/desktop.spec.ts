import { createServer } from "node:http";
import type { AddressInfo } from "node:net";
import type { Locator, Page } from "@playwright/test";
import { expect, test, type Lab } from "./fixtures";

// The desktop is for screens with room for windows; a phone keeps one screen at a time.
test.skip(({ viewport }) => (viewport?.width ?? 0) < 900, "wide screens only");

const dock = (page: Page) => page.getByRole("navigation", { name: "Dock" });
const windows = (page: Page) => page.getByTestId("window");
const win = (page: Page, title: string | RegExp) => page.getByRole("dialog", { name: title });
const bar = (page: Page) => page.getByRole("banner", { name: "메뉴 막대" });

/** Where a window is once it has stopped moving. */
async function box(window: Locator) {
  await expect.poll(() => window.evaluate((element) => element.getAnimations().length)).toBe(0);
  return (await window.boundingBox())!;
}

async function desktop(lab: Lab, page: Page, path = "/") {
  await page.goto(lab.url);
  await page.evaluate(() => localStorage.setItem("labdeck.layout", '"desktop"'));
  await page.goto(`${lab.url}${path}`);
  await expect(dock(page)).toBeVisible();
}

test("applications open in windows, and the one touched last is in front", async ({ lab, signedIn: page }) => {
  await desktop(lab, page);
  for (const name of ["터미널", "파일", "서버", "검토", "논문", "설정"]) await expect(dock(page).getByRole("button", { name })).toBeVisible();
  // It starts with what the address asks for.
  await expect(windows(page)).toHaveCount(1);
  await expect(win(page, "터미널")).toHaveAttribute("data-front", "true");
  await expect(win(page, "터미널").getByRole("banner", { name: "메뉴 막대" })).toBeVisible();

  await dock(page).getByRole("button", { name: "서버" }).click();
  await expect(windows(page)).toHaveCount(2);
  await expect(win(page, "서버")).toHaveAttribute("data-front", "true");
  await expect(win(page, "서버").getByRole("heading", { name: "서버" })).toBeVisible();
  await expect(win(page, "서버").getByRole("banner", { name: "메뉴 막대" })).toBeVisible();
  await expect(page).toHaveURL(/\/machine$/);
  await expect(dock(page).getByRole("button", { name: "서버" })).toHaveAttribute("data-open", "true");
  await expect(dock(page).getByRole("button", { name: "파일" })).toHaveAttribute("data-open", "false");

  // The window behind comes forward by its icon.
  await dock(page).getByRole("button", { name: "터미널" }).click();
  await expect(win(page, "터미널")).toHaveAttribute("data-front", "true");
  await expect(win(page, "서버")).toHaveAttribute("data-front", "false");
  await expect(win(page, "터미널").getByRole("banner", { name: "메뉴 막대" })).toBeVisible();

  // The icon of an application that has a window shows that window, and opens no second one.
  await dock(page).getByRole("button", { name: "서버" }).click();
  await expect(windows(page)).toHaveCount(2);
  await expect(win(page, "서버")).toHaveAttribute("data-front", "true");
});

test("a window is a place of its own: a terminal in one, files in another", async ({ lab, signedIn: page }) => {
  await desktop(lab, page);
  await win(page, "터미널").getByRole("link", { name: /main/ }).first().click();
  const term = win(page, "main");
  await expect(term.getByTestId("terminal")).toHaveAttribute("data-cols", /\d+/);
  await expect(page).toHaveURL(/\/s\/main/);
  await term.locator(".xterm-screen").click();
  await page.keyboard.type("echo in-window-$((7+7))");
  await page.keyboard.press("Enter");
  await expect(term).toContainText("in-window-14");

  await dock(page).getByRole("button", { name: "파일" }).click();
  await expect(win(page, "파일")).toHaveAttribute("data-front", "true");
  // The terminal behind it is still the same terminal.
  await expect(term).toContainText("in-window-14");
  await expect(windows(page)).toHaveCount(2);
});

test("a window is moved, resized, filled, put away and closed", async ({ lab, signedIn: page }) => {
  await desktop(lab, page);
  const today = win(page, "터미널");
  // It opens with the whole space; taken by its corner it is a window among others.
  const whole = await box(today);
  const area = (await page.locator(".desk-area").boundingBox())!;
  expect([Math.round(whole.width), Math.round(whole.height)]).toEqual([Math.round(area.width), Math.round(area.height)]);
  const corner = (await today.locator(".win-size").boundingBox())!;
  await page.mouse.move(corner.x + corner.width / 2, corner.y + corner.height / 2);
  await page.mouse.down();
  await page.mouse.move(corner.x + corner.width / 2 - 300, corner.y + corner.height / 2 - 200, { steps: 5 });
  await page.mouse.up();
  const sized = (await today.boundingBox())!;
  expect(Math.round(sized.width - whole.width)).toBe(-300);
  expect(Math.round(sized.height - whole.height)).toBe(-200);

  const grip = (await today.locator(".win-title").boundingBox())!;
  await page.mouse.move(grip.x + grip.width / 2, grip.y + grip.height / 2);
  await page.mouse.down();
  await page.mouse.move(grip.x + grip.width / 2 + 120, grip.y + grip.height / 2 + 60, { steps: 5 });
  await page.mouse.up();
  const moved = (await today.boundingBox())!;
  expect(Math.round(moved.x - sized.x)).toBe(120);
  expect(Math.round(moved.y - sized.y)).toBe(60);
  expect(Math.round(moved.width)).toBe(Math.round(sized.width));

  await today.getByRole("button", { name: "전체 화면" }).click();
  await expect(today).toHaveAttribute("data-full", "true");
  await expect.poll(async () => Math.round((await today.boundingBox())!.width)).toBe(Math.round((await page.locator(".desk-area").boundingBox())!.width));
  await today.getByRole("button", { name: "전체 화면" }).click();
  await expect.poll(async () => Math.round((await today.boundingBox())!.width)).toBe(Math.round(sized.width));

  await today.getByRole("button", { name: "최소화" }).click();
  await expect(today).toBeHidden();
  await expect(dock(page).getByRole("button", { name: "터미널" })).toHaveAttribute("data-open", "true");
  await dock(page).getByRole("button", { name: "터미널" }).click();
  await expect(today).toBeVisible();
  // It is really there again, not only in name: nothing of its going away is left on it.
  await expect.poll(() => today.evaluate((element) => getComputedStyle(element).opacity)).toBe("1");
  expect((await box(today)).width).toBeGreaterThan(300);

  await today.getByRole("button", { name: "닫기" }).click();
  await expect(windows(page)).toHaveCount(0);
  await expect(dock(page).getByRole("button", { name: "터미널" })).toHaveAttribute("data-open", "false");
});

test("the windows are there again after a reload, and an address opens its window", async ({ lab, signedIn: page }) => {
  await desktop(lab, page);
  await dock(page).getByRole("button", { name: "서버" }).click();
  await expect(windows(page)).toHaveCount(2);
  const where = await box(win(page, "서버"));
  await page.reload();
  await expect(windows(page)).toHaveCount(2);
  await expect(win(page, "서버")).toHaveAttribute("data-front", "true");
  expect(Math.round((await box(win(page, "서버"))).x)).toBe(Math.round(where.x));

  await page.goto(`${lab.url}/files`);
  await expect(windows(page)).toHaveCount(3);
  await expect(win(page, "파일")).toHaveAttribute("data-front", "true");
  // The same address again shows the window that is there.
  await page.goto(`${lab.url}/machine`);
  await expect(windows(page)).toHaveCount(3);
  await expect(win(page, "서버")).toHaveAttribute("data-front", "true");
});

test("the desktop is chosen in the settings", async ({ lab, signedIn: page }) => {
  await page.goto(`${lab.url}/settings`);
  await expect(dock(page)).toHaveCount(0);
  await page.getByLabel("화면 구성").selectOption({ label: "데스크톱" });
  await expect(dock(page)).toBeVisible();
  await expect(win(page, "설정")).toBeVisible();
  await win(page, "설정").getByLabel("화면 구성").selectOption({ label: "기본" });
  await expect(dock(page)).toHaveCount(0);
  await expect(page.getByRole("navigation", { name: "주 메뉴" })).toBeVisible();
});

test("the windows are the account's: another device finds them as they were left", async ({ lab, signedIn: page, browser }) => {
  await desktop(lab, page);
  await dock(page).getByRole("button", { name: "서버" }).click();
  await expect(windows(page)).toHaveCount(2);
  const left = await box(win(page, "서버"));
  await expect.poll(async () => (await (await page.request.get(`${lab.url}/api/desk`)).json()).desk?.windows.length).toBe(2);

  const context = await browser.newContext({ viewport: page.viewportSize()! });
  const other = await context.newPage();
  await lab.signIn(other);
  await desktop(lab, other);
  await expect(windows(other)).toHaveCount(2);
  await expect(win(other, "서버")).toHaveAttribute("data-front", "true");
  const found = await box(win(other, "서버"));
  expect(Math.abs(found.x - left.x)).toBeLessThan(2);
  expect(Math.abs(found.width - left.width)).toBeLessThan(2);
  await context.close();
});

const menu = (page: Page, name: string) => bar(page).getByRole("button", { name, exact: true });
const item = (page: Page, name: string | RegExp) => page.getByRole("menu").getByRole("menuitem", { name });

test("the menu bar has what the window in front can do, each with its key", async ({ lab, signedIn: page }) => {
  await desktop(lab, page);
  await dock(page).getByRole("button", { name: "서버" }).click();
  await expect(win(page, "서버")).toHaveAttribute("data-front", "true");

  // A second window of the same application.
  await menu(page, "창").click();
  await expect(item(page, /새 창/)).toContainText("N");
  await item(page, /새 창/).click();
  await expect(page.getByRole("menu")).toHaveCount(0);
  await expect(windows(page)).toHaveCount(3);
  await expect(win(page, "서버")).toHaveCount(2);

  const area = (await page.locator(".desk-area").boundingBox())!;
  await menu(page, "창").click();
  await item(page, /왼쪽 반/).click();
  const front = page.locator('[data-testid="window"][data-front="true"]');
  await expect.poll(async () => Math.round((await front.boundingBox())!.width)).toBe(Math.floor(area.width / 2));
  expect(Math.round((await front.boundingBox())!.x)).toBe(Math.round(area.x));

  // Every window is in the menu; choosing one brings it forward. Escape puts the menu away.
  await menu(page, "창").click();
  await page.keyboard.press("Escape");
  await expect(page.getByRole("menu")).toHaveCount(0);
  await menu(page, "창").click();
  await item(page, "터미널").click();
  await expect(win(page, "터미널")).toHaveAttribute("data-front", "true");

  // The keys do what the menu does.
  await page.keyboard.press("Control+Alt+KeyM");
  await expect(win(page, "터미널")).toBeHidden();
  await expect(front).toHaveAccessibleName("서버");
  await page.keyboard.press("Control+Alt+KeyF");
  await expect(front).toHaveAttribute("data-full", "true");
  await page.keyboard.press("Control+Alt+KeyW");
  await expect(win(page, "서버")).toHaveCount(1);
  await page.keyboard.press("Control+Alt+KeyN");
  await expect(win(page, "서버")).toHaveCount(2);
});

test("the menu bar tells how much of the AI subscriptions is used", async ({ lab, signedIn: page }) => {
  const now = Math.floor(Date.now() / 1000);
  const window = (pct: number) => ({ pct, resets_at: now + 7200, t: now - 5 });
  lab.inHome(".cache/xu/claude-usage.json", JSON.stringify({ current: "a", accounts: { a: { email: "me@example.com", plan: "Max 20x", five_hour: window(42.4), seven_day: window(81) } }, sessions: {} }));
  await desktop(lab, page);
  // The fuller of its windows is the number that matters.
  await expect(menu(page, "AI 81%")).toBeVisible();
  await menu(page, "AI 81%").click();
  await expect(page.getByRole("menu")).toContainText("Claude Code");
  await expect(page.getByRole("menu")).toContainText("5시간 42%");
  await expect(page.getByRole("menu")).toContainText("주간 81%");
  await item(page, "서버에서 보기").click();
  await expect(win(page, "서버")).toHaveAttribute("data-front", "true");
});

test("all windows show at once, and the one touched comes forward", async ({ lab, signedIn: page }) => {
  await desktop(lab, page);
  await dock(page).getByRole("button", { name: "서버" }).click();
  await dock(page).getByRole("button", { name: "설정" }).click();
  await win(page, "설정").getByRole("button", { name: "최소화" }).click();
  await expect(win(page, "설정")).toBeHidden();

  await bar(page).getByRole("button", { name: "모든 창" }).click();
  const area = page.locator(".desk-area");
  await expect(area).toHaveAttribute("data-overview", "true");
  // Every window is there, the one put away too, and none covers another.
  const boxes = [];
  for (const name of ["터미널", "서버", "설정"]) boxes.push(await box(win(page, name)));
  for (const [index, one] of boxes.entries())
    for (const other of boxes.slice(index + 1)) expect(one.x + one.width <= other.x + 1 || other.x + other.width <= one.x + 1 || one.y + one.height <= other.y + 1 || other.y + other.height <= one.y + 1).toBe(true);

  await win(page, "터미널").click();
  await expect(area).not.toHaveAttribute("data-overview", "true");
  await expect(win(page, "터미널")).toHaveAttribute("data-front", "true");
  await expect(win(page, "설정")).toBeHidden();

  // The key opens it and Escape leaves everything as it was.
  await page.keyboard.press("Control+Alt+ArrowUp");
  await expect(area).toHaveAttribute("data-overview", "true");
  await page.keyboard.press("Escape");
  await expect(area).not.toHaveAttribute("data-overview", "true");
  await expect(win(page, "터미널")).toHaveAttribute("data-front", "true");
});

test("search finds applications, windows and sessions", async ({ lab, signedIn: page }) => {
  await desktop(lab, page);
  await bar(page).getByRole("button", { name: "검색" }).click();
  const search = page.getByRole("dialog", { name: "검색" });
  await search.getByRole("combobox").fill("main");
  await expect(search.getByRole("option", { name: /main/ })).toHaveCount(1);
  await page.keyboard.press("Enter");
  await expect(search).toHaveCount(0);
  await expect(win(page, "main")).toHaveAttribute("data-front", "true");

  await page.keyboard.press("Control+Alt+KeyK");
  await search.getByRole("combobox").fill("서");
  await expect(search.getByRole("option").first()).toHaveAccessibleName(/서버/);
  await search.getByRole("combobox").fill("없는것");
  await expect(search.getByRole("option")).toHaveCount(0);
  await page.keyboard.press("Escape");
  await expect(search).toHaveCount(0);

  // A window that is open is found by its name and brought forward, not opened again.
  await page.keyboard.press("Control+Alt+KeyK");
  await search.getByRole("combobox").fill("터미널");
  await search.getByRole("option", { name: /터미널/ }).first().click();
  await expect(win(page, "터미널")).toHaveAttribute("data-front", "true");
  await expect(windows(page)).toHaveCount(2);
});

test("what the review tools have open is in the Dock, and opens in a window of its own", async ({ lab, signedIn: page }) => {
  const server = createServer((request, response) => {
    response.setHeader("content-type", request.url === "/paper" ? "application/json" : "text/html");
    response.end(request.url === "/paper" ? JSON.stringify({ main_file: "main.tex", watch_dir: "/work/fusion", compiling: false, comments: { open: 0, resolved: 0, archived: 0, stale: 0 } }) : "<h1>paper</h1>");
  });
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
  try {
    lab.review(100, "tex-mcp", (server.address() as AddressInfo).port);
    await desktop(lab, page);
    // A server with one document is known by its folder, as in the list.
    const icon = dock(page).getByRole("button", { name: "fusion" });
    await expect(icon).toHaveAttribute("data-open", "false");
    await icon.click();
    await expect(win(page, "fusion")).toHaveAttribute("data-front", "true");
    await expect(icon).toHaveAttribute("data-open", "true");
    await expect(page.locator('[data-testid="window"][data-front="true"]').getByRole("banner", { name: "메뉴 막대" })).toBeVisible();
    // Its icon again is the same window, not a second one.
    await dock(page).getByRole("button", { name: "터미널" }).click();
    await icon.click();
    await expect(win(page, "fusion")).toHaveCount(1);
    await expect(win(page, "fusion")).toHaveAttribute("data-front", "true");
  } finally {
    server.close();
  }
});

test("a wide screen is a desktop from the start, and the side menu can be had in settings", async ({ lab, browser, viewport }) => {
  const context = await browser.newContext({ viewport });
  const page = await context.newPage();
  await lab.signIn(page);
  await page.goto(lab.url);
  await expect(dock(page)).toBeVisible();
  // It starts with the sessions; there is no screen before them.
  await expect(win(page, "터미널").getByRole("heading", { name: "세션" })).toBeVisible();
  await dock(page).getByRole("button", { name: "설정" }).click();
  await win(page, "설정").getByRole("combobox", { name: "화면 구성" }).selectOption("classic");
  await expect(dock(page)).toHaveCount(0);
  await expect(page.getByRole("link", { name: "검토", exact: true })).toBeVisible();
  await context.close();
});

test("every icon of the Dock says what it is", async ({ lab, signedIn: page }) => {
  await desktop(lab, page);
  for (const name of ["터미널", "파일", "서버", "검토", "논문", "설정"]) await expect(dock(page).getByRole("button", { name }).getByText(name, { exact: true })).toBeVisible();
});

test("the Dock stands along the left edge and leaves the bottom of the screen alone", async ({ lab, signedIn: page }) => {
  await desktop(lab, page);
  const screen = page.viewportSize()!;
  const strip = (await dock(page).boundingBox())!;
  expect(strip.x).toBe(0);
  expect(strip.width).toBeLessThanOrEqual(72);
  expect(Math.round(strip.height)).toBe(screen.height);
  // The windows have everything to its right, down to the bottom edge.
  const area = (await page.locator(".desk-area").boundingBox())!;
  expect(Math.round(area.x)).toBe(Math.round(strip.width));
  expect(Math.round(area.y + area.height)).toBe(screen.height);

  // It stays where it is under a window that fills the screen, and nothing has to bring it up.
  const term = win(page, "터미널");
  await term.getByRole("button", { name: "전체 화면" }).click();
  await expect(term).toHaveAttribute("data-full", "true");
  await expect(dock(page).getByRole("button", { name: "서버" })).toBeInViewport();
  await expect(page.getByRole("button", { name: "Dock 보이기" })).toHaveCount(0);
  expect((await box(term)).x).toBe(strip.width);
});

test("the window in front has the menu bar in its own bar, so the top of the screen is one line", async ({ lab, signedIn: page }) => {
  await desktop(lab, page);
  const term = win(page, "터미널");
  await expect(term.getByRole("banner", { name: "메뉴 막대" })).toBeVisible();
  await expect(bar(page)).toHaveCount(1);
  expect((await box(term)).y).toBe(0);
  // It goes with whichever window is in front.
  await dock(page).getByRole("button", { name: "서버" }).click();
  await expect(win(page, "서버").getByRole("banner", { name: "메뉴 막대" })).toBeVisible();
  await expect(bar(page)).toHaveCount(1);
  // With no window left it is a line of its own at the top.
  await win(page, "서버").getByRole("button", { name: "닫기" }).click();
  await win(page, "터미널").getByRole("button", { name: "닫기" }).click();
  await expect(windows(page)).toHaveCount(0);
  await expect(bar(page)).toBeVisible();
  expect((await bar(page).boundingBox())!.y).toBe(0);
});

test("the reader is no part of what is reviewed: it has no icon among the documents of the Dock", async ({ lab, signedIn: page }) => {
  const server = createServer((_request, response) => response.end("<h1>reader</h1>"));
  const pages = createServer((_request, response) => response.end("<h1>pages</h1>"));
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
  await new Promise<void>((done) => pages.listen(0, "127.0.0.1", done));
  try {
    lab.review(300, "sunlight", (server.address() as AddressInfo).port);
    lab.review(100, "html-mcp", (pages.address() as AddressInfo).port);
    await desktop(lab, page);
    await expect(dock(page).getByRole("button", { name: "html-mcp" })).toBeVisible();
    await expect(dock(page).getByRole("button", { name: "Sunlight" })).toHaveCount(0);
  } finally {
    server.close();
    pages.close();
  }
});

test("the menu bar tells how busy the server is, and opens its screen", async ({ lab, signedIn: page }) => {
  await desktop(lab, page);
  const load = bar(page).getByRole("button", { name: /^CPU / });
  await expect(load).toBeVisible();
  await expect(load).toContainText("메모리");
  await load.click();
  const lines = page.getByRole("menu");
  await expect(lines).toContainText(/CPU .* · \d+코어/);
  await expect(lines).toContainText(/메모리 .* \/ /);
  await expect(lines).toContainText(/\/ \d+% · .* 남음/);
  await page.getByRole("menuitem", { name: "서버에서 보기" }).click();
  await expect(win(page, "서버")).toHaveAttribute("data-front", "true");
});
