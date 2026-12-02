import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { Page } from "@playwright/test";
import { expect, test } from "../e2e/fixtures";
import { Film, disguise, paper } from "./made-up";

/** Draws a line through points given in fractions of the first page. */
async function draw(page: Page, film: Film, points: [number, number][]) {
  const box = (await page.getByTestId("page").first().boundingBox())!;
  const at = ([x, y]: [number, number]) => [box.x + box.width * x, box.y + box.height * y] as const;
  await page.mouse.move(...at(points[0]));
  await page.mouse.down();
  for (const point of points.slice(1)) {
    await page.mouse.move(...at(point), { steps: 3 });
    await film.still(page, 60);
  }
  await page.mouse.up();
}

test("the reader: a paper written on with a highlighter and a pen", async ({ lab, page }) => {
  mkdirSync(join(lab.home, "papers"), { recursive: true });
  writeFileSync(join(lab.home, "papers", "congestion-early.pdf"), paper());
  await lab.signIn(page);
  await disguise(page, lab, false);
  await page.goto(`${lab.url}/papers`);
  await page.getByTestId("paper").filter({ hasText: "congestion-early" }).click();
  await expect(page.locator('[data-testid="page"] canvas[data-drawn]').first()).toBeVisible();
  const film = new Film("paper");
  await film.still(page, 900);
  await page.getByRole("button", { name: "필기 도구 펼치기" }).click();
  const tools = page.getByRole("toolbar", { name: "필기 도구" });
  await expect(tools).toBeVisible();
  await film.still(page, 600);

  await tools.getByRole("button", { name: "형광펜" }).click();
  await film.still(page, 400);
  const across = (y: number, from: number, to: number): [number, number][] => Array.from({ length: 9 }, (_, n) => [from + ((to - from) * n) / 8, y]);
  await draw(page, film, across(0.3, 0.12, 0.83));
  await film.still(page, 300);

  await tools.getByRole("button", { name: "펜", exact: true }).click();
  await film.still(page, 400);
  const circle: [number, number][] = Array.from({ length: 19 }, (_, n) => [0.16 + 0.065 * Math.cos((n / 18) * 2 * Math.PI + 2.6), 0.216 + 0.019 * Math.sin((n / 18) * 2 * Math.PI + 2.6)]);
  await draw(page, film, circle);
  await draw(page, film, [[0.855, 0.295], [0.865, 0.305], [0.875, 0.315], [0.89, 0.3], [0.905, 0.283], [0.92, 0.268]]);
  await film.still(page, 2500);
});
