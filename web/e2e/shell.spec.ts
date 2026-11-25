import { expect, test } from "./fixtures";

test("the sidebar can be put away for the whole screen and brought back", async ({ lab, signedIn: page }) => {
  test.skip(test.info().project.name !== "tablet", "only a wide screen has a sidebar");
  await page.goto(`${lab.url}/s/main`);
  const nav = page.getByRole("navigation", { name: "주 메뉴" });
  const terminal = page.getByTestId("terminal");
  await expect(terminal).toHaveAttribute("data-cols", /\d+/);
  const before = Number(await terminal.getAttribute("data-cols"));

  await page.getByRole("button", { name: "메뉴 숨기기" }).click();
  await expect(nav).toBeHidden();
  // The terminal takes the room, and tmux is told its new width.
  await expect.poll(async () => Number(await terminal.getAttribute("data-cols"))).toBeGreaterThan(before + 15);
  // It stays away across a reload, and Ctrl+\ is the same switch.
  await page.reload();
  await expect(terminal).toBeVisible();
  await expect(nav).toBeHidden();
  await page.getByRole("button", { name: "메뉴 보이기" }).click();
  await expect(nav).toBeVisible();
  await page.keyboard.press("Control+\\");
  await expect(nav).toBeHidden();
  await page.keyboard.press("Control+\\");
  await expect(nav).toBeVisible();
});
