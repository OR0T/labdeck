// The text viewer as one window among others: whose keys it takes, and the place it keeps.

import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { Page } from "@playwright/test";
import { expect, test, type Lab } from "./fixtures";

function file(lab: Lab, name: string, content: string): string {
  const root = join(lab.dir, "work");
  mkdirSync(root, { recursive: true });
  writeFileSync(join(root, name), content);
  return join(root, name);
}

const long = () => Array.from({ length: 30_000 }, (_, n) => `row ${n + 1}`).join("\n") + "\n";
const view = (lab: Lab, path: string) => `${lab.url}/files/view?path=${encodeURIComponent(path)}`;
const dock = (page: Page) => page.getByRole("navigation", { name: "Dock" });
const find = (page: Page) => page.getByRole("searchbox", { name: "찾기" });

async function desktop(lab: Lab, page: Page, address: string) {
  await page.goto(`${lab.url}/api/desk`);
  await page.evaluate(() => localStorage.setItem("labdeck.layout", '"desktop"'));
  await page.goto(address);
  await expect(dock(page)).toBeVisible();
}

async function dockOut(page: Page) {
  const desk = page.locator(".desk");
  if ((await desk.getAttribute("data-dock-out")) !== "true") await page.getByRole("banner", { name: "메뉴 막대" }).getByRole("button", { name: "labdeck" }).click();
  await expect(desk).toHaveAttribute("data-dock-out", "true");
  await expect.poll(() => dock(page).evaluate((element) => element.getAnimations().length)).toBe(0);
}

/** The number of the first line that shows. */
const first = (page: Page) =>
  page.getByTestId("file-text").evaluate((el) => {
    const edge = el.getBoundingClientRect().top;
    const row = [...el.querySelectorAll<HTMLElement>(".tx-row")].find((r) => r.getBoundingClientRect().bottom > edge)!;
    return Number(row.querySelector<HTMLElement>(".tx-no")!.dataset.n);
  });

test("Cmd or Ctrl+F is for the viewer in the window in front", async ({ lab, signedIn: page }, testInfo) => {
  test.skip(testInfo.project.name === "phone", "a phone has one screen at a time");
  await desktop(lab, page, view(lab, file(lab, "behind.log", long())));
  await expect(page.getByTestId("file-text")).toContainText("row 30000");
  await page.keyboard.press("Control+f");
  await expect(find(page)).toBeFocused();

  await dockOut(page);
  await dock(page).getByRole("button", { name: "터미널" }).click();
  const terminals = page.getByRole("dialog", { name: "터미널", exact: true });
  await terminals.getByRole("link", { name: /main/ }).first().click();
  const term = page.getByRole("dialog", { name: "main" });
  await expect(term.getByTestId("terminal")).toHaveAttribute("data-cols", /\d+/);
  await term.locator(".xterm-screen").click();
  // The viewer behind is wholly covered: out of the roles, so it is looked for by its window.
  const behind = page.locator('.win[aria-label="behind.log"]');
  const search = behind.locator('input[type="search"]');
  await expect(behind).toHaveAttribute("data-covered", "true");
  for (const key of ["Control+f", "Meta+f"]) {
    await page.keyboard.press(key);
    await expect(search).not.toBeFocused();
  }

  // The terminal takes its keys itself, so it is also asked with the keyboard in no field:
  // nothing of the covered window, or of one put away, may take the key.
  await page.evaluate(() => {
    const taken: boolean[] = ((window as unknown as { taken: boolean[] }).taken = []);
    window.addEventListener("keydown", (event) => event.key === "f" && taken.push(event.defaultPrevented));
  });
  const press = async () => {
    await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
    await page.keyboard.press("Control+f");
    await page.keyboard.press("Meta+f");
    return page.evaluate(() => (window as unknown as { taken: boolean[] }).taken.splice(0));
  };
  expect(await press()).toEqual([false, false]);

  const bring = async () => {
    await page.getByRole("button", { name: "검색", exact: true }).click();
    await page.keyboard.type("behind");
    await page.keyboard.press("Enter");
    await expect(behind).toHaveAttribute("data-front", "true");
  };
  // In front it does take it, which shows the question is a fair one.
  await bring();
  expect(await press()).toEqual([true, true]);
  await page.keyboard.press("Control+Alt+KeyM");
  await expect(behind).toBeHidden();
  expect(await press()).toEqual([false, false]);
  await expect(search).not.toBeFocused();
});

test("Cmd or Ctrl+F finds in the quick look and in a narrow page", async ({ lab, signedIn: page }, testInfo) => {
  const path = file(lab, "q.log", "one\ntwo\n");
  if (testInfo.project.name === "phone") await page.goto(view(lab, path));
  else {
    await desktop(lab, page, `${lab.url}/files?path=${encodeURIComponent(join(path, ".."))}`);
    await page.getByTestId("file-row").first().click();
    await page.keyboard.press(" ");
  }
  await expect(page.getByTestId("file-text")).toContainText("two");
  for (const key of ["Control+f", "Meta+f"]) {
    await page.getByTestId("file-text").focus();
    await page.keyboard.press(key);
    await expect(find(page)).toBeFocused();
  }
});

test("a window put away or left on another desktop keeps its place in the file", async ({ lab, signedIn: page }, testInfo) => {
  test.skip(testInfo.project.name === "phone", "a phone has no windows");
  await desktop(lab, page, view(lab, file(lab, "long.log", long())));
  await expect(page.getByTestId("file-text")).toContainText("row 30000");
  await page.getByRole("textbox", { name: "줄 번호" }).fill("5000");
  await page.getByRole("button", { name: "이동" }).click();
  await expect(page.locator(".tx-hit")).toContainText("row 5000");
  await page.waitForTimeout(500);
  const before = await first(page);

  const window = page.getByTestId("window");
  await window.getByRole("button", { name: "최소화" }).click();
  await expect(window).toBeHidden();
  await page.waitForTimeout(1500);
  await dockOut(page);
  await dock(page).getByRole("button", { name: "파일", exact: true }).click({ button: "right" });
  await dock(page).getByRole("menu").getByRole("menuitem").first().click();
  await expect(window).toBeVisible();
  await page.waitForTimeout(500);
  expect(await first(page)).toBe(before);

  // And on a desktop left and come back to.
  const desktops = page.getByRole("group", { name: "데스크톱" });
  await desktops.getByRole("button", { name: "새 데스크톱" }).click();
  if (await window.isVisible()) await desktops.getByRole("button", { name: "데스크톱 2" }).click();
  await expect(window).toBeHidden();
  await page.waitForTimeout(500);
  await desktops.getByRole("button", { name: "데스크톱 1" }).click();
  await expect(window).toBeVisible();
  await page.waitForTimeout(500);
  expect(await first(page)).toBe(before);
});
