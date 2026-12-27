// The read-only previews of archives, arrays, notebooks and check results.

import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { expect, test, type Lab } from "./fixtures";
import { zip } from "./office-files";

type Page = import("@playwright/test").Page;

const view = (lab: Lab, path: string) => `${lab.url}/files/view?path=${encodeURIComponent(path)}`;

function file(lab: Lab, name: string, content: string | Buffer): string {
  const root = join(lab.dir, "work");
  mkdirSync(root, { recursive: true });
  writeFileSync(join(root, name), content);
  return join(root, name);
}

/** The page itself never scrolls sideways; and pictures for a person, when PREVIEW_SHOTS names a
 *  folder: on the phone as it is, and as a desktop window from the tablet's run. */
async function look(page: Page, name: string) {
  expect(await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth)).toBeLessThanOrEqual(0);
  const folder = process.env.PREVIEW_SHOTS;
  if (!folder) return;
  const phone = test.info().project.name === "phone";
  const before = page.viewportSize()!;
  if (!phone) await page.setViewportSize({ width: 1440, height: 900 });
  const at = phone ? "phone" : "desktop";
  await page.screenshot({ path: join(folder, `${name}-${at}.png`) });
  await page.evaluate(() => (document.documentElement.dataset.theme = "night"));
  await page.screenshot({ path: join(folder, `${name}-${at}-dark.png`) });
  await page.evaluate(() => delete document.documentElement.dataset.theme);
  if (!phone) await page.setViewportSize(before);
}

test("a zip is listed as folders that open and close", async ({ lab, signedIn: page }) => {
  const path = file(
    lab,
    "made-up.zip",
    zip({ "project/readme.txt": "hello", "project/src/a_rather_long_name_of_a_source_file_that_has_to_wrap_on_a_phone.py": "x".repeat(5000), "../outside": "no" }),
  );
  await page.goto(view(lab, path));
  await expect(page.getByText("항목 3개 · 풀었을 때 4.9 KB")).toBeVisible();
  const list = page.getByLabel("압축 파일 목록");
  await expect(list).toContainText("readme.txt");
  await expect(list).toContainText("../");
  await look(page, "archive");
  const folder = list.getByRole("button", { name: "src/" });
  await folder.focus();
  await page.keyboard.press("Enter");
  await expect(folder).toHaveAttribute("aria-expanded", "false");
  await expect(list).not.toContainText("a_rather_long_name");
  await folder.click();
  await expect(list).toContainText("a_rather_long_name");
});

test("a broken archive says so", async ({ lab, signedIn: page }) => {
  await page.goto(view(lab, file(lab, "broken.zip", "PK\x03\x04 and no more")));
  await expect(page.getByRole("alert")).toHaveText("파일이 손상되었거나 형식이 맞지 않습니다.");
});
