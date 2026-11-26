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
  for (const name of ["오늘", "터미널", "파일", "서버", "검토", "논문", "설정"]) await expect(dock(page).getByRole("button", { name })).toBeVisible();
  // It starts with what the address asks for.
  await expect(windows(page)).toHaveCount(1);
  await expect(win(page, "오늘")).toHaveAttribute("data-front", "true");
  await expect(bar(page)).toContainText("오늘");

  await dock(page).getByRole("button", { name: "서버" }).click();
  await expect(windows(page)).toHaveCount(2);
  await expect(win(page, "서버")).toHaveAttribute("data-front", "true");
  await expect(win(page, "서버").getByRole("heading", { name: "서버" })).toBeVisible();
  await expect(bar(page)).toContainText("서버");
  await expect(page).toHaveURL(/\/machine$/);
  await expect(dock(page).getByRole("button", { name: "서버" })).toHaveAttribute("data-open", "true");
  await expect(dock(page).getByRole("button", { name: "파일" })).toHaveAttribute("data-open", "false");

  // What shows of the window behind is enough to take hold of it.
  await win(page, "오늘").click({ position: { x: 10, y: 120 } });
  await expect(win(page, "오늘")).toHaveAttribute("data-front", "true");
  await expect(win(page, "서버")).toHaveAttribute("data-front", "false");
  await expect(bar(page)).toContainText("오늘");

  // The icon of an application that has a window shows that window, and opens no second one.
  await dock(page).getByRole("button", { name: "서버" }).click();
  await expect(windows(page)).toHaveCount(2);
  await expect(win(page, "서버")).toHaveAttribute("data-front", "true");
});

test("a window is a place of its own: a terminal in one, files in another", async ({ lab, signedIn: page }) => {
  await desktop(lab, page);
  await dock(page).getByRole("button", { name: "터미널" }).click();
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
  await expect(windows(page)).toHaveCount(3);
});

test("a window is moved, resized, filled, put away and closed", async ({ lab, signedIn: page }) => {
  await desktop(lab, page);
  const today = win(page, "오늘");
  const before = await box(today);
  const title = today.locator(".win-title");
  const grip = (await title.boundingBox())!;
  await page.mouse.move(grip.x + grip.width / 2, grip.y + grip.height / 2);
  await page.mouse.down();
  await page.mouse.move(grip.x + grip.width / 2 + 120, grip.y + grip.height / 2 + 60, { steps: 5 });
  await page.mouse.up();
  const moved = (await today.boundingBox())!;
  expect(Math.round(moved.x - before.x)).toBe(120);
  expect(Math.round(moved.y - before.y)).toBe(60);
  expect(Math.round(moved.width)).toBe(Math.round(before.width));

  const corner = (await today.locator(".win-size").boundingBox())!;
  await page.mouse.move(corner.x + corner.width / 2, corner.y + corner.height / 2);
  await page.mouse.down();
  await page.mouse.move(corner.x + corner.width / 2 - 100, corner.y + corner.height / 2 - 80, { steps: 5 });
  await page.mouse.up();
  const sized = (await today.boundingBox())!;
  expect(Math.round(sized.width - moved.width)).toBe(-100);
  expect(Math.round(sized.height - moved.height)).toBe(-80);

  await today.getByRole("button", { name: "전체 화면" }).click();
  await expect(today).toHaveAttribute("data-full", "true");
  const area = (await page.locator(".desk-area").boundingBox())!;
  await expect.poll(async () => Math.round((await today.boundingBox())!.width)).toBe(Math.round(area.width));
  await today.getByRole("button", { name: "전체 화면" }).click();
  await expect.poll(async () => Math.round((await today.boundingBox())!.width)).toBe(Math.round(sized.width));

  await today.getByRole("button", { name: "최소화" }).click();
  await expect(today).toBeHidden();
  await expect(dock(page).getByRole("button", { name: "오늘" })).toHaveAttribute("data-open", "true");
  await dock(page).getByRole("button", { name: "오늘" }).click();
  await expect(today).toBeVisible();

  await today.getByRole("button", { name: "닫기" }).click();
  await expect(windows(page)).toHaveCount(0);
  await expect(dock(page).getByRole("button", { name: "오늘" })).toHaveAttribute("data-open", "false");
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
