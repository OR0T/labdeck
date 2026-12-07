import { createServer } from "node:http";
import type { AddressInfo } from "node:net";
import { expect, test } from "./fixtures";

test.skip(({ viewport }) => (viewport?.width ?? 0) >= 900, "phones only");

test("the phone's menu carries the same marks as the Dock", async ({ lab, signedIn: page }) => {
  await page.goto(lab.url);
  const menu = page.getByRole("navigation", { name: "주 메뉴" });
  for (const [name, app] of [["세션", "terminal"], ["파일", "files"], ["서버", "machine"], ["페이지", "reviews"], ["논문", "papers"], ["설정", "settings"]]) {
    const link = menu.getByRole("link", { name, exact: true });
    await expect(link.locator(`.app-mark[data-app="${app}"]`)).toBeVisible();
  }
  // It starts with the sessions; there is no screen before them.
  await expect(page.getByRole("heading", { name: "세션" })).toBeVisible();
  await expect(menu.getByRole("link", { name: "오늘" })).toHaveCount(0);
  // Nothing of the menu is wider than the screen.
  const box = (await menu.boundingBox())!;
  expect(box.x + box.width).toBeLessThanOrEqual(page.viewportSize()!.width);
});

test("the bar over a page, a session and a file is no taller than its signs", async ({ lab, signedIn: page }) => {
  const tool = createServer((request, response) => {
    if (request.url === "/paper") response.setHeader("content-type", "application/json").end(JSON.stringify({ main_file: "main.tex", watch_dir: "/work/papers/fusion cell", compiling: false, comments: { open: 0, resolved: 0, archived: 0, stale: 0 } }));
    else response.setHeader("content-type", "text/html; charset=utf-8").end("<!doctype html><title>paper</title><h1>paper</h1>");
  });
  await new Promise<void>((done) => tool.listen(0, "127.0.0.1", () => done()));
  try {
    lab.review(100, "tex-mcp", (tool.address() as AddressInfo).port);
    lab.inHome("notes/readme.txt", "hello\n");
    await lab.signInOneSite(page);
    const tall = async (bar: string) => {
      await expect(page.locator(bar)).toBeVisible();
      return Math.round((await page.locator(bar).boundingBox())!.height);
    };
    await page.goto(`${lab.oneSite}/reviews`);
    await page.getByTestId("review").getByRole("link").click();
    expect(await tall(".review-head")).toBeLessThanOrEqual(45);
    // The way back and the way to a tab of its own are signs that say what they are.
    await expect(page.locator(".review-head").getByRole("link", { name: "새 탭에서 열기" })).toBeVisible();
    await page.locator(".review-head").getByRole("link", { name: "페이지", exact: true }).click();
    await expect(page).toHaveURL(/\/reviews$/);
    await page.goto(`${lab.oneSite}/sessions`);
    await page.getByRole("link", { name: /main/ }).first().click();
    expect(await tall(".session-head")).toBeLessThanOrEqual(45);
    await page.goto(`${lab.oneSite}/files/view?path=${encodeURIComponent(`${lab.home}/notes/readme.txt`)}`);
    expect(await tall(".fileview-head")).toBeLessThanOrEqual(45);
  } finally {
    tool.close();
  }
});
