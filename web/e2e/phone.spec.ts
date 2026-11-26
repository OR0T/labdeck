import { expect, test } from "./fixtures";

test.skip(({ viewport }) => (viewport?.width ?? 0) >= 900, "phones only");

test("the phone's menu carries the same marks as the Dock", async ({ lab, signedIn: page }) => {
  await page.goto(lab.url);
  const menu = page.getByRole("navigation", { name: "주 메뉴" });
  for (const [name, app] of [["오늘", "today"], ["세션", "terminal"], ["파일", "files"], ["서버", "machine"], ["검토", "reviews"], ["논문", "papers"]]) {
    const link = menu.getByRole("link", { name, exact: true });
    await expect(link.locator(`.app-mark[data-app="${app}"]`)).toBeVisible();
  }
  // Nothing of the menu is wider than the screen.
  const box = (await menu.boundingBox())!;
  expect(box.x + box.width).toBeLessThanOrEqual(page.viewportSize()!.width);
});
