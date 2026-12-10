import type { Page } from "@playwright/test";
import { expect, test } from "./fixtures";

const tabs = (page: Page) => page.getByRole("tablist", { name: "세션" });

test("a wide screen has every session as a tab over the terminal", async ({ lab, signedIn: page, viewport }) => {
  lab.tmux("new-session", "-d", "-s", "build", "-x", "100", "-y", "30", "/bin/sh");
  await page.goto(`${lab.url}/s/main`);
  if ((viewport?.width ?? 0) < 900) {
    // A phone has no room for them: its sessions are one step back.
    await expect(page.getByTestId("terminal")).toBeVisible();
    await expect(tabs(page)).toHaveCount(0);
    return;
  }
  await expect(tabs(page).getByRole("tab")).toHaveText(["build", "main"]);
  await expect(tabs(page).getByRole("tab", { name: "main" })).toHaveAttribute("aria-selected", "true");

  // Another tab is another session, in the same place.
  await tabs(page).getByRole("tab", { name: "build" }).click();
  await expect(page).toHaveURL(/\/s\/build$/);
  await expect(tabs(page).getByRole("tab", { name: "build" })).toHaveAttribute("aria-selected", "true");

  // The plus makes a session and shows it.
  await tabs(page).getByRole("button", { name: "새 세션" }).click();
  await page.getByRole("dialog", { name: "새 세션" }).getByLabel("이름").fill("third");
  await page.getByRole("dialog", { name: "새 세션" }).getByLabel("시작 폴더").fill("/tmp");
  await page.getByRole("dialog", { name: "새 세션" }).getByRole("button", { name: "만들기" }).click();
  await expect(page).toHaveURL(/\/s\/third$/);
  await expect(tabs(page).getByRole("tab")).toHaveText(["build", "main", "third"]);
  await expect(tabs(page).getByRole("tab", { name: "third" })).toHaveAttribute("aria-selected", "true");

  // The arrow before the tabs leads back to the list of sessions.
  await page.locator(".session-tabs").getByRole("link", { name: "세션 목록으로" }).click();
  await expect(page).toHaveURL(/\/sessions$/);
});

test("with a mouse, the tabs over a terminal are a thin edge that opens under the pointer or from the window's bar", async ({ lab, signedIn: _setUp, browser }) => {
  const context = await browser.newContext({ viewport: { width: 1400, height: 900 }, hasTouch: false });
  try {
    const page = await context.newPage();
    await lab.signInOneSite(page);
    await page.goto(`${lab.oneSite}/s/main`);
    await expect(page.getByTestId("terminal")).toBeVisible();
    // Measured once its window has stopped arriving out of its icon.
    await expect.poll(() => page.getByTestId("window").first().evaluate((element) => element.getAnimations().length)).toBe(0);
    const row = page.locator(".tabs-by-edge > .session-tabs");
    const edge = (await row.boundingBox())!;
    // Whether the tabs are what the pointer would meet halfway down their row.
    const shown = () => page.evaluate(([x, y]) => document.elementFromPoint(x, y)?.closest(".session-tabs") !== null, [edge.x + 200, edge.y + edge.height / 2 + 4]);
    await page.mouse.move(edge.x + 200, edge.y + 400);
    await expect.poll(shown).toBe(false);
    // The edge brings them down, and they go up again when the pointer leaves.
    await page.mouse.move(edge.x + 200, edge.y + 2);
    await expect.poll(shown).toBe(true);
    await page.mouse.move(edge.x + 200, edge.y + 400);
    await expect.poll(shown).toBe(false);
    // The window's title bar brings them down too.
    const title = (await page.locator(".win-title").first().boundingBox())!;
    await page.mouse.move(title.x + title.width / 2, title.y + title.height / 2);
    await expect.poll(shown).toBe(true);
    // The pin keeps them down, above the terminal, until it is taken out again.
    const pin = page.locator(".session-tabs").getByRole("button", { name: "탭 막대 고정 (자동 숨기기 끄기)" });
    await page.mouse.move(edge.x + 200, edge.y + 2);
    await pin.click();
    await expect(pin).toHaveAttribute("aria-pressed", "true");
    await page.mouse.move(edge.x + 200, edge.y + 400);
    await page.waitForTimeout(600);
    expect(await shown()).toBe(true);
    const bar = (await page.locator(".session-tabs").boundingBox())!;
    expect((await page.getByTestId("terminal").boundingBox())!.y).toBeGreaterThanOrEqual(bar.y + bar.height - 1);
    await pin.click();
    await expect(pin).toHaveAttribute("aria-pressed", "false");
    await page.mouse.move(edge.x + 200, edge.y + 400);
    await expect.poll(shown).toBe(false);
    // The tab to make a session opens its dialog whole, outside the row.
    await page.mouse.move(edge.x + 200, edge.y + 2);
    await page.locator(".session-tabs").getByRole("button", { name: "새 세션" }).click();
    const dialog = page.getByRole("dialog", { name: "새 세션" });
    await expect(dialog.getByLabel("이름")).toBeVisible();
    await page.mouse.move(700, 700);
    await page.waitForTimeout(600);
    await expect(dialog.getByLabel("이름")).toBeInViewport();
  } finally {
    await context.close();
  }
});

test.describe("on a wide screen", () => {
  test.skip(({ viewport }) => (viewport?.width ?? 0) < 900, "wide screens only");

  test("a tab is found as it was left, and Command with a number is left to the browser", async ({ lab, signedIn: page }) => {
    lab.tmux("new-session", "-d", "-s", "build", "-x", "100", "-y", "30", "/bin/sh");
    lab.tmux("split-window", "-d", "-t", "main:0");
    await page.goto(`${lab.url}/s/main`);
    await expect(tabs(page).getByRole("tab", { name: "main" })).toHaveAttribute("aria-selected", "true");
    // The whole window instead of one pane of it.
    await page.getByRole("tablist", { name: "pane" }).getByRole("tab", { name: "전체" }).click();
    await expect(page).toHaveURL(/view=whole/);
    // The browser goes between its own tabs with these keys; labdeck does nothing with them.
    const asked = await page.evaluate(() => {
      const key = new KeyboardEvent("keydown", { code: "Digit1", key: "1", metaKey: true, bubbles: true, cancelable: true });
      window.dispatchEvent(key);
      return key.defaultPrevented;
    });
    expect(asked).toBe(false);
    await expect(page).toHaveURL(/\/s\/main\?.*view=whole/);

    await tabs(page).getByRole("tab", { name: "build" }).click();
    await expect(page).toHaveURL(/\/s\/build$/);
    await tabs(page).getByRole("tab", { name: "main" }).click();
    await expect(page).toHaveURL(/\/s\/main\?.*view=whole/);
    await expect(page.getByRole("tablist", { name: "pane" }).getByRole("tab", { name: "전체" })).toHaveAttribute("aria-selected", "true");
    // Shown whole, the panes have no keys or line under them either.
    await page.evaluate(() => localStorage.setItem("labdeck.term.tools", '"auto"'));
    await page.reload();
    await expect(page.locator(".xterm").first()).toBeVisible();
    await expect(page.getByLabel("명령 입력")).toHaveCount(0);
    await expect(page.getByRole("button", { name: "Esc" })).toHaveCount(0);
  });

  test("the tabs are the only line over the terminal, and nothing is under it", async ({ lab, signedIn: page }) => {
    await page.evaluate(() => localStorage.setItem("labdeck.term.tools", '"auto"'));
    await page.goto(`${lab.url}/s/main`);
    await expect(page.getByTestId("terminal")).toHaveAttribute("data-cols", /\d+/);
    // What the line with the session's name had is at the end of the tabs.
    await expect(page.getByRole("heading", { name: "main" })).toHaveCount(0);
    await expect(page.getByRole("link", { name: "뒤로" })).toHaveCount(0);
    await expect(page.locator(".session-tabs").getByRole("button", { name: "세션 메뉴" })).toBeVisible();
    // No keys and no line to write in: the keyboard types into the terminal itself.
    await expect(page.getByLabel("명령 입력")).toHaveCount(0);
    await expect(page.getByRole("button", { name: "Esc" })).toHaveCount(0);
    await page.getByTestId("terminal-scroll").click({ position: { x: 60, y: 60 } });
    await page.keyboard.type("echo TYPED-$((40+2))");
    await page.keyboard.press("Enter");
    await expect(page.locator(".xterm-rows")).toContainText("TYPED-42");
    // The settings bring the keys back.
    await page.goto(`${lab.url}/settings`);
    await page.getByLabel("터미널 아래 키 줄").selectOption({ label: "항상 보이기" });
    await page.goto(`${lab.url}/s/main`);
    await expect(page.getByLabel("명령 입력")).toBeVisible();
  });
});
