import type { Page, ViewportSize } from "@playwright/test";
import { expect, PASSWORD, test } from "./fixtures";

/** Where signing in leads: on a wide screen the desktop, whose bare address is the wallpaper
 *  alone; on a phone the sessions. */
const landed = (page: Page, viewport: ViewportSize | null) =>
  (viewport?.width ?? 0) >= 600 ? page.getByRole("banner", { name: "메뉴 막대" }) : page.getByRole("heading", { name: "세션" });

test("first visit asks for a setup code, then the password signs in", async ({ lab, page, viewport }) => {
  await page.goto(lab.url);
  await expect(page).toHaveURL(/\/login$/);
  await expect(page.getByText("labdeck setup-code", { exact: true })).toBeVisible();
  await page.getByText("명령을 찾을 수 없나요?").click();
  await expect(page.getByText("~/.local/bin/labdeck setup-code", { exact: true })).toBeVisible();
  await page.getByLabel("설정 코드").fill(lab.setupCode());
  await page.getByLabel("새 비밀번호").fill(PASSWORD);
  await page.getByRole("button", { name: "비밀번호 정하기" }).click();
  await expect(landed(page, viewport)).toBeVisible();
  await expect(page).toHaveURL((viewport?.width ?? 0) >= 600 ? lab.url + "/" : lab.url + "/sessions");
  await expect(page.getByRole("button", { name: "3단계 둘러보기" })).toBeVisible();
});

test("a short password is refused with the reason, and the code still works", async ({ lab, page, viewport }) => {
  await page.goto(lab.url);
  const code = lab.setupCode();
  await page.getByLabel("설정 코드").fill(code);
  await page.getByLabel("새 비밀번호").fill("short");
  await page.getByRole("button", { name: "비밀번호 정하기" }).click();
  await expect(page.getByRole("alert")).toContainText("10자");
  await page.getByLabel("새 비밀번호").fill(PASSWORD);
  await page.getByRole("button", { name: "비밀번호 정하기" }).click();
  await expect(landed(page, viewport)).toBeVisible();
});

test("wrong password shows a message and keeps what was typed", async ({ lab, page, context, viewport }) => {
  await lab.signIn(page);
  await context.clearCookies();
  await page.goto(lab.url);
  await expect(page.getByLabel("비밀번호", { exact: true })).toBeVisible();
  await page.getByLabel("비밀번호", { exact: true }).fill("not the password");
  await page.getByRole("button", { name: "로그인" }).click();
  await expect(page.getByRole("alert")).toContainText("비밀번호가 틀렸습니다");
  await expect(page.getByLabel("비밀번호", { exact: true })).toHaveValue("not the password");
  await page.getByLabel("비밀번호", { exact: true }).fill(PASSWORD);
  await page.getByRole("button", { name: "로그인" }).click();
  await expect(landed(page, viewport)).toBeVisible();
});

test("remember me keeps the sign-in across a browser restart", async ({ lab, page, context, browser, viewport }) => {
  await lab.signIn(page);
  await context.clearCookies();
  await page.goto(lab.url);
  await page.getByLabel("비밀번호", { exact: true }).fill(PASSWORD);
  await expect(page.getByLabel("이 기기에서 로그인 유지")).toBeChecked();
  await page.getByRole("button", { name: "로그인" }).click();
  await expect(landed(page, viewport)).toBeVisible();
  const cookie = (await context.cookies()).find((c) => c.name === "labdeck_session")!;
  expect(cookie.httpOnly).toBe(true);
  expect(cookie.sameSite).toBe("Strict");
  expect(cookie.expires - Date.now() / 1000).toBeGreaterThan(300 * 24 * 3600);

  const later = await browser.newContext({ storageState: await context.storageState() });
  const reopened = await later.newPage();
  await reopened.goto(lab.url);
  await expect(landed(reopened, viewport)).toBeVisible();
  await later.close();

  // The cookie is sent to every port of localhost; without the key the page keeps it opens nothing.
  const cookieOnly = await browser.newContext({ storageState: { cookies: (await context.storageState()).cookies, origins: [] } });
  const leaked = await cookieOnly.newPage();
  await leaked.goto(lab.url);
  await expect(leaked).toHaveURL(/\/login$/);
  await cookieOnly.close();
});

test("forgotten password leads to the setup code form", async ({ lab, page, context, viewport }) => {
  await lab.signIn(page);
  await context.clearCookies();
  await page.goto(lab.url);
  await page.getByRole("button", { name: "비밀번호를 잊었습니다" }).click();
  await page.getByLabel("설정 코드").fill(lab.setupCode());
  await page.getByLabel("새 비밀번호").fill("a brand new password");
  await page.getByRole("button", { name: "비밀번호 정하기" }).click();
  await expect(landed(page, viewport)).toBeVisible();
});

test("logout returns to the login screen", async ({ lab, signedIn: page }) => {
  await page.getByRole("link", { name: "설정" }).click();
  await page.getByRole("button", { name: "로그아웃", exact: true }).click();
  await expect(page).toHaveURL(/\/login$/);
  await page.goto(lab.url);
  await expect(page).toHaveURL(/\/login$/);
});

test("settings list devices and can sign out the others", async ({ lab, signedIn: page, browser }) => {
  const other = await browser.newContext();
  const otherPage = await other.newPage();
  const response = await otherPage.request.post(`${lab.url}/api/auth/login`, { data: { password: PASSWORD, remember: false } });
  expect(response.status()).toBe(204);

  await page.getByRole("link", { name: "설정" }).click();
  const devices = page.getByRole("list", { name: "로그인한 기기" }).getByRole("listitem");
  await expect(devices).toHaveCount(2);
  await expect(devices.filter({ hasText: "이 기기" })).toHaveCount(1);
  await page.getByRole("button", { name: "다른 기기 모두 로그아웃" }).click();
  await expect(devices).toHaveCount(1);
  const key = { "x-labdeck-key": response.headers()["x-labdeck-key"] };
  expect((await otherPage.request.get(`${lab.url}/api/auth/devices`, { headers: key })).status()).toBe(401);
  await other.close();
});

test("this device can be given a name of its own in settings, and an empty name brings back the guessed one", async ({ signedIn: page }) => {
  await page.getByRole("link", { name: "설정" }).click();
  const list = page.getByRole("list", { name: "로그인한 기기" });
  const mine = list.getByRole("listitem").filter({ hasText: "이 기기" });
  const guessed = (await mine.locator(".device-name").textContent()) ?? "";
  await mine.getByRole("button", { name: "이름 바꾸기" }).click();
  const name = list.getByRole("textbox", { name: "기기 이름" });
  await expect(name).toBeFocused();
  await name.fill("연구실 iPad");
  await name.press("Enter");
  await expect(mine.locator(".device-name")).toHaveText("연구실 iPad");
  await page.reload();
  await expect(mine.locator(".device-name")).toHaveText("연구실 iPad");

  await mine.getByRole("button", { name: "이름 바꾸기" }).click();
  await list.getByRole("textbox", { name: "기기 이름" }).fill("버릴 이름");
  await list.getByRole("button", { name: "취소" }).click();
  await expect(mine.locator(".device-name")).toHaveText("연구실 iPad");

  await mine.getByRole("button", { name: "이름 바꾸기" }).click();
  await list.getByRole("textbox", { name: "기기 이름" }).fill("");
  await list.getByRole("button", { name: "저장" }).click();
  await expect(mine.locator(".device-name")).toHaveText(guessed);
});

test("password can be changed in settings", async ({ lab, signedIn: page }) => {
  await page.getByRole("link", { name: "설정" }).click();
  await page.getByLabel("지금 비밀번호").fill(PASSWORD);
  await page.getByLabel("새 비밀번호").fill("another long password");
  await page.getByRole("button", { name: "비밀번호 바꾸기" }).click();
  await expect(page.getByRole("status")).toContainText("바꿨습니다");
  const old = await page.request.post(`${lab.url}/api/auth/login`, { data: { password: PASSWORD, remember: false } });
  expect(old.status()).toBe(401);
});

test("terminal font size is remembered", async ({ signedIn: page }) => {
  await page.getByRole("link", { name: "설정" }).click();
  await expect(page.getByTestId("font-size")).toHaveText("14");
  await page.getByRole("button", { name: "글자 크게" }).click();
  await page.getByRole("button", { name: "글자 크게" }).click();
  await expect(page.getByTestId("font-size")).toHaveText("16");
  await page.reload();
  await expect(page.getByTestId("font-size")).toHaveText("16");
});

test("phone shows a floating tab bar and tablet shows a sidebar", async ({ signedIn: page }, info) => {
  const tabs = page.getByRole("navigation", { name: "주 메뉴" });
  await expect(tabs).toBeVisible();
  const box = (await tabs.boundingBox())!;
  if (info.project.name === "phone") {
    expect(box.y).toBeGreaterThan(700);
    expect(box.x).toBeGreaterThanOrEqual(12);
    expect(box.width).toBeLessThan(390 - 24 + 1);
  } else {
    expect(box.x).toBe(0);
    expect(Math.round(box.width)).toBe(240);
    expect(box.height).toBeGreaterThan(700);
  }
  await tabs.getByRole("link", { name: "세션" }).click();
  await expect(page).toHaveURL(/\/sessions$/);
  await expect(tabs.getByRole("link", { name: "세션" })).toHaveAttribute("aria-current", "page");
});

test("every control is at least 44 pixels tall", async ({ signedIn: page }) => {
  await page.getByRole("link", { name: "설정" }).click();
  await expect(page.getByRole("list", { name: "로그인한 기기" }).getByRole("listitem")).toHaveCount(1);
  for (const control of await page.getByRole("button").all()) {
    const box = await control.boundingBox();
    if (box) expect(box.height, await control.innerText()).toBeGreaterThanOrEqual(44);
  }
});

test("a lost connection shows a notice and recovers by itself", async ({ lab, signedIn: page }) => {
  await expect(page.getByRole("heading", { name: "세션" })).toBeVisible();
  lab.stopServer();
  await expect(page.getByText("다시 연결하는 중")).toBeVisible();
  await lab.start();
  await expect(page.getByText("다시 연결하는 중")).toBeHidden({ timeout: 8_000 });
});

test("being signed out from elsewhere returns an open terminal to the sign-in screen", async ({ lab, signedIn: page }) => {
  await page.goto(`${lab.url}/s/main`);
  await expect(page.getByTestId("terminal")).toHaveAttribute("data-cols", /\d+/);
  // A plain fetch, so only the closing sockets can tell the page. It sends the key the page keeps.
  const signOutAll = async () => {
    const key = JSON.parse(localStorage.getItem("labdeck.device-key") ?? '""') as string;
    return (await fetch("/api/auth/devices/all", { method: "DELETE", headers: { "x-labdeck-key": key } })).status;
  };
  expect(await page.evaluate(signOutAll)).toBe(204);
  await expect(page).toHaveURL(/\/login$/, { timeout: 3000 });
  await expect(page.getByLabel("비밀번호", { exact: true })).toBeVisible();
});

test("the page says before any script runs that it has a light and a dark theme of its own", async ({ lab, page }) => {
  // A browser that paints light-only pages dark by itself reads this from the page as it is sent,
  // and leaves labdeck's own dark theme alone.
  const sent = await (await page.request.get(lab.url)).text();
  expect(sent).toMatch(/<meta name="color-scheme" content="light dark"\s*\/?>/);
  // On a dark device the ground is dark from the first paint, before the script chooses the theme.
  await page.emulateMedia({ colorScheme: "dark" });
  await page.route(/\.js$/, (route) => route.abort());
  await page.goto(lab.url);
  await expect.poll(() => page.evaluate(() => getComputedStyle(document.body).backgroundColor)).toBe("rgb(15, 20, 24)");
  expect(await page.evaluate(() => document.documentElement.dataset.theme)).toBeUndefined();
});
