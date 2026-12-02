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
