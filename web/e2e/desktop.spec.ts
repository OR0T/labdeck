import { createServer } from "node:http";
import type { AddressInfo } from "node:net";
import type { Locator, Page } from "@playwright/test";
import { expect, keyHeader, test, type Lab } from "./fixtures";

// The desktop is for screens with room for windows; a phone keeps one screen at a time.
test.skip(({ viewport }) => (viewport?.width ?? 0) < 900, "wide screens only");

const dock = (page: Page) => page.getByRole("navigation", { name: "Dock" });
const windows = (page: Page) => page.getByTestId("window");
const win = (page: Page, title: string | RegExp) => page.getByRole("dialog", { name: title });
const bar = (page: Page) => page.getByRole("banner", { name: "메뉴 막대" });
/** What the window menu does to the window in front, by its key. */
const fill = (page: Page) => page.keyboard.press("Control+Alt+KeyF");
const putAway = (page: Page) => page.keyboard.press("Control+Alt+KeyM");
const shut = (page: Page) => page.keyboard.press("Control+Alt+KeyW");

async function dragBy(page: Page, what: Locator, dx: number, dy: number) {
  // Taken once its window has stopped arriving, as a hand would.
  await expect.poll(() => page.evaluate(() => document.getAnimations().length)).toBe(0);
  const at = (await what.boundingBox())!;
  const [x, y] = [at.x + at.width / 2, at.y + at.height / 2];
  await page.mouse.move(x, y);
  await page.mouse.down();
  await page.mouse.move(x + dx / 2, y + dy / 2, { steps: 4 });
  await page.mouse.move(x + dx, y + dy, { steps: 4 });
  await page.mouse.up();
}

/** Keeps the Dock out by the name in the menu bar, unless it is out already. */
async function dockOut(page: Page) {
  const desk = page.locator(".desk");
  if ((await desk.getAttribute("data-dock-out")) !== "true") await bar(page).getByRole("button", { name: "labdeck" }).click();
  await expect(desk).toHaveAttribute("data-dock-out", "true");
  await expect.poll(() => dock(page).evaluate((element) => element.getAnimations().length)).toBe(0);
}

/** A finger put down at a point, moved and lifted. It is as wide as a finger is: a browser gives the
 *  press of one to the nearest thing within its width that takes a press, not to the point alone. */
async function fingerBy(page: Page, x: number, y: number, dx: number, dy: number, radius = 16) {
  const session = await page.context().newCDPSession(page);
  const at = (px: number, py: number) => [{ x: px, y: py, radiusX: radius, radiusY: radius, force: 1, id: 1 }];
  await session.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: at(x, y) });
  for (let step = 1; step <= 6; step++) await session.send("Input.dispatchTouchEvent", { type: "touchMove", touchPoints: at(x + (dx * step) / 6, y + (dy * step) / 6) });
  await session.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
  await session.detach();
}

/** The windows of an application, listed over its icon in the Dock. A right click lists them
 *  as the pointer on it does, and a finger has no hover. */
async function windowsOf(page: Page, app: string) {
  await dockOut(page);
  await dockOut(page);
  await dock(page).getByRole("button", { name: app, exact: true }).click({ button: "right" });
  const list = dock(page).getByRole("menu", { name: `${app} 창` });
  await expect(list).toBeVisible();
  return list;
}

/** Where a window is once it has stopped moving. */
async function box(window: Locator) {
  await expect.poll(() => window.evaluate((element) => element.getAnimations().length)).toBe(0);
  return (await window.boundingBox())!;
}

/** The desktop with the sessions' window open, unless another address is given. */
async function desktop(lab: Lab, page: Page, path = "/sessions") {
  // The choice is written at an address that is not the app: under the app in its other layout,
  // the app could turn into a desktop where it stood and leave a window of that place behind.
  await page.goto(`${lab.url}/api/desk`);
  await page.evaluate(() => localStorage.setItem("labdeck.layout", '"desktop"'));
  await page.goto(`${lab.url}${path}`);
  await expect(dock(page)).toBeVisible();
}

test("the bare address is the wallpaper alone, which Settings chooses or takes from a picture put up", async ({ lab, signedIn: page }) => {
  await desktop(lab, page, "/");
  const space = page.locator(".desk-wall");
  await expect(space).toHaveAttribute("data-wallpaper", "dusk");
  await expect(windows(page)).toHaveCount(0);
  expect(await space.evaluate((element) => getComputedStyle(element).backgroundImage)).toContain("gradient");

  await dockOut(page);
  await dock(page).getByRole("button", { name: "설정" }).click();
  const settings = win(page, "설정");
  await settings.getByRole("combobox", { name: "배경화면" }).selectOption("sea");
  await expect(space).toHaveAttribute("data-wallpaper", "sea");
  // The photograph comes with labdeck.
  const photo = page.waitForResponse((response) => response.url().endsWith(".webp"));
  await settings.getByRole("combobox", { name: "배경화면" }).selectOption({ label: "산" });
  expect([(await photo).status(), (await photo).headers()["content-type"]]).toEqual([200, "image/webp"]);
  expect(await space.evaluate((element) => getComputedStyle(element).backgroundImage)).toContain(".webp");
  // A picture put up is the account's, and is shown at once.
  await settings.locator('input[type="file"]').setInputFiles({
    name: "beach.png",
    mimeType: "image/png",
    buffer: Buffer.from("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGP4z8DwHwAFAAH/q842iQAAAABJRU5ErkJggg==", "base64"),
  });
  await expect(space).toHaveAttribute("data-wallpaper", "image");
  await expect(settings.getByRole("combobox", { name: "배경화면" })).toHaveValue("image");
  expect(await space.evaluate((element) => getComputedStyle(element).backgroundImage)).toContain("/api/wallpaper");
  const picture = await page.request.get(`${lab.url}/api/wallpaper`, { headers: await keyHeader(page) });
  expect([picture.status(), picture.headers()["content-type"]]).toEqual([200, "image/png"]);
  // Not a picture: said so, and the wallpaper stays.
  await settings.locator('input[type="file"]').setInputFiles({ name: "notes.txt", mimeType: "text/plain", buffer: Buffer.from("not a picture") });
  await expect(settings.getByRole("alert")).toContainText("이미지만");
  await expect(space).toHaveAttribute("data-wallpaper", "image");
});

test("applications open in windows, and the one touched last is in front", async ({ lab, signedIn: page }) => {
  await desktop(lab, page);
  for (const name of ["터미널", "파일", "서버", "페이지", "논문", "프로그램", "에이전트", "설정"]) await expect(dock(page).getByRole("button", { name })).toBeVisible();
  // It starts with what the address asks for.
  await expect(windows(page)).toHaveCount(1);
  await expect(win(page, "터미널")).toHaveAttribute("data-front", "true");
  // The menu bar is the screen's, not the window's.
  await expect(win(page, "터미널").getByRole("banner", { name: "메뉴 막대" })).toHaveCount(0);

  await dockOut(page);
  await dock(page).getByRole("button", { name: "서버" }).click();
  await expect(windows(page)).toHaveCount(2);
  await expect(win(page, "서버")).toHaveAttribute("data-front", "true");
  await expect(win(page, "서버").getByRole("heading", { name: "서버" })).toBeVisible();
  await expect(page).toHaveURL(/\/machine$/);
  await expect(dock(page).getByRole("button", { name: "서버" })).toHaveAttribute("data-open", "true");
  await expect(dock(page).getByRole("button", { name: "파일" })).toHaveAttribute("data-open", "false");

  // Each press of an icon opens another window of its application.
  await dockOut(page);
  await dock(page).getByRole("button", { name: "서버" }).click();
  await expect(windows(page)).toHaveCount(3);

  // Its windows are listed over it: one chosen comes forward, one closed goes.
  await (await windowsOf(page, "터미널")).getByRole("menuitem", { name: "터미널", exact: true }).click();
  await expect(win(page, "터미널")).toHaveAttribute("data-front", "true");
  const servers = await windowsOf(page, "서버");
  await expect(servers.getByRole("menuitem", { name: "닫기: 서버" })).toHaveCount(2);
  await servers.getByRole("menuitem", { name: "닫기: 서버" }).first().click();
  await expect(windows(page)).toHaveCount(2);
});

test("windows live on desktops of their own, which are named and chosen in the menu bar", async ({ lab, signedIn: page }) => {
  await desktop(lab, page);
  const spaces = bar(page).getByRole("group", { name: "데스크톱" });
  await expect(spaces.getByRole("button", { name: "데스크톱 1" })).toHaveAttribute("aria-pressed", "true");
  await spaces.getByRole("button", { name: "새 데스크톱" }).click();
  await expect(spaces.getByRole("button", { name: "데스크톱 2" })).toHaveAttribute("aria-pressed", "true");
  // The new one is empty, and a window opened there stays there.
  await expect(win(page, "터미널")).toBeHidden();
  await dockOut(page);
  await dock(page).getByRole("button", { name: "파일" }).click();
  await expect(win(page, "파일")).toBeVisible();
  // Named by a double click.
  await spaces.getByRole("button", { name: "데스크톱 2" }).dblclick();
  await page.getByRole("dialog", { name: "데스크톱 이름 바꾸기" }).getByLabel("이름").fill("papers");
  await page.getByRole("dialog", { name: "데스크톱 이름 바꾸기" }).getByRole("button", { name: "저장" }).click();
  await expect(spaces.getByRole("button", { name: "데스크톱 2: papers" })).toHaveText("papers");
  // The first by its key: its window is there, the other's is not.
  await page.keyboard.press("Control+Alt+Digit1");
  await expect(win(page, "터미널")).toBeVisible();
  await expect(win(page, "파일")).toBeHidden();
  // A window chosen from the Dock shows its desktop.
  await (await windowsOf(page, "파일")).getByRole("menuitem", { name: /^파일/ }).click();
  await expect(spaces.getByRole("button", { name: "데스크톱 2: papers" })).toHaveAttribute("aria-pressed", "true");
  await expect(win(page, "파일")).toBeVisible();
  // The window menu takes the window in front to another desktop.
  await bar(page).getByRole("button", { name: "창", exact: true }).click();
  await page.getByRole("menuitem", { name: "데스크톱 1", exact: true }).click();
  await expect(win(page, "파일")).toBeHidden();
  await page.keyboard.press("Control+Alt+Digit1");
  await expect(win(page, "파일")).toBeVisible();
  await expect(win(page, "터미널")).toBeVisible();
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

  await dockOut(page);
  await dock(page).getByRole("button", { name: "파일" }).click();
  await expect(win(page, "파일")).toHaveAttribute("data-front", "true");
  // The terminal behind it is still the same terminal.
  await expect(term).toContainText("in-window-14");
  await expect(windows(page)).toHaveCount(2);
});

test("a window is moved, resized, filled, put away and closed", async ({ lab, signedIn: page }) => {
  await desktop(lab, page);
  const today = win(page, "터미널");
  // Its bar has close, put away and fill at its left, as on a Mac; the window menu and its keys do the same.
  const lights = today.locator(".win-lights").getByRole("button");
  await expect(lights).toHaveCount(3);
  expect(await lights.evaluateAll((all) => all.map((one) => one.getAttribute("aria-label")))).toEqual(["창 닫기", "최소화", "최대화"]);
  // It opens with the whole space; taken by its corner it is a window among others.
  const whole = await box(today);
  const area = (await page.locator(".desk-area").boundingBox())!;
  expect([Math.round(whole.width), Math.round(whole.height)]).toEqual([Math.round(area.width), Math.round(area.height)]);
  // Its corner can be taken even then: the part of the handle inside the space.
  const corner = (await today.getByLabel("크기 바꾸기: 오른쪽 아래").boundingBox())!;
  await page.mouse.move(corner.x + corner.width / 2, corner.y + corner.height / 2);
  await page.mouse.down();
  await page.mouse.move(corner.x + corner.width / 2 - 300, corner.y + corner.height / 2 - 200, { steps: 5 });
  await page.mouse.up();
  const sized = await box(today);
  expect(Math.round(sized.width - whole.width)).toBe(-300);
  expect(Math.round(sized.height - whole.height)).toBe(-200);

  const grip = (await today.locator(".win-title").boundingBox())!;
  await page.mouse.move(grip.x + grip.width / 2, grip.y + grip.height / 2);
  await page.mouse.down();
  await page.mouse.move(grip.x + grip.width / 2 + 120, grip.y + grip.height / 2 + 60, { steps: 5 });
  await page.mouse.up();
  const moved = await box(today);
  expect(Math.round(moved.x - sized.x)).toBe(120);
  expect(Math.round(moved.y - sized.y)).toBe(60);
  expect(Math.round(moved.width)).toBe(Math.round(sized.width));

  await fill(page);
  await expect(today).toHaveAttribute("data-full", "true");
  await expect.poll(async () => Math.round((await today.boundingBox())!.width)).toBe(Math.round(area.width));
  // Full window hides its title bar; hovering the top edge slides it down for a double click.
  await page.mouse.move(area.x + area.width / 2, area.y + 2);
  await expect(today).toHaveAttribute("data-bar-shown", "true");
  await expect.poll(() => today.locator(".win-bar").evaluate((el) => el.getAnimations().length)).toBe(0);
  await today.locator(".win-title").dblclick();
  await expect.poll(async () => Math.round((await today.boundingBox())!.width)).toBe(Math.round(sized.width));
  // The edge over the bar lies on the top of it, and is part of it for a double click.
  const edged = await box(today);
  await page.mouse.dblclick(edged.x + edged.width / 2, edged.y + 3);
  await expect(today).toHaveAttribute("data-full", "true");
  await page.mouse.move(area.x + area.width / 2, area.y + 2);
  await expect(today).toHaveAttribute("data-bar-shown", "true");
  await expect.poll(() => today.locator(".win-bar").evaluate((el) => el.getAnimations().length)).toBe(0);
  await today.locator(".win-title").dblclick();
  await expect.poll(async () => Math.round((await today.boundingBox())!.width)).toBe(Math.round(sized.width));

  await putAway(page);
  await expect(today).toBeHidden();
  await expect(dock(page).getByRole("button", { name: "터미널" })).toHaveAttribute("data-open", "true");
  await (await windowsOf(page, "터미널")).getByRole("menuitem", { name: /^터미널/ }).click();
  await expect(today).toBeVisible();
  // It is really there again, not only in name: nothing of its going away is left on it.
  await expect.poll(() => today.evaluate((element) => getComputedStyle(element).opacity)).toBe("1");
  expect((await box(today)).width).toBeGreaterThan(300);

  await shut(page);
  await expect(windows(page)).toHaveCount(0);
  await expect(dock(page).getByRole("button", { name: "터미널" })).toHaveAttribute("data-open", "false");
});

test("taken by its bar, a window comes out of filling the space, and goes where the edge it is let go at shows", async ({ lab, signedIn: page }) => {
  await desktop(lab, page);
  const today = win(page, "터미널");
  await box(today);
  const area = (await page.locator(".desk-area").boundingBox())!;
  const zone = page.locator(".snap-zone");
  const half = Math.floor(area.width / 2);
  const grab = async () => {
    await expect.poll(() => page.evaluate(() => document.getAnimations().length)).toBe(0);
    const at = (await today.locator(".win-title").boundingBox())!;
    await page.mouse.move(at.x + at.width / 2, at.y + at.height / 2);
    await page.mouse.down();
  };
  const to = (x: number, y: number) => page.mouse.move(x, y, { steps: 8 });

  // It opened with all of the space; pulled down, it comes out at two thirds of it, still under the pointer.
  await grab();
  await to(area.x + area.width / 2, area.y + 200);
  await page.mouse.up();
  const lifted = await box(today);
  expect(Math.round(lifted.width)).toBe(Math.round((area.width * 2) / 3));
  expect(lifted.x).toBeLessThan(area.x + area.width / 2);
  expect(lifted.x + lifted.width).toBeGreaterThan(area.x + area.width / 2);

  // At the left side the half it would take is shown, and let go there it takes it.
  await grab();
  await to(area.x + 2, area.y + area.height / 2);
  await expect(zone).toHaveAttribute("data-zone", "left");
  await page.mouse.up();
  await expect(zone).toHaveCount(0);
  let now = await box(today);
  expect([Math.round(now.x), Math.round(now.y), Math.round(now.width), Math.round(now.height)]).toEqual([Math.round(area.x), Math.round(area.y), half, Math.round(area.height)]);

  // Taken out of it, it has its own size again.
  await grab();
  await to(area.x + area.width / 2, area.y + 150);
  await page.mouse.up();
  now = await box(today);
  expect([Math.round(now.width), Math.round(now.height)]).toEqual([Math.round(lifted.width), Math.round(lifted.height)]);

  // Moved on past the right side with the pointer still in the middle of its bar, it goes past the
  // edge under the pointer, and no half is shown: let go, it stays where it was taken.
  await grab();
  const past = now.x + now.width / 2 + (area.x + area.width - (now.x + now.width)) + 60;
  await to(past, now.y + 16);
  await expect(zone).toHaveCount(0);
  await page.mouse.up();
  const beyond = await box(today);
  expect(Math.round(beyond.x + beyond.width / 2)).toBe(Math.round(past));
  expect(beyond.x + beyond.width).toBeGreaterThan(area.x + area.width);
  // The pointer itself at the right side shows the right half, and let go there it takes it.
  await grab();
  await to(area.x + area.width - 2, area.y + area.height / 2);
  await expect(zone).toHaveAttribute("data-zone", "right");
  await page.mouse.up();
  now = await box(today);
  expect([Math.round(now.x), Math.round(now.width), Math.round(now.height)]).toEqual([Math.round(area.x) + half, Math.round(area.width) - half, Math.round(area.height)]);

  // A corner gives a quarter; the top gives all of the space.
  await grab();
  await to(area.x + area.width - 1, area.y + 4);
  await expect(zone).toHaveAttribute("data-zone", "top-right");
  await page.mouse.up();
  now = await box(today);
  expect([Math.round(now.x + now.width), Math.round(now.y)]).toEqual([Math.round(area.x + area.width), Math.round(area.y)]);
  expect(Math.abs(now.height - area.height / 2)).toBeLessThanOrEqual(1);
  await grab();
  await to(area.x + area.width / 2, area.y + 1);
  await expect(zone).toHaveAttribute("data-zone", "full");
  await page.mouse.up();
  await expect(today).toHaveAttribute("data-full", "true");

  // Filling the space it is pulled down to its own size again, as on Windows.
  await grab();
  await to(area.x + area.width / 2, area.y + 160);
  await page.mouse.up();
  await expect(today).toHaveAttribute("data-full", "false");
  now = await box(today);
  expect([Math.round(now.width), Math.round(now.height)]).toEqual([Math.round(lifted.width), Math.round(lifted.height)]);

  // A click on the bar is no drag: it moves nothing, even with the window at the top.
  const before = await box(today);
  await today.locator(".win-title").click();
  expect(await box(today)).toEqual(before);
});

test("windows side by side share the line between them; with the pointer at the bottom or a corner, a window takes that part", async ({ lab, signedIn: page }) => {
  await desktop(lab, page);
  const terminal = win(page, "터미널");
  await box(terminal);
  const area = (await page.locator(".desk-area").boundingBox())!;
  await page.keyboard.press("Control+Alt+ArrowLeft");
  await dockOut(page);
  await dock(page).getByRole("button", { name: "파일" }).click();
  const files = win(page, "파일");
  await page.keyboard.press("Control+Alt+ArrowRight");
  const line = page.getByRole("separator", { name: "창 사이 경계" });
  await expect(line).toHaveCount(1);
  // Along it only the line is taken: the windows' own handles there are left out, the others stay.
  await expect(terminal.getByLabel("크기 바꾸기: 오른쪽", { exact: true })).toHaveCount(0);
  await expect(files.getByLabel("크기 바꾸기: 왼쪽", { exact: true })).toHaveCount(0);
  await expect(terminal.getByLabel("크기 바꾸기: 왼쪽", { exact: true })).toHaveCount(1);
  const half = Math.round(area.width / 2);

  // Dragged, both windows follow the line.
  await dragBy(page, line, 100, 0);
  const [left, right] = [await box(terminal), await box(files)];
  expect(Math.round(left.width)).toBe(half + 100);
  expect(Math.round(right.x)).toBe(Math.round(left.x + left.width));
  expect(Math.round(right.x + right.width)).toBe(Math.round(area.x + area.width));

  const grab = async (window: Locator) => {
    await expect.poll(() => page.evaluate(() => document.getAnimations().length)).toBe(0);
    const at = (await window.locator(".win-title").boundingBox())!;
    await page.mouse.move(at.x + at.width / 2, at.y + at.height / 2);
    await page.mouse.down();
  };
  // Moved down with the pointer far from any edge, it only moves; with the pointer at the bottom, it takes the lower half.
  await grab(files);
  await page.mouse.move(area.x + area.width / 2, area.y + area.height * 0.6, { steps: 8 });
  await expect(page.locator(".snap-zone")).toHaveCount(0);
  await page.mouse.move(area.x + area.width / 2, area.y + area.height - 2, { steps: 4 });
  await expect(page.locator(".snap-zone")).toHaveAttribute("data-zone", "bottom");
  await page.mouse.up();
  const lower = await box(files);
  expect([Math.round(lower.x), Math.round(lower.width), Math.round(lower.y + lower.height)]).toEqual([Math.round(area.x), Math.round(area.width), Math.round(area.y + area.height)]);

  // At the top, with the lower half taken, it takes the upper half over it rather than all of the space.
  await grab(terminal);
  await page.mouse.move(area.x + area.width / 2, area.y + 1, { steps: 8 });
  await expect(page.locator(".snap-zone")).toHaveAttribute("data-zone", "top");
  await page.mouse.up();
  const upper = await box(terminal);
  expect([Math.round(upper.y), Math.round(upper.width), Math.round(upper.y + upper.height)]).toEqual([Math.round(area.y), Math.round(area.width), Math.round(lower.y)]);
  await expect(page.getByRole("separator", { name: "창 사이 경계" })).toHaveAttribute("aria-orientation", "horizontal");

  // With the pointer in the top right corner, it takes that corner's quarter.
  await grab(terminal);
  await page.mouse.move(area.x + area.width - 2, area.y + 10, { steps: 8 });
  await expect(page.locator(".snap-zone")).toHaveAttribute("data-zone", "top-right");
  await page.mouse.up();
  const corner = await box(terminal);
  expect([Math.round(corner.x + corner.width), Math.round(corner.y)]).toEqual([Math.round(area.x + area.width), Math.round(area.y)]);
});

test("the lights at the left of a window's bar fill it, put it away and close it", async ({ lab, signedIn: page }) => {
  await desktop(lab, page);
  const today = win(page, "터미널");
  const light = (name: string) => today.locator(".win-lights").getByRole("button", { name, exact: true });
  await expect(today.locator(".win-lights button")).toHaveCount(3);
  // Red, yellow and green on the window in front.
  const colours = await today.locator(".win-lights button").evaluateAll((all) => all.map((one) => getComputedStyle(one, "::before").backgroundColor));
  expect(colours).toEqual(["rgb(255, 95, 87)", "rgb(254, 188, 46)", "rgb(40, 200, 64)"]);
  await light("최대화").click();
  await expect(today).toHaveAttribute("data-full", "true");
  // A double click on a light is two presses of it, not a double click on the bar.
  await light("최대화").click();
  await expect(today).toHaveAttribute("data-full", "false");
  await light("최소화").click();
  await expect(today).toBeHidden();
  await expect(dock(page).getByRole("button", { name: "터미널" })).toHaveAttribute("data-open", "true");
  await (await windowsOf(page, "터미널")).getByRole("menuitem", { name: /^터미널/ }).click();
  await expect(today).toBeVisible();
  await light("창 닫기").click();
  await expect(windows(page)).toHaveCount(0);
});

test("a window is resized by either side and every corner, each shown where it is taken", async ({ lab, signedIn: page }) => {
  await desktop(lab, page);
  const today = win(page, "터미널");
  const area = (await page.locator(".desk-area").boundingBox())!;
  // Made smaller first, so every edge is inside the space.
  await dragBy(page, today.getByLabel("크기 바꾸기: 오른쪽 아래"), -400, -300);
  await dragBy(page, today.locator(".win-title"), 150, 100);
  const start = await box(today);
  // Each place that resizes it is drawn, and says by its pointer which way it goes.
  const cursors: Record<string, string> = { 왼쪽: "ew-resize", 오른쪽: "ew-resize", 위: "ns-resize", 아래: "ns-resize", "왼쪽 위": "nwse-resize", "오른쪽 아래": "nwse-resize", "오른쪽 위": "nesw-resize", "왼쪽 아래": "nesw-resize" };
  for (const [where, cursor] of Object.entries(cursors)) {
    const handle = today.getByLabel(`크기 바꾸기: ${where}`, { exact: true });
    await expect(handle).toBeVisible();
    expect(await handle.evaluate((element) => getComputedStyle(element).cursor)).toBe(cursor);
    const mark = await handle.evaluate((element) => getComputedStyle(element, "::after").opacity);
    expect(Number(mark)).toBeGreaterThan(0);
  }
  // The left side moves the left edge and leaves the right one where it was.
  await dragBy(page, today.getByLabel("크기 바꾸기: 왼쪽", { exact: true }), -60, 0);
  let now = await box(today);
  expect(Math.round(now.x - start.x)).toBe(-60);
  expect(Math.round(now.x + now.width)).toBe(Math.round(start.x + start.width));
  // The right side the right one.
  await dragBy(page, today.getByLabel("크기 바꾸기: 오른쪽", { exact: true }), 40, 0);
  const wider = await box(today);
  expect(Math.round(wider.width - now.width)).toBe(40);
  expect(Math.round(wider.x)).toBe(Math.round(now.x));
  // The top and the bottom move theirs alone.
  await dragBy(page, today.getByLabel("크기 바꾸기: 위", { exact: true }), 0, 30);
  now = await box(today);
  expect([Math.round(now.y - wider.y), Math.round(now.y + now.height), Math.round(now.width)]).toEqual([30, Math.round(wider.y + wider.height), Math.round(wider.width)]);
  await dragBy(page, today.getByLabel("크기 바꾸기: 아래", { exact: true }), 0, -20);
  now = await box(today);
  expect(Math.round(now.height)).toBe(Math.round(wider.height - 50));
  await dragBy(page, today.getByLabel("크기 바꾸기: 위", { exact: true }), 0, -30);
  await dragBy(page, today.getByLabel("크기 바꾸기: 아래", { exact: true }), 0, 20);
  // The upper left corner moves both of its edges.
  await dragBy(page, today.getByLabel("크기 바꾸기: 왼쪽 위"), 30, 20);
  now = await box(today);
  expect([Math.round(now.x - wider.x), Math.round(now.y - wider.y)]).toEqual([30, 20]);
  expect([Math.round(now.x + now.width), Math.round(now.y + now.height)]).toEqual([Math.round(wider.x + wider.width), Math.round(wider.y + wider.height)]);
  // Never smaller than can be used, and never past the left edge.
  await dragBy(page, today.getByLabel("크기 바꾸기: 오른쪽", { exact: true }), -2000, 0);
  expect((await box(today)).width).toBeGreaterThanOrEqual(300);
  await dragBy(page, today.getByLabel("크기 바꾸기: 왼쪽", { exact: true }), -2000, 0);
  expect(Math.round((await box(today)).x)).toBe(Math.round(area.x));
  // A window that fills the space has nothing to take hold of.
  await fill(page);
  await expect(today.getByLabel("크기 바꾸기: 왼쪽", { exact: true })).toHaveCount(0);
});

test("a window moved by its bar follows the pointer past the edges, without a zone until the pointer is at one, and is not drawn over the Dock", async ({ lab, signedIn: page }) => {
  await desktop(lab, page);
  const today = win(page, "터미널");
  await dragBy(page, today.getByLabel("크기 바꾸기: 오른쪽 아래"), -400, -300);
  await expect.poll(() => page.evaluate(() => document.getAnimations().length)).toBe(0);
  const area = (await page.locator(".desk-area").boundingBox())!;
  const before = await box(today);
  const grip = (await today.locator(".win-title").boundingBox())!;
  const [x0, y0] = [grip.x + grip.width / 2, grip.y + grip.height / 2];
  // The pointer near the bottom right corner, not at it: the window goes past both edges, under the pointer.
  const [x1, y1] = [area.x + area.width - 20, area.y + area.height - 20];
  await page.mouse.move(x0, y0);
  await page.mouse.down();
  await page.mouse.move(x1, y1, { steps: 8 });
  await expect(page.locator(".snap-zone")).toHaveCount(0);
  await page.mouse.up();
  const placed = await box(today);
  expect(Math.round(placed.x - before.x)).toBe(Math.round(x1 - x0));
  expect(Math.round(placed.y - before.y)).toBe(Math.round(y1 - y0));
  expect(placed.x + placed.width).toBeGreaterThan(area.x + area.width);
  expect(placed.y + placed.height).toBeGreaterThan(area.y + area.height);
  // The part past the space is cut at its edge, and the Dock called out is over it.
  await dockOut(page);
  const strip = (await dock(page).boundingBox())!;
  const below = await page.evaluate(([x, y]) => document.elementFromPoint(x, y)?.closest("nav")?.getAttribute("aria-label") ?? null, [strip.x + strip.width / 2, strip.y + strip.height / 2]);
  expect(below).toBe("Dock");
});

test("a screen whose code is still on its way leaves its own window empty, and the desktop stays", async ({ lab, signedIn: page }) => {
  await desktop(lab, page, "/");
  let arrive!: () => void;
  const held = new Promise<void>((done) => (arrive = done));
  await page.route(/\/assets\/Machine-[^/]*\.js$/, async (route) => {
    await held;
    await route.continue();
  });
  await dockOut(page);
  await dock(page).getByRole("button", { name: "서버", exact: true }).click();
  // The window is there at once, with its bar, and so are the menu bar, the Dock and the wallpaper.
  await expect(win(page, "서버")).toBeVisible();
  await page.waitForTimeout(300);
  for (const part of [bar(page), dock(page), page.locator(".desk-area"), win(page, "서버").locator(".win-title")]) await expect(part).toBeVisible();
  await expect(win(page, "서버").getByRole("heading", { name: "서버" })).toHaveCount(0);
  arrive();
  await expect(win(page, "서버").getByRole("heading", { name: "서버" })).toBeVisible();
});

test("the windows are there again after a reload, and an address opens its window", async ({ lab, signedIn: page }) => {
  await desktop(lab, page);
  await dockOut(page);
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
  await dockOut(page);
  await dock(page).getByRole("button", { name: "서버" }).click();
  await expect(windows(page)).toHaveCount(2);
  const left = await box(win(page, "서버"));
  await expect.poll(async () => (await (await page.request.get(`${lab.url}/api/desk`, { headers: await keyHeader(page) })).json()).desk?.windows.length).toBe(2);

  const context = await browser.newContext({ viewport: page.viewportSize()! });
  const other = await context.newPage();
  await lab.signIn(other);
  // The bare address asks for nothing, so what is in front is as it was left.
  await desktop(lab, other, "/");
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
  await dockOut(page);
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
  await dockOut(page);
  await dock(page).getByRole("button", { name: "서버" }).click();
  await dockOut(page);
  await dock(page).getByRole("button", { name: "설정" }).click();
  await putAway(page);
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

test("all windows at once manage the desktops: a window dropped on one goes there, the plus makes one, a cross closes", async ({ lab, signedIn: page }) => {
  await desktop(lab, page);
  await dockOut(page);
  await dock(page).getByRole("button", { name: "서버" }).click();
  await expect(windows(page)).toHaveCount(2);
  await bar(page).getByRole("button", { name: "모든 창" }).click();
  const area = page.locator(".desk-area");
  await expect(area).toHaveAttribute("data-overview", "true");
  const strip = page.getByRole("group", { name: "데스크톱" }).last();
  await expect(strip.locator(".space-card")).toHaveCount(2); // one desktop, and the plus
  // Each window is named under it.
  await expect(win(page, "서버").locator(".spread-title")).toHaveText("서버");

  // Dropped on the plus, a window goes to a new desktop and leaves this one.
  const server = await box(win(page, "서버"));
  const plus = (await strip.getByRole("button", { name: "새 데스크톱" }).boundingBox())!;
  await page.mouse.move(server.x + server.width / 2, server.y + server.height / 2);
  await page.mouse.down();
  await page.mouse.move(plus.x + plus.width / 2, plus.y + plus.height / 2, { steps: 10 });
  await page.mouse.up();
  await expect(strip.locator(".space-card")).toHaveCount(3);
  await expect(win(page, "서버")).toBeHidden();
  await expect(area).toHaveAttribute("data-overview", "true");
  // The new desktop's picture holds the live window; chosen, the desktop is shown and the windows are put back.
  await expect(page.locator('.win[data-in-card="1"]')).toHaveCount(1);
  await expect(strip.locator('[data-space-card="1"] [data-space-preview]')).toHaveCount(1);
  await strip.getByRole("button", { name: "데스크톱 2", exact: true }).click();
  await expect(area).not.toHaveAttribute("data-overview", "true");
  await expect(win(page, "서버")).toBeVisible();
  await expect(win(page, "터미널")).toBeHidden();

  // The cross over a window closes it, and a press on the wallpaper puts the rest back.
  await bar(page).getByRole("button", { name: "모든 창" }).click();
  await win(page, "서버").hover();
  await win(page, "서버").getByRole("button", { name: "닫기: 서버" }).click();
  await expect(win(page, "서버")).toHaveCount(0);
  const room = (await area.boundingBox())!;
  await area.click({ position: { x: 20, y: room.height - 20 } });
  await expect(area).not.toHaveAttribute("data-overview", "true");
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

test("the Dock has the applications only; a document is found from 페이지 or search, and says which tool has it", async ({ lab, signedIn: page }) => {
  const server = createServer((request, response) => {
    response.setHeader("content-type", request.url === "/paper" ? "application/json" : "text/html");
    response.end(request.url === "/paper" ? JSON.stringify({ main_file: "main.tex", watch_dir: "/work/fusion", compiling: false, comments: { open: 0, resolved: 0, archived: 0, stale: 0 } }) : "<h1>paper</h1>");
  });
  const pages = createServer((_request, response) => response.end("<h1>pages</h1>"));
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
  await new Promise<void>((done) => pages.listen(0, "127.0.0.1", done));
  try {
    lab.review(100, "tex-mcp", (server.address() as AddressInfo).port);
    lab.review(200, "html-mcp", (pages.address() as AddressInfo).port);
    await desktop(lab, page);
    await expect(dock(page).getByRole("button")).toHaveCount(8);
    await expect(dock(page).getByRole("button", { name: /fusion/ })).toHaveCount(0);
    // Each is told with its tool, as the same paper can be under both.
    await page.keyboard.press("Control+Alt+KeyK");
    const search = page.getByRole("dialog", { name: "검색" });
    await search.getByRole("combobox").fill("html");
    await expect(search.getByRole("option", { name: /html-mcp · HTML/ })).toHaveCount(1);
    await search.getByRole("combobox").fill("fusion");
    await search.getByRole("option", { name: /fusion · TeX/ }).click();
    await expect(win(page, "fusion · TeX")).toHaveAttribute("data-front", "true");
    // Over its page are the TeX documents as tabs.
    await expect(win(page, "fusion · TeX").getByRole("tablist", { name: "TeX" }).getByRole("tab", { name: "fusion" })).toHaveAttribute("aria-selected", "true");
  } finally {
    server.close();
    pages.close();
  }
});

test("a window behind another scrolls under the pointer as it is, and a press in its page brings it forward", async ({ lab, signedIn: page }) => {
  const pages = createServer((_request, response) => response.end('<body style="margin:0"><div style="height:6000px">tall</div></body>'));
  await new Promise<void>((done) => pages.listen(0, "127.0.0.1", done));
  const port = (pages.address() as AddressInfo).port;
  try {
    lab.review(200, "html-mcp", port);
    await desktop(lab, page);
    await page.keyboard.press("Control+Alt+KeyK");
    const search = page.getByRole("dialog", { name: "검색" });
    await search.getByRole("combobox").fill("html");
    await search.getByRole("option", { name: /html-mcp · HTML/ }).click();
    const doc = page.locator('[data-testid="window"]', { has: page.locator("iframe") });
    await expect(doc).toHaveAttribute("data-front", "true");
    // The page at the left, and the terminal in front of it at the right.
    await page.keyboard.press("Control+Alt+ArrowLeft");
    await menu(page, "창").click();
    await item(page, "터미널").click();
    await page.keyboard.press("Control+Alt+ArrowRight");
    await expect(win(page, "터미널")).toHaveAttribute("data-front", "true");
    await expect(doc).toHaveAttribute("data-front", "false");

    // The wheel over the page behind scrolls it, and leaves the terminal in front.
    const inside = () => page.frames().find((frame) => frame.url().startsWith(`http://p${port}-`) && new URL(frame.url()).pathname === "/")!;
    await expect.poll(() => inside()?.evaluate(() => document.readyState)).toBe("complete");
    const at = (await doc.locator("iframe").boundingBox())!;
    await page.mouse.move(at.x + at.width / 2, at.y + at.height / 2);
    await page.mouse.wheel(0, 600);
    await expect.poll(() => inside().evaluate(() => scrollY)).toBeGreaterThan(0);
    await expect(doc).toHaveAttribute("data-front", "false");
    // A press in the page brings its window forward.
    await page.mouse.click(at.x + at.width / 2, at.y + at.height / 2);
    await expect(doc).toHaveAttribute("data-front", "true");
  } finally {
    pages.close();
  }
});

test("a page opened before an update loads the app anew when it needs a part the update replaced", async ({ lab, signedIn: page }) => {
  await desktop(lab, page, "/");
  // As after an update: the part for files the page knows is gone, and the server answers with its page.
  const html = await (await page.request.get(lab.url + "/")).text();
  let replaced = true;
  await page.route("**/assets/Files-*.js", (route) => {
    if (!replaced) return route.continue();
    replaced = false;
    return route.fulfill({ status: 200, contentType: "text/html; charset=utf-8", body: html });
  });
  // The press that meets the old page loads the app as the server has it now, instead of a blank
  // screen, and the window it asked for is there.
  const reloaded = page.waitForEvent("framenavigated", (frame) => frame === page.mainFrame());
  await dockOut(page);
  await dock(page).getByRole("button", { name: "파일" }).click();
  await reloaded;
  expect(replaced).toBe(false);
  await expect(win(page, "파일")).toBeVisible();
  await expect(win(page, "파일").getByRole("heading", { name: "파일" })).toBeVisible();
  await expect(windows(page)).toHaveCount(1);
  await expect(bar(page)).toBeVisible();
});

test("a wide screen is a desktop from the start, and the side menu can be had in settings", async ({ lab, browser, viewport }) => {
  const context = await browser.newContext({ viewport });
  const page = await context.newPage();
  await lab.signIn(page);
  await page.goto(lab.url);
  await expect(dock(page)).toBeVisible();
  // It starts with the wallpaper alone, as a Mac's desktop does; the Dock opens the applications.
  await expect(page.locator(".desk-wall")).toHaveAttribute("data-wallpaper", "dusk");
  await expect(windows(page)).toHaveCount(0);
  await dockOut(page);
  await dock(page).getByRole("button", { name: "설정" }).click();
  await win(page, "설정").getByRole("combobox", { name: "화면 구성" }).selectOption("classic");
  await expect(dock(page)).toHaveCount(0);
  await expect(page.getByRole("link", { name: "페이지", exact: true })).toBeVisible();
  await context.close();
});

test("every icon of the Dock says what it is", async ({ lab, signedIn: page }) => {
  await desktop(lab, page);
  for (const name of ["터미널", "파일", "서버", "페이지", "논문", "프로그램", "에이전트", "설정"]) await expect(dock(page).getByRole("button", { name }).getByText(name, { exact: true })).toBeVisible();
});

test("the Dock at the bottom has no row of its own: it waits below the windows, a finger calls it out by the name in the menu bar and a mouse at the bottom line", async ({ lab, signedIn: page, browser }) => {
  await page.goto(lab.url);
  await page.evaluate(() => localStorage.setItem("labdeck.dock", '"bottom"'));
  await desktop(lab, page);
  await box(win(page, "터미널"));
  const screen = page.viewportSize()!;
  // The windows have the whole width and the whole height below the menu bar, and the Dock waits below them.
  const area = (await page.locator(".desk-area").boundingBox())!;
  expect([Math.round(area.x), Math.round(area.width), Math.round(area.y + area.height)]).toEqual([0, screen.width, screen.height]);
  await expect.poll(async () => (await dock(page).boundingBox())!.y).toBeGreaterThanOrEqual(screen.height);
  // The name keeps it out over the windows, in the middle of the bottom, and the windows keep their room.
  const name = bar(page).getByRole("button", { name: "labdeck" });
  await expect(name).toHaveAttribute("aria-pressed", "false");
  await name.tap();
  await expect(name).toHaveAttribute("aria-pressed", "true");
  await expect.poll(async () => ((strip) => strip.y + strip.height)((await dock(page).boundingBox())!)).toBeLessThanOrEqual(screen.height);
  const strip = (await dock(page).boundingBox())!;
  expect(Math.abs(strip.x + strip.width / 2 - screen.width / 2)).toBeLessThan(2);
  expect(Math.round((await page.locator(".desk-area").boundingBox())!.height)).toBe(Math.round(area.height));
  // A press anywhere else leaves it out; the name again lets it go.
  await page.locator(".desk-area").tap({ position: { x: 20, y: 20 } });
  await expect(page.locator(".desk")).toHaveAttribute("data-dock-out", "true");
  await name.tap();
  await expect(name).toHaveAttribute("aria-pressed", "false");
  await expect.poll(async () => (await dock(page).boundingBox())!.y).toBeGreaterThanOrEqual(screen.height);

  const context = await browser.newContext({ viewport: { width: 1400, height: 900 }, hasTouch: false });
  try {
    const mouse = await context.newPage();
    await lab.signInOneSite(mouse);
    await mouse.goto(`${lab.oneSite}/files`);
    await expect(win(mouse, "파일")).toBeVisible();
    const shelf = mouse.getByRole("navigation", { name: "Dock" });
    const top = async () => (await shelf.boundingBox())!.y;
    const space = (await mouse.locator(".desk-area").boundingBox())!;
    expect(Math.round(space.y + space.height)).toBe(900);
    await mouse.mouse.move(700, 400);
    await expect.poll(top).toBeGreaterThanOrEqual(900);
    // The pointer at the bottom line calls it out, and it slides up.
    await mouse.mouse.move(700, 899);
    const seen: number[] = [];
    for (let i = 0; i < 12; i++) {
      seen.push(await top());
      await mouse.waitForTimeout(25);
    }
    const out = 900 - (await shelf.boundingBox())!.height - 6;
    expect(seen.some((y) => y > out + 5 && y < 900 - 5)).toBe(true);
    await expect.poll(top).toBeLessThan(900 - 40);
    // Gone on out of the page across the line, as in a browser's window, it stays.
    await mouse.mouse.move(700, 960, { steps: 3 });
    await mouse.waitForTimeout(800);
    expect(await top()).toBeLessThan(900 - 40);
    // On it, it stays; back over the windows, it goes down again.
    await mouse.mouse.move(700, (await top()) + 20, { steps: 4 });
    await mouse.waitForTimeout(800);
    expect(await top()).toBeLessThan(900 - 40);
    await mouse.mouse.move(700, 400);
    await expect.poll(top).toBeGreaterThanOrEqual(900);

    // With no window where it stands, it waits below all the same.
    await win(mouse, "파일").getByRole("button", { name: "최소화" }).click();
    await mouse.mouse.move(700, 300);
    await mouse.waitForTimeout(800);
    expect(await top()).toBeGreaterThanOrEqual(900);

    // A press opens a window and leaves no list behind once the pointer has gone; the keys on an icon list its windows.
    await mouse.mouse.move(700, 899);
    await expect.poll(top).toBeLessThan(900 - 40);
    await shelf.getByRole("button", { name: "서버", exact: true }).click();
    await mouse.mouse.move(700, 400);
    await expect(shelf.getByRole("menu", { name: "서버 창" })).toBeHidden();
    // Focus put on it after a key counts as the keys', as Tab would.
    await mouse.keyboard.press("Shift");
    await shelf.getByRole("button", { name: "서버", exact: true }).focus();
    await expect(shelf.getByRole("menu", { name: "서버 창" })).toBeVisible();
  } finally {
    await context.close();
  }
});

test("a touch screen starts with the Dock at the left past the edge, the windows having the whole width; the name in the menu bar keeps it out over them, opening a window from it too, until the name is pressed again", async ({ lab, signedIn: page }) => {
  await desktop(lab, page);
  const screen = page.viewportSize()!;
  const desk = page.locator(".desk");
  await expect(desk).toHaveAttribute("data-dock", "left");
  const name = bar(page).getByRole("button", { name: "labdeck" });
  await expect(name).toHaveAttribute("aria-pressed", "false");
  const area = async () => (await page.locator(".desk-area").boundingBox())!;
  const right = async () => ((put) => put.x + put.width)((await dock(page).boundingBox())!);
  await expect.poll(right).toBeLessThanOrEqual(0);
  await expect.poll(async () => ((space) => [Math.round(space.x), Math.round(space.width)])(await area())).toEqual([0, screen.width]);
  const terminal = win(page, "터미널");
  await expect.poll(async () => ((placed) => [Math.round(placed.x), Math.round(placed.width)])(await box(terminal))).toEqual([0, screen.width]);

  // Kept out, it is over the windows, which keep the whole width.
  await name.tap();
  await expect(name).toHaveAttribute("aria-pressed", "true");
  await expect.poll(async () => (await dock(page).boundingBox())!.x).toBeGreaterThanOrEqual(0);
  expect(Math.round((await area()).width)).toBe(screen.width);
  expect(Math.round((await box(terminal)).width)).toBe(screen.width);
  // A window opened from it leaves it out.
  await dock(page).getByRole("button", { name: "서버", exact: true }).tap();
  await expect(win(page, "서버")).toBeVisible();
  await expect(page.locator(".desk")).toHaveAttribute("data-dock-out", "true");
  // The name lets it go again.
  await name.tap();
  await expect(name).toHaveAttribute("aria-pressed", "false");
  await expect.poll(right).toBeLessThanOrEqual(0);
});

test("the name in the menu bar keeps the Dock out wherever a pointer goes and whatever is pressed, until it is pressed again, and each device remembers which", async ({ lab, signedIn: page, browser }) => {
  const check = async (page: Page) => {
    const desk = page.locator(".desk");
    const name = bar(page).getByRole("button", { name: "labdeck" });
    const area = (await page.locator(".desk-area").boundingBox())!;
    const [x, y] = [area.x + area.width / 2, area.y + area.height / 2];
    await expect(name).toHaveAttribute("aria-pressed", "false");
    await name.click();
    await expect(name).toHaveAttribute("aria-pressed", "true");
    await expect(desk).toHaveAttribute("data-dock-out", "true");
    // Kept, it stays with the pointer over the windows, after a press there and a window opened from it.
    await page.mouse.move(x, y, { steps: 4 });
    await page.mouse.click(x, y);
    const open = await windows(page).count();
    await dock(page).getByRole("button", { name: "서버", exact: true }).click();
    await expect(windows(page)).toHaveCount(open + 1);
    await page.mouse.move(x, y, { steps: 4 });
    await page.waitForTimeout(400);
    await expect(desk).toHaveAttribute("data-dock-out", "true");
    // And when the page is opened again.
    await page.reload();
    await expect(name).toHaveAttribute("aria-pressed", "true");
    await expect(desk).toHaveAttribute("data-dock-out", "true");
    // Pressed again, the name lets it go as the pointer goes.
    await name.click();
    await expect(name).toHaveAttribute("aria-pressed", "false");
    await page.mouse.move(x, y, { steps: 4 });
    await expect(desk).toHaveAttribute("data-dock-out", "false");
  };
  // The trackpad of a touch screen, which has no line at the Dock's edge: there the pointer
  // going out of the page across that edge does not call it out either.
  await desktop(lab, page);
  await check(page);
  const middle = (await page.locator(".desk-area").boundingBox())!;
  await page.mouse.move(4, middle.y + middle.height / 2, { steps: 3 });
  await page.mouse.move(-30, middle.y + middle.height / 2, { steps: 3 });
  await page.waitForTimeout(400);
  await expect(page.locator(".desk")).toHaveAttribute("data-dock-out", "false");
  // A mouse.
  const context = await browser.newContext({ viewport: { width: 1400, height: 900 }, hasTouch: false });
  try {
    const mouse = await context.newPage();
    await lab.signInOneSite(mouse);
    await mouse.goto(`${lab.oneSite}/files`);
    await expect(win(mouse, "파일")).toBeVisible();
    await check(mouse);
  } finally {
    await context.close();
  }
});

test("a phone that unfolds, held upright, is a desktop too:the Dock at the bottom, at the left once the screen lies wider than tall, and a menu bar that fits", async ({ lab, signedIn: _account, browser }) => {
  const context = await browser.newContext({ viewport: { width: 705, height: 935 }, hasTouch: true });
  try {
    const page = await context.newPage();
    await lab.signIn(page);
    await page.goto(`${lab.url}/sessions`);
    await expect(win(page, "터미널")).toBeVisible();
    const desk = page.locator(".desk");
    await expect(desk).toHaveAttribute("data-dock", "bottom");
    await expect(desk).toHaveAttribute("data-dock-out", "false");
    const area = (await page.locator(".desk-area").boundingBox())!;
    expect([Math.round(area.width), Math.round(area.y + area.height)]).toEqual([705, 935]);
    // The bar tells the CPU alone, and nothing of it is past the screen's edge.
    await expect(bar(page).getByRole("button", { name: /^CPU [^·]*$/ })).toBeVisible();
    expect(await bar(page).evaluate((element) => element.scrollWidth <= element.clientWidth)).toBe(true);
    // A window has the sessions as tabs, as on a wider screen: its title bar already names it.
    await win(page, "터미널").getByRole("link", { name: /main/ }).first().click();
    await expect(page.locator(".win .session-tabs")).toBeVisible();
    await expect(page.locator(".win .session-head")).toHaveCount(0);
    // Turned, the Dock is where the screen has more room to give.
    await page.setViewportSize({ width: 935, height: 651 });
    await expect(desk).toHaveAttribute("data-dock", "left");
    await expect.poll(async () => Math.round((await page.locator(".desk-area").boundingBox())!.x)).toBe(0);
    // An edge chosen in settings holds however the screen is held, until it is left to the screen again.
    await dockOut(page);
    await dock(page).getByRole("button", { name: "설정", exact: true }).tap();
    const side = win(page, "설정").getByLabel("Dock 위치");
    await expect(side).toHaveValue("");
    await side.selectOption({ label: "아래" });
    await expect(desk).toHaveAttribute("data-dock", "bottom");
    await page.setViewportSize({ width: 705, height: 935 });
    await side.selectOption({ label: "왼쪽" });
    await expect(desk).toHaveAttribute("data-dock", "left");
    await side.selectOption({ label: "자동" });
    await expect(desk).toHaveAttribute("data-dock", "bottom");
  } finally {
    await context.close();
  }
});

test("a finger moves a window by its bar and by the edge over it, wherever on them it comes down, and takes one out of a zone that way", async ({ lab, signedIn: _account, browser }) => {
  const context = await browser.newContext({ viewport: { width: 705, height: 935 }, hasTouch: true });
  try {
    const page = await context.newPage();
    await lab.signIn(page);
    await page.goto(`${lab.url}/sessions`);
    // With the sessions as tabs under the bar: the bar has something that takes a press on both sides of it.
    await win(page, "터미널").getByRole("link", { name: /main/ }).first().click();
    await expect(page.locator(".win .session-tabs")).toBeVisible();
    const session = windows(page).first();
    const whole = await box(session);
    expect(whole.width).toBe(705);
    /** The size a window that had all of the space comes out at: two thirds of it. */
    const own = [Math.round((whole.width * 2) / 3), Math.round((whole.height * 2) / 3)];
    // Filling the space, it comes out under the finger at the size a window has there, its top edge not pulled down alone.
    await fingerBy(page, whole.x + whole.width / 2, whole.y + 3, 0, 200);
    const loose = await box(session);
    expect([Math.round(loose.y - whole.y), loose.width, loose.height]).toEqual([200, ...own]);
    for (const [index, down] of [-6, 0, 8, 16, 22].entries()) {
      const before = await box(session);
      const way = index % 2 ? -1 : 1;
      await fingerBy(page, before.x + before.width / 2, before.y + down, 40 * way, 30 * way);
      const after = await box(session);
      expect([after.x - before.x, Math.round(after.y - before.y), after.width, after.height], `taken ${down}px from its top`).toEqual([40 * way, 30 * way, ...own]);
    }
    await page.keyboard.press("Control+Alt+ArrowLeft");
    const half = await box(session);
    expect([half.x, half.width, half.height]).toEqual([0, Math.round(whole.width / 2), whole.height]);
    await fingerBy(page, half.x + half.width / 2, half.y + 3, 60, 200);
    const out = await box(session);
    expect([Math.round(out.y - half.y), out.width, out.height]).toEqual([200, ...own]);
  } finally {
    await context.close();
  }
});

test("on a screen too narrow for two windows at their least, the line between them goes as far as a third of it, and a finger takes it from a little way off", async ({ lab, signedIn: _account, browser }) => {
  const context = await browser.newContext({ viewport: { width: 705, height: 935 }, hasTouch: true });
  try {
    const page = await context.newPage();
    await lab.signIn(page);
    await page.goto(`${lab.url}/sessions`);
    const terminal = win(page, "터미널");
    await expect(terminal).toBeVisible();
    await page.keyboard.press("Control+Alt+ArrowLeft");
    await dockOut(page);
    await dock(page).getByRole("button", { name: "파일", exact: true }).tap();
    const files = win(page, /파일/);
    await expect(files).toBeVisible();
    await page.keyboard.press("Control+Alt+ArrowRight");
    const line = (await page.getByRole("separator", { name: "창 사이 경계" }).boundingBox())!;
    const [middle, y] = [line.x + line.width / 2, line.y + line.height / 2];
    expect([(await box(terminal)).width, (await box(files)).width]).toEqual([353, 352]);
    // A narrow finger, 10px to the left of the line.
    await fingerBy(page, middle - 10, y, -200, 0, 8);
    expect([(await box(terminal)).width, (await box(files)).width]).toEqual([235, 470]);
    // And 10px to its right, where it now is.
    await fingerBy(page, 235 + 10, y, 400, 0, 8);
    expect([(await box(terminal)).width, (await box(files)).width]).toEqual([470, 235]);
  } finally {
    await context.close();
  }
});

test("under a finger, which cannot rest on an icon to see its windows, an icon of the Dock lists them at the first press and opens another at the next", async ({ lab, signedIn: page }) => {
  await desktop(lab, page);
  await expect(windows(page)).toHaveCount(1);
  const icon = dock(page).getByRole("button", { name: "터미널", exact: true });
  const list = dock(page).getByRole("menu", { name: "터미널 창" });
  await dockOut(page);
  await icon.tap();
  await expect(list).toBeVisible();
  await expect(windows(page)).toHaveCount(1);
  await icon.tap();
  await expect(windows(page)).toHaveCount(2);
  await expect(list).toBeHidden();
  // With none to list, the first press opens one.
  await dockOut(page);
  await dock(page).getByRole("button", { name: "서버", exact: true }).tap();
  await expect(windows(page)).toHaveCount(3);
  // A press elsewhere puts the list away, and a window in it comes forward.
  await dockOut(page);
  await icon.tap();
  await expect(list).toBeVisible();
  await bar(page).tap({ position: { x: 300, y: 10 } });
  await expect(list).toBeHidden();
  await expect(windows(page)).toHaveCount(3);
});

test("the Dock slides out and in also where less motion is asked for, and waits before it goes, so a pointer passing by does not make it blink", async ({ lab, signedIn: _account, browser }) => {
  const context = await browser.newContext({ viewport: { width: 1400, height: 900 }, hasTouch: false, reducedMotion: "reduce" });
  try {
    const mouse = await context.newPage();
    await lab.signInOneSite(mouse);
    await mouse.goto(`${lab.oneSite}/files`);
    await expect(win(mouse, "파일")).toBeVisible();
    const shelf = mouse.getByRole("navigation", { name: "Dock" });
    const top = async () => (await shelf.boundingBox())!.y;
    await mouse.mouse.move(700, 400);
    await expect.poll(top).toBeGreaterThanOrEqual(900);
    await mouse.mouse.move(700, 899);
    const seen: number[] = [];
    for (let i = 0; i < 12; i++) {
      seen.push(await top());
      await mouse.waitForTimeout(25);
    }
    expect(seen.some((y) => y > 900 - 70 && y < 900 - 5)).toBe(true);
    await expect.poll(top).toBeLessThan(900 - 40);
    // Passed by, it is still there a moment later, and only then goes.
    await mouse.mouse.move(700, 400);
    await mouse.waitForTimeout(100);
    expect(await top()).toBeLessThan(900 - 40);
    await expect.poll(top).toBeGreaterThanOrEqual(900);
  } finally {
    await context.close();
  }
});

test("the Dock stands at the edge chosen in settings, past it until it is called out over the windows, which have the whole width", async ({ lab, signedIn: page, browser }) => {
  await desktop(lab, page, "/settings");
  const screen = page.viewportSize()!;
  const settings = win(page, "설정");
  for (const side of ["왼쪽", "오른쪽"] as const) {
    await settings.getByLabel("Dock 위치").selectOption({ label: side });
    await box(settings);
    const area = (await page.locator(".desk-area").boundingBox())!;
    expect([Math.round(area.x), Math.round(area.width), Math.round(area.y + area.height)]).toEqual([0, screen.width, screen.height]);
    // Called out, it is in the middle of the height below the menu bar, at its edge.
    await dockOut(page);
    const strip = (await dock(page).boundingBox())!;
    expect(Math.abs(strip.y + strip.height / 2 - (area.y + area.height / 2))).toBeLessThan(2);
    if (side === "왼쪽") expect(strip.x).toBeGreaterThanOrEqual(0);
    else expect(strip.x + strip.width).toBeLessThanOrEqual(screen.width);
    // The windows of an application are listed beside its icon, toward the windows.
    const icon = (await dock(page).getByRole("button", { name: "설정", exact: true }).boundingBox())!;
    const list = (await (await windowsOf(page, "설정")).boundingBox())!;
    if (side === "왼쪽") expect(list.x).toBeGreaterThanOrEqual(icon.x + icon.width);
    else expect(list.x + list.width).toBeLessThanOrEqual(icon.x);
    expect(list.y).toBeLessThan(icon.y + icon.height);
    expect(list.y + list.height).toBeGreaterThan(icon.y);
    await page.keyboard.press("Escape");
    await page.mouse.click(area.x + area.width / 2, area.y + 4);
  }
  // Each device keeps its own: a reload finds it where it was chosen.
  await page.reload();
  await expect(page.locator(".desk")).toHaveAttribute("data-dock", "right");

  // With a mouse the windows have the whole width, and while a window lies where the Dock stands,
  // the Dock comes out while the pointer is at its edge or goes out of the page across it.
  const context = await browser.newContext({ viewport: { width: 1400, height: 900 }, hasTouch: false });
  try {
    const mouse = await context.newPage();
    await lab.signInOneSite(mouse);
    await mouse.goto(`${lab.oneSite}/settings`);
    await win(mouse, "설정").getByLabel("Dock 위치").selectOption({ label: "왼쪽" });
    // The account's windows are as the other device left them: the window is made to fill the
    // space, so that it lies where the Dock stands at either side.
    if ((await win(mouse, "설정").getAttribute("data-full")) !== "true") await win(mouse, "설정").getByRole("button", { name: "최대화" }).click();
    await expect(win(mouse, "설정")).toHaveAttribute("data-full", "true");
    await mouse.mouse.move(700, 400);
    const shelf = mouse.getByRole("navigation", { name: "Dock" });
    const right = async () => ((box) => box.x + box.width)((await shelf.boundingBox())!);
    await expect.poll(right).toBeLessThanOrEqual(0);
    await expect.poll(async () => ((box) => [Math.round(box.x), Math.round(box.width)])((await mouse.locator(".desk-area").boundingBox())!)).toEqual([0, 1400]);
    await mouse.mouse.move(0, 450);
    await expect.poll(right).toBeGreaterThan(40);
    await mouse.mouse.move(700, 400);
    await expect.poll(right).toBeLessThanOrEqual(0);
    await mouse.mouse.move(-30, 450, { steps: 3 });
    await expect.poll(right).toBeGreaterThan(40);
    await mouse.mouse.move(700, 400);
    await expect.poll(right).toBeLessThanOrEqual(0);

    await win(mouse, "설정").getByLabel("Dock 위치").selectOption({ label: "오른쪽" });
    const left = async () => (await shelf.boundingBox())!.x;
    await expect.poll(left).toBeGreaterThanOrEqual(1400);
    await mouse.mouse.move(1399, 450);
    await expect.poll(left).toBeLessThan(1400 - 40);
    await mouse.mouse.move(700, 400);
    await expect.poll(left).toBeGreaterThanOrEqual(1400);
  } finally {
    await context.close();
  }
});

test("the menu bar is a line of its own along the top, and a window's bar has only its buttons and its title", async ({ lab, signedIn: page }) => {
  await desktop(lab, page);
  const term = win(page, "터미널");
  const placed = await box(term);
  await expect(bar(page)).toHaveCount(1);
  await expect(term.getByRole("banner", { name: "메뉴 막대" })).toHaveCount(0);
  const top = (await bar(page).boundingBox())!;
  expect(top.y).toBe(0);
  expect(placed.y).toBeGreaterThanOrEqual(top.y + top.height - 1);
  // It stays there with no window left.
  await shut(page);
  await expect(windows(page)).toHaveCount(0);
  await expect(bar(page)).toBeVisible();
  expect((await bar(page).boundingBox())!.y).toBe(0);
});

test("the menu bar takes the whole screen from the browser's bars and gives it back", async ({ lab, signedIn: page }) => {
  await desktop(lab, page);
  const screen = bar(page).getByRole("button", { name: "전체 화면", exact: true });
  await expect(screen).toHaveAttribute("aria-pressed", "false");
  await screen.click();
  await expect.poll(() => page.evaluate(() => document.fullscreenElement === document.documentElement)).toBe(true);
  await expect(screen).toHaveAttribute("aria-pressed", "true");
  // The menu bar is still the top line, and the windows are where they were.
  expect((await bar(page).boundingBox())!.y).toBe(0);
  await expect(win(page, "터미널")).toBeVisible();
  await screen.click();
  await expect.poll(() => page.evaluate(() => document.fullscreenElement)).toBeNull();
  await expect(screen).toHaveAttribute("aria-pressed", "false");
});

test("the reader is no part of what is reviewed: search does not find it as a document", async ({ lab, signedIn: page }) => {
  const server = createServer((_request, response) => response.end("<h1>reader</h1>"));
  const pages = createServer((_request, response) => response.end("<h1>pages</h1>"));
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
  await new Promise<void>((done) => pages.listen(0, "127.0.0.1", done));
  try {
    lab.review(300, "sunlight", (server.address() as AddressInfo).port);
    lab.review(100, "html-mcp", (pages.address() as AddressInfo).port);
    await desktop(lab, page);
    await page.keyboard.press("Control+Alt+KeyK");
    const search = page.getByRole("dialog", { name: "검색" });
    await search.getByRole("combobox").fill("html-mcp");
    await expect(search.getByRole("option", { name: /html-mcp/ })).toHaveCount(1);
    await search.getByRole("combobox").fill("Sunlight");
    await expect(search.getByRole("option")).toHaveCount(0);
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

test("the server screen in a window fills the window's body, its panels at least 330px wide", async ({ lab, signedIn: page }) => {
  lab.cpu(100, 100, 800);
  lab.proc("meminfo", `MemTotal: ${8 * 1024 * 1024} kB\nMemAvailable: ${2 * 1024 * 1024} kB\n`);
  lab.proc("loadavg", "1.50 2.25 3.00 1/200 4242\n");
  lab.gpus("0, GPU-aaa, NVIDIA GeForce RTX 2080 Ti, 37, 1024, 11264, 61\n");
  await desktop(lab, page, "/machine");
  const server = win(page, "서버");
  await expect(server.getByRole("region", { name: "사용량" })).toBeVisible();
  await fill(page);
  for (const width of [1400, 960]) {
    await page.setViewportSize({ width, height: 900 });
    await expect
      .poll(() =>
        server.evaluate((element) => {
          const body = element.querySelector<HTMLElement>(".win-body")!.getBoundingClientRect().width;
          const shown = element.querySelector<HTMLElement>(".tool.machine")!.getBoundingClientRect().width;
          const panels = [...element.querySelectorAll<HTMLElement>(".machine-grid > *")].map((one) => one.getBoundingClientRect().width);
          return { fills: Math.abs(shown - body) <= 1, narrowest: Math.round(Math.min(...panels)) >= 330 };
        }),
        { message: `${width}` },
      )
      .toEqual({ fills: true, narrowest: true });
  }
});

test.describe("with a mouse alone", () => {
  test.use({ hasTouch: false });

  test("the title bar of a full window comes down above the tabs, waiting or pinned, and not over them", async ({ lab, signedIn: page }) => {
    await desktop(lab, page, "/s/main?view=term");
    const termWin = win(page, "main");
    const area = (await page.locator(".desk-area").boundingBox())!;
    const x = area.x + area.width / 2;
    await expect(termWin.getByTestId("terminal")).toHaveAttribute("data-rows", /\d+/);
    await page.mouse.move(x, area.y + area.height / 2);
    await fill(page);
    await page.waitForTimeout(400);
    const rows = await termWin.getByTestId("terminal").getAttribute("data-rows");
    const tab = termWin.locator(".session-tabs .session-tab").first();
    const settled = () => expect.poll(() => termWin.evaluate((el) => el.getAnimations({ subtree: true }).filter((a) => a instanceof CSSTransition).length)).toBe(0);
    for (const pinned of [false, true]) {
      await page.mouse.move(x, area.y + 2);
      await expect(termWin).toHaveAttribute("data-bar-shown", "true");
      await settled();
      const bar = (await termWin.locator(".win-bar").boundingBox())!;
      const at = (await tab.boundingBox())!;
      expect(at.y).toBeGreaterThanOrEqual(bar.y + bar.height - 1);
      const middle = { x: at.x + at.width / 2, y: at.y + at.height / 2 };
      expect(await page.evaluate(({ x, y }) => document.elementFromPoint(x, y)?.closest(".session-tab") !== null, middle)).toBe(true);
      // From the bar to the tab: both stay while the pointer is on the tabs.
      await page.mouse.move(middle.x, bar.y + 16);
      await page.mouse.move(middle.x, middle.y, { steps: 4 });
      await page.waitForTimeout(700);
      await expect(termWin).toHaveAttribute("data-bar-shown", "true");
      if (!pinned) await termWin.locator(".tabs-pin").click();
      await page.mouse.move(x, area.y + area.height / 2);
      await expect(termWin).toHaveAttribute("data-bar-shown", "false");
      await settled();
      if (!pinned) await page.waitForTimeout(300);
      else expect((await tab.boundingBox())!.y).toBeLessThan(area.y + 32);
    }
    expect(Number(await termWin.getByTestId("terminal").getAttribute("data-rows"))).toBeLessThanOrEqual(Number(rows));
  });
});

test("a full window hides its title bar, reveals it on top-edge hover without reflowing the terminal, and hides it again", async ({ lab, signedIn: page }) => {
  await desktop(lab, page, "/s/main?view=term");
  const termWin = win(page, "main");
  const term = termWin.getByTestId("terminal");
  await expect(term).toHaveAttribute("data-rows", /\d+/);

  // Non-full window is unchanged: body sits under the 32px bar.
  await expect(termWin).toHaveAttribute("data-full", "false");
  const nonFullWin = await box(termWin);
  const nonFullBar = (await termWin.locator(".win-bar").boundingBox())!;
  const nonFullBody = (await termWin.locator(".win-body").boundingBox())!;
  expect(Math.round(nonFullBody.y - nonFullWin.y)).toBeGreaterThanOrEqual(30);
  expect(Math.round(nonFullBar.height)).toBe(32);

  // Move pointer away from top edge and make the window full.
  const area = (await page.locator(".desk-area").boundingBox())!;
  await page.mouse.move(area.x + area.width / 2, area.y + area.height / 2);
  await fill(page);
  await expect(termWin).toHaveAttribute("data-full", "true");
  await expect(termWin).toHaveAttribute("data-bar-shown", "false");
  await expect.poll(() => termWin.evaluate((el) => el.getAnimations().length)).toBe(0);

  // Content fills the whole window height; labdeck's menu bar and the terminal's own row stay visible.
  const fullWin = await box(termWin);
  const fullBody = (await termWin.locator(".win-body").boundingBox())!;
  expect(Math.round(fullBody.y)).toBe(Math.round(fullWin.y));
  expect(Math.round(fullBody.height)).toBe(Math.round(fullWin.height));
  await expect(bar(page)).toBeVisible();
  await expect(termWin.locator(".session-head, .session-tabs, .pane-rows").first()).toBeVisible();

  // Wait for terminal fit after becoming full, then record its rows and cols.
  await page.waitForTimeout(300);
  const rowsBefore = await term.getAttribute("data-rows");
  const colsBefore = await term.getAttribute("data-cols");

  // Brief brush across the top edge (< 150 ms) does not reveal the bar.
  await page.mouse.move(area.x + area.width / 2, area.y + 2);
  await page.waitForTimeout(50);
  await page.mouse.move(area.x + area.width / 2, area.y + 200);
  await page.waitForTimeout(200);
  await expect(termWin).toHaveAttribute("data-bar-shown", "false");

  // Resting at the top edge slides the bar down over the content without resizing the body or terminal.
  await page.mouse.move(area.x + area.width / 2, area.y + 2);
  await expect(termWin).toHaveAttribute("data-bar-shown", "true");
  await expect.poll(() => termWin.locator(".win-bar").evaluate((el) => el.getAnimations().length)).toBe(0);
  const shownBar = (await termWin.locator(".win-bar").boundingBox())!;
  expect(Math.round(shownBar.y)).toBe(Math.round(area.y));
  const bodyWhileShown = (await termWin.locator(".win-body").boundingBox())!;
  expect(Math.round(bodyWhileShown.height)).toBe(Math.round(fullBody.height));
  await page.waitForTimeout(250);
  expect(await term.getAttribute("data-rows")).toBe(rowsBefore);
  expect(await term.getAttribute("data-cols")).toBe(colsBefore);

  // Moving the pointer into the bar keeps it open; leaving slides it away again without reflowing.
  await page.mouse.move(shownBar.x + shownBar.width / 2, shownBar.y + shownBar.height / 2);
  await page.waitForTimeout(500);
  await expect(termWin).toHaveAttribute("data-bar-shown", "true");
  await page.mouse.move(area.x + area.width / 2, area.y + 250);
  await expect(termWin).toHaveAttribute("data-bar-shown", "false");
  await page.waitForTimeout(250);
  expect(await term.getAttribute("data-rows")).toBe(rowsBefore);
  expect(await term.getAttribute("data-cols")).toBe(colsBefore);
});

test("on touch, tapping the top handle or pulling down from the top edge shows a full window's bar for 3 s", async ({ lab, signedIn: page }) => {
  await desktop(lab, page);
  const today = win(page, "터미널");
  const area = (await page.locator(".desk-area").boundingBox())!;
  await page.mouse.move(area.x + area.width / 2, area.y + area.height / 2);
  await fill(page);
  await expect(today).toHaveAttribute("data-full", "true");
  await expect(today).toHaveAttribute("data-bar-shown", "false");
  await box(today);

  // Tap on the slim top handle shows the bar for 3 s.
  const handle = (await today.locator(".win-bar-handle").boundingBox())!;
  await fingerBy(page, handle.x + handle.width / 2, handle.y + handle.height / 2, 0, 0, 4);
  await expect(today).toHaveAttribute("data-bar-shown", "true");
  await page.waitForTimeout(1500);
  await expect(today).toHaveAttribute("data-bar-shown", "true");
  await expect(today).toHaveAttribute("data-bar-shown", "false", { timeout: 3000 });

  // Short drag down from the top edge also shows the bar for 3 s.
  await fingerBy(page, area.x + area.width / 2, area.y + 3, 0, 32, 4);
  await expect(today).toHaveAttribute("data-bar-shown", "true");
  await expect(today).toHaveAttribute("data-bar-shown", "false", { timeout: 4500 });
});

test("keyboard users can reach and operate a full window's hidden bar buttons, and reduced motion is honoured", async ({ lab, signedIn: page }) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await desktop(lab, page);
  const today = win(page, "터미널");
  const area = (await page.locator(".desk-area").boundingBox())!;
  await page.mouse.move(area.x + area.width / 2, area.y + area.height / 2);
  await fill(page);
  await expect(today).toHaveAttribute("data-full", "true");
  await expect(today).toHaveAttribute("data-bar-shown", "false");

  // Reduced motion turns off the bar's slide transition.
  const duration = await today.locator(".win-bar").evaluate((el) => getComputedStyle(el).transitionDuration);
  expect(duration).toBe("0s");

  // Focusing a button inside the hidden bar slides it in and keeps it open until focus leaves.
  const closeBtn = today.locator(".win-lights .close");
  await closeBtn.focus();
  await expect(today).toHaveAttribute("data-bar-shown", "true");
  await page.waitForTimeout(600);
  await expect(today).toHaveAttribute("data-bar-shown", "true");
  await closeBtn.evaluate((el) => (el as HTMLElement).blur());
  await expect(today).toHaveAttribute("data-bar-shown", "false");

  // Focusing the full button and activating with Enter exits full mode.
  const fullBtn = today.locator(".win-lights .full");
  await fullBtn.focus();
  await expect(today).toHaveAttribute("data-bar-shown", "true");
  await page.keyboard.press("Enter");
  await expect(today).toHaveAttribute("data-full", "false");
});

test("a full window reaches the screen's bottom edge past an iPad's home bar, whichever side the Dock is on", async ({ lab, signedIn: page }) => {
  const session = await page.context().newCDPSession(page);
  await session.send("Emulation.setSafeAreaInsetsOverride", { insets: { top: 32, bottom: 20 } });
  await desktop(lab, page);
  await fill(page);
  await expect(windows(page).first()).toHaveAttribute("data-full", "true");
  for (const side of ["bottom", "left", "right"]) {
    await page.evaluate((side) => {
      localStorage.setItem("labdeck.dock", JSON.stringify(side));
      window.dispatchEvent(new Event("labdeck:dock"));
    }, side);
    await expect(page.locator(".desk")).toHaveAttribute("data-dock", side);
    await expect.poll(async () => { const at = (await windows(page).first().boundingBox())!; return at.y + at.height; }).toBe(page.viewportSize()!.height);
  }
});

test("the menu bar stands under the band an iPad draws below its status bar, however the app is told of the bar", async ({ lab, signedIn: page }) => {
  const session = await page.context().newCDPSession(page);
  const told = (top: number) => session.send("Emulation.setSafeAreaInsetsOverride", { insets: { top, bottom: 20 } });
  const barAt = async () => (await bar(page).boundingBox())!.y;
  const height = page.viewportSize()!.height;

  // A browser's own page, with nothing of the device's over it.
  await desktop(lab, page);
  await fill(page);
  expect(await barAt()).toBe(0);

  // The page lies under the status bar and is told of its 32 px: the band reaches to 60, and
  // the names in the bar begin under it.
  await told(32);
  await expect.poll(barAt).toBe(54);
  await expect.poll(async () => { const at = (await windows(page).first().boundingBox())!; return [at.y, at.y + at.height]; }).toEqual([82, height]);
  const letters = await bar(page).getByRole("button", { name: "labdeck" }).evaluate((el) => {
    const range = document.createRange();
    range.selectNodeContents(el);
    const at = range.getBoundingClientRect();
    const pen = document.createElement("canvas").getContext("2d")!;
    pen.font = getComputedStyle(el).font;
    const m = pen.measureText("l");
    // The line's middle is the middle of the font's own box; the letter's top is its height over the baseline.
    return at.top + (at.height - m.fontBoundingBoxAscent - m.fontBoundingBoxDescent) / 2 + m.fontBoundingBoxAscent - m.actualBoundingBoxAscent;
  });
  expect(letters).toBeGreaterThanOrEqual(60);

  // From the home screen the iPad may lay the page under a solid status bar and tell it of none:
  // there is no band then, and the bar begins where the page does.
  await page.addInitScript(() => Object.defineProperty(navigator, "standalone", { value: true }));
  await page.reload();
  await expect.poll(barAt).toBe(54);
  await told(0);
  await expect.poll(barAt).toBe(0);
});

test("the title bar of full windows is kept by its pin, in room of its own, until it is let go", async ({ lab, signedIn: page }) => {
  await desktop(lab, page, "/s/main?view=term");
  const termWin = win(page, "main");
  const term = termWin.getByTestId("terminal");
  const area = (await page.locator(".desk-area").boundingBox())!;
  const away = () => page.mouse.move(area.x + area.width / 2, area.y + area.height / 2);
  const pin = termWin.getByRole("button", { name: "제목 막대 고정" });
  const body = async () => { const at = (await termWin.locator(".win-body").boundingBox())!; return [at.y, at.y + at.height].map(Math.round); };
  const screen = async () => { const at = (await term.boundingBox())!; return Math.round(at.y + at.height); };
  const [top, bottom] = [Math.round(area.y), Math.round(area.y + area.height)];

  // Only a window that hides its bar has the pin.
  await expect(term).toHaveAttribute("data-rows", /\d+/);
  await expect(pin).toHaveCount(0);
  await away();
  await fill(page);
  await expect(termWin).toHaveAttribute("data-bar-shown", "false");
  await expect.poll(body).toEqual([top, bottom]);
  await page.waitForTimeout(400);
  const rows = Number(await term.getAttribute("data-rows"));
  const end = await screen();

  // A finger calls the bar and presses the pin: what the window shows gives up the bar's room, and
  // its last line stays where it was.
  const handle = (await termWin.locator(".win-bar-handle").boundingBox())!;
  await fingerBy(page, handle.x + handle.width / 2, handle.y + handle.height / 2, 0, 0, 4);
  await expect(termWin).toHaveAttribute("data-bar-shown", "true");
  await expect.poll(() => termWin.locator(".win-bar").evaluate((el) => el.getAnimations().length)).toBe(0);
  const at = (await pin.boundingBox())!;
  await fingerBy(page, at.x + at.width / 2, at.y + at.height / 2, 0, 0, 4);
  await expect(pin).toHaveAttribute("aria-pressed", "true");
  const kept = async () => {
    await expect.poll(body).toEqual([top + 32, bottom]);
    await expect.poll(screen).toBe(end);
    await expect.poll(async () => Number(await term.getAttribute("data-rows"))).toBeLessThan(rows);
    expect(Math.round((await termWin.locator(".win-bar").boundingBox())!.y)).toBe(top);
    await expect(termWin.locator(".win-bar-handle")).toHaveCount(0);
  };
  await kept();
  // Longer than the bar stays when it is only called.
  await page.waitForTimeout(3500);
  await kept();

  // Showing all windows at once does not change the size of what is in it.
  const size = () => termWin.locator(".win-body").evaluate((el) => (el as HTMLElement).offsetHeight);
  const before = await size();
  await page.keyboard.press("Control+Alt+ArrowUp");
  await expect(page.locator(".desk-area")).toHaveAttribute("data-overview", "true");
  expect(await page.locator(".win-body").first().evaluate((el) => (el as HTMLElement).offsetHeight)).toBe(before);
  await page.keyboard.press("Control+Alt+ArrowUp");
  await kept();

  // The choice is this device's: it is there after the page is loaded again. The keyboard in the
  // bar moves nothing.
  await page.reload();
  await kept();
  await pin.focus();
  await page.keyboard.press("Shift+Tab");
  await kept();
  await termWin.locator(".win-lights .full").click();
  await expect(termWin).toHaveAttribute("data-full", "false");
  await expect(pin).toHaveCount(0);
  await fill(page);
  await kept();

  await pin.click();
  await away();
  await expect(termWin).toHaveAttribute("data-bar-shown", "false");
  await expect.poll(body).toEqual([top, bottom]);
  await expect.poll(async () => Number(await term.getAttribute("data-rows"))).toBe(rows);
  await expect(termWin.locator(".win-bar-handle")).toBeVisible();
});

test("in the Mac's own look the wallpaper shows through windows and bars", async ({ lab, signedIn: page }) => {
  await desktop(lab, page, "/files");
  const files = windows(page).first();
  const glass = files.locator(".win-glass");
  const behind = (what: Locator) => what.evaluate((element) => getComputedStyle(element).backdropFilter);
  // labdeck's own look has none of it.
  await expect(glass).toBeHidden();
  expect(await behind(bar(page))).toBe("none");

  await page.evaluate(() => localStorage.setItem("labdeck.design", '"raw"'));
  await page.reload();
  await expect(glass).toBeVisible();
  expect(await behind(bar(page))).toContain("blur");
  expect(await files.evaluate((element) => getComputedStyle(element).backgroundColor)).toBe("rgba(0, 0, 0, 0)");
  await expect(glass.locator("[data-wallpaper]")).toHaveAttribute("data-wallpaper", "dusk");

  // The copy of the wallpaper stays where the wallpaper is while the window moves over it.
  const copy = async () => {
    await expect.poll(() => files.evaluate((element) => element.getAnimations({ subtree: true }).length)).toBe(0);
    return (await glass.locator("[data-wallpaper]").boundingBox())!;
  };
  await dragBy(page, files.locator(".win-size.bottom-right"), -400, -300);
  const [was, from] = [await copy(), await box(files)];
  await dragBy(page, files.locator(".win-title"), 150, 90);
  const [now, to] = [await copy(), await box(files)];
  expect(Math.round(to.x - from.x)).toBeGreaterThan(50);
  expect([Math.round(now.x - was.x), Math.round(now.y - was.y)]).toEqual([0, 0]);

  // A menu of the bar opens over the windows.
  await bar(page).getByRole("button", { name: "창", exact: true }).click();
  const menu = bar(page).getByRole("menu").first();
  await expect(menu).toBeVisible();
  expect(await menu.evaluate((element) => {
    const at = element.getBoundingClientRect();
    return element.contains(document.elementFromPoint(at.x + at.width / 2, at.y + at.height - 8));
  })).toBe(true);
  await page.keyboard.press("Escape");

  // A window that lies wholly under another has no copy to draw.
  await dockOut(page);
  await dock(page).getByRole("button", { name: "서버" }).click();
  await fill(page);
  await expect(files).toHaveAttribute("data-covered", "true");
  await expect(glass).toHaveCount(0);

  // A device that asks for less transparency gets none.
  const less = await page.context().newCDPSession(page);
  await less.send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-reduced-transparency", value: "reduce" }] });
  await expect.poll(() => behind(bar(page))).toBe("none");
});

test.describe("a terminal in the Mac's own look", () => {
  // Chromium tells a canvas a size that leaves the pixel ratio it pretends to have out.
  test.use({ deviceScaleFactor: 1 });
  for (const renderer of ["dom", "webgl"])
    test(`its own ground is glass, and its colours are not, ${renderer}`, async ({ lab, signedIn: page }) => {
      await page.addInitScript((renderer) => {
        localStorage.setItem("labdeck.terminal-renderer", JSON.stringify(renderer));
        localStorage.setItem("labdeck.theme", '"light"');
        if (!localStorage.getItem("labdeck.design")) localStorage.setItem("labdeck.design", '"raw"');
        // Kept after it is shown, so that it can be read below.
        const context = HTMLCanvasElement.prototype.getContext;
        HTMLCanvasElement.prototype.getContext = function (this: HTMLCanvasElement, kind: string, options?: object) {
          return context.call(this, kind, kind === "webgl2" ? { ...options, preserveDrawingBuffer: true } : options);
        } as typeof context;
      }, renderer);
      await desktop(lab, page, "/s/main?view=term");
      const host = page.locator(".term-host");
      await expect(host).toHaveAttribute("data-renderer", renderer);
      lab.tmux("send-keys", "-t", "main:0.0", `clear; printf '\\033[2mmmmmmmmm\\033[0m\\n\\033[7m        \\033[0m\\n\\033[42m        \\033[0m\\n'`, "Enter");
      await expect.poll(() => lab.screen("main:0.0")).toMatch(/^mmmmmmmm\n/);

      const term = page.locator(".win .term");
      const ground = () => term.evaluate((element) => getComputedStyle(element).backgroundColor);
      expect(await ground()).toMatch(/\/ 0\.\d+\)$/);
      // Thin enough for the wallpaper to be seen, in a dark theme too.
      const thickness = async () => Number(/\/ (0\.\d+)\)$/.exec(await ground())?.[1]);
      expect(await thickness()).toBeLessThan(0.4);
      await page.evaluate(() => (document.documentElement.dataset.theme = document.documentElement.dataset.term = "dark"));
      expect(await thickness()).toBeLessThan(0.4);
      await page.evaluate(() => (document.documentElement.dataset.theme = document.documentElement.dataset.term = "light"));
      /** How much of a row's first eight cells is opaque, and of the last cell of the screen. */
      const opaque = () =>
        host.evaluate((element) => {
          const canvas = [...element.querySelectorAll("canvas")].find((one) => one.getContext("webgl2"))!;
          const flat = document.createElement("canvas");
          [flat.width, flat.height] = [canvas.width, canvas.height];
          const pen = flat.getContext("2d")!;
          pen.drawImage(canvas, 0, 0);
          const { rows } = (element as HTMLElement & { labdeckView(): { rows: string[] } }).labdeckView();
          const [cols, high] = [Number((element.closest("[data-cols]") as HTMLElement).dataset.cols), canvas.height / rows.length];
          const share = (x: number, y: number, w: number) => {
            const { data } = pen.getImageData(Math.ceil((x * canvas.width) / cols), Math.ceil(y * high), Math.floor((w * canvas.width) / cols), Math.floor(high) - 1);
            let full = 0;
            for (let at = 3; at < data.length; at += 4) full += data[at] > 200 ? 1 : 0;
            return Math.round((full / (data.length / 4)) * 100);
          };
          return { faint: share(0, 0, 8), reversed: share(0, 1, 8), green: share(0, 2, 8), empty: share(cols - 1, rows.length - 1, 1) };
        });
      const own = (what: string) => host.locator(what).first().evaluate((element) => getComputedStyle(element).backgroundColor);
      if (renderer === "webgl") {
        await expect.poll(opaque).toMatchObject({ reversed: 100, green: 100, empty: 0 });
        expect((await opaque()).faint).toBeLessThan(60);
        // What was there is gone when the screen is cleared.
        lab.tmux("send-keys", "-t", "main:0.0", "clear", "Enter");
        await expect.poll(opaque).toMatchObject({ green: 0, empty: 0 });
      } else {
        expect(await own(".xterm-viewport")).toBe("rgba(0, 0, 0, 0)");
      }

      // In labdeck's own look the terminal has its ground again, without being opened anew.
      await page.keyboard.press("Control+Alt+ArrowLeft");
      await dockOut(page);
      await dock(page).getByRole("button", { name: "설정" }).click();
      await win(page, "설정").getByLabel("디자인").selectOption("labdeck");
      expect(await ground()).toBe("rgb(255, 255, 255)");
      if (renderer === "webgl") await expect.poll(opaque).toMatchObject({ faint: 100, empty: 100 });
      else await expect.poll(() => own(".xterm-viewport")).toBe("rgb(255, 255, 255)");
    });
});

test("windows left on a larger screen are within reach on this one, and fill the larger one again", async ({ lab, signedIn: page }) => {
  const small = page.viewportSize()!;
  const large = { width: 1920, height: 1080 };
  await page.setViewportSize(large);
  const plain = { path: "/settings", x: 0, y: 0, w: 700, h: 500, min: false, full: false, space: 0 };
  // One in the corner of the large screen, one in the right half of it, and one that has all of it.
  const all = { x: 0, y: 0, w: large.width, h: large.height };
  const kept = { windows: [{ ...plain, id: 1, path: "/machine", x: 1300, y: 850 }, { ...plain, id: 2, path: "/files", zone: "right" }, { ...plain, id: 3, ...all }], next: 4 };
  await page.request.put(`${lab.url}/api/desk`, { headers: await keyHeader(page), data: { desk: kept } });
  await desktop(lab, page, "/");
  await expect(windows(page)).toHaveCount(3);
  const whole = (await page.locator(".desk-area").boundingBox())!;
  const mine = (id: number) => page.locator(`[data-win-id="${id}"]`);
  await page.goto("about:blank");
  await page.setViewportSize(small);

  await desktop(lab, page, "/");
  await expect(windows(page)).toHaveCount(3);
  const area = (await page.locator(".desk-area").boundingBox())!;
  await expect.poll(async () => (await box(mine(1))).x).toBeLessThan(area.width);
  expect((await box(mine(1))).y).toBeLessThan(area.y + area.height);
  const half = await box(mine(2));
  expect(half.x + half.width).toBeCloseTo(area.width, 0);
  expect((await box(mine(3))).width).toBeCloseTo(area.width, 0);
  await page.goto("about:blank");
  await page.setViewportSize(large);

  await desktop(lab, page, "/");
  await expect.poll(async () => (await box(mine(3))).width).toBeCloseTo(whole.width, 0);
});

test("the page keeps its height while it is zoomed with two fingers", async ({ lab, signedIn: page, browserName }) => {
  test.skip(browserName !== "chromium", "the zoom is set through Chromium");
  await desktop(lab, page);
  const height = () => page.locator(".desk").evaluate((element) => element.clientHeight);
  const before = await height();
  const session = await page.context().newCDPSession(page);
  await session.send("Emulation.setPageScaleFactor", { pageScaleFactor: 2 });
  await expect.poll(() => page.evaluate(() => window.visualViewport!.scale)).toBeCloseTo(2, 1);
  await page.waitForTimeout(300);
  expect(Math.abs((await height()) - before)).toBeLessThan(3);
});

test("a window that fills the screen is whole among all windows, and covers no other", async ({ lab, signedIn: page }) => {
  const win = { path: "/settings", x: 0, y: 0, w: 700, h: 500, min: false, space: 0 };
  const kept = { windows: [{ ...win, id: 1, full: true }, { ...win, id: 2, full: false }, { ...win, id: 3, full: true }], next: 4 };
  await page.request.put(`${lab.url}/api/desk`, { headers: await keyHeader(page), data: { desk: kept } });
  await desktop(lab, page, "/");
  await expect(windows(page)).toHaveCount(3);
  await bar(page).getByRole("button", { name: "모든 창" }).click();
  await page.waitForTimeout(600);
  const boxes = await windows(page).evaluateAll((found) => found.map((one) => one.getBoundingClientRect().toJSON() as DOMRect));
  const [first, second, third] = boxes;
  for (const one of boxes) expect(one.bottom).toBeLessThanOrEqual(page.viewportSize()!.height);
  expect(first.right).toBeLessThanOrEqual(second.left);
  expect(first.bottom).toBeLessThanOrEqual(third.top);
});

test("what leads to another application opens beside the window it was pressed in", async ({ lab, signedIn: page }) => {
  await desktop(lab, page, "/s/main?view=term");
  const terminal = win(page, "main");
  await expect(terminal.locator(".term-host[data-renderer]")).toBeVisible();
  await terminal.locator(".term-host").evaluate((host) => ((host as HTMLElement & { kept?: boolean }).kept = true));
  await terminal.getByRole("button", { name: "세션 메뉴" }).click();
  await page.getByRole("button", { name: "이 pane의 폴더 열기" }).click();
  await expect(windows(page)).toHaveCount(2);
  await expect(win(page, /파일/)).toHaveAttribute("data-front", "true");
  await shut(page);
  await expect(windows(page)).toHaveCount(1);
  // The terminal is the one it was, and its menu is closed.
  expect(await terminal.locator(".term-host").evaluate((host) => (host as HTMLElement & { kept?: boolean }).kept)).toBe(true);
  await expect(page.getByRole("button", { name: "이 pane의 폴더 열기" })).toHaveCount(0);
  // Within an application a window still goes from place to place.
  await terminal.getByRole("link", { name: "세션 목록" }).click();
  await expect(windows(page)).toHaveCount(1);
});

test("a window whose screen cannot be shown says so, and the others go on", async ({ lab, signedIn: page }) => {
  await page.goto(`${lab.url}/api/desk`);
  await page.evaluate(() => localStorage.setItem("labdeck.layout", '"desktop"'));
  await page.goto(`${lab.url}/s/main?view=term`);
  await expect(page.locator(".term-host[data-renderer]")).toBeVisible();
  let broken = true;
  await page.route(/\/assets\/Machine-[^/]*\.js/, (route) => (broken ? route.abort() : route.continue()));
  // The page loads itself once more for a part that does not come, as after an update.
  await page.goto(`${lab.url}/machine`);
  const failed = page.getByRole("alert").filter({ hasText: "이 화면을 보여 주지 못했습니다" });
  await expect(failed).toBeVisible({ timeout: 15_000 });
  await expect(page.locator(".term-host[data-renderer]")).toBeAttached();
  await expect(page.getByTestId("window")).toHaveCount(2);
  broken = false;
  await failed.getByRole("button", { name: /다시 열기|labdeck 새로 고침/ }).last().click();
  await expect(page.getByText("CPU").first()).toBeVisible();
  await expect(failed).toHaveCount(0);
});

test("a reload right after a window went elsewhere finds it there, also when its last save did not come through", async ({ lab, signedIn: page }) => {
  lab.tmux("new-session", "-d", "-s", "other", "-x", "100", "-y", "30", "/bin/sh");
  await page.goto(`${lab.url}/api/desk`);
  await page.evaluate(() => localStorage.setItem("labdeck.layout", '"desktop"'));
  await page.goto(`${lab.url}/s/main`);
  await expect(page.getByTestId("window")).toHaveCount(1);
  await expect.poll(() => page.evaluate(() => fetch("/api/desk", { headers: { "x-labdeck-key": JSON.parse(localStorage.getItem("labdeck.device-key") ?? '""') } }).then((r) => r.text()))).toContain("/s/main");
  await page.route(/\/api\/desk$/, (route) => (route.request().method() === "PUT" ? route.abort() : route.continue()));
  await page.locator(".session-tabs").getByRole("tab", { name: "other" }).dispatchEvent("click");
  await expect(page).toHaveURL(/\/s\/other$/);
  await page.reload();
  await expect(page.getByRole("dialog", { name: "other" })).toBeVisible();
  await expect(page.getByTestId("window")).toHaveCount(1);
  // The server is told once it can be.
  await page.unroute(/\/api\/desk$/);
  await expect.poll(() => page.evaluate(() => fetch("/api/desk", { headers: { "x-labdeck-key": JSON.parse(localStorage.getItem("labdeck.device-key") ?? '""') } }).then((r) => r.text())), { timeout: 15_000 }).toContain("/s/other");
});
