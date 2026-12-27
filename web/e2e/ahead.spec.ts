import { expect, test } from "./fixtures";

test("the code of a screen is there before the screen is first opened", async ({ lab, page }) => {
  await page.addInitScript(() => localStorage.setItem("labdeck.layout", '"classic"'));
  await lab.signIn(page);
  await page.goto(lab.url);
  /** How often a part of this name was asked for, and whether the last came over the network. */
  const files = () =>
    page.evaluate(() => {
      const asked = performance.getEntriesByType("resource").filter((entry) => /\/assets\/Files-.*\.js$/.test(entry.name)) as PerformanceResourceTiming[];
      return { times: asked.length, sent: asked.at(-1)?.transferSize };
    });
  expect((await files()).times).toBe(0);
  await expect.poll(async () => (await files()).times, { timeout: 15_000 }).toBe(1);
  await page.getByRole("link", { name: "파일" }).first().click();
  await expect.poll(async () => (await files()).times).toBe(2);
  expect((await files()).sent).toBe(0);
});
