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
  await expect(page.getByRole("heading", { name: "build" })).toBeVisible();

  // The plus makes a session and shows it.
  await tabs(page).getByRole("button", { name: "새 세션" }).click();
  await page.getByRole("dialog", { name: "새 세션" }).getByLabel("이름").fill("third");
  await page.getByRole("dialog", { name: "새 세션" }).getByLabel("시작 폴더").fill("/tmp");
  await page.getByRole("dialog", { name: "새 세션" }).getByRole("button", { name: "만들기" }).click();
  await expect(page).toHaveURL(/\/s\/third$/);
  await expect(tabs(page).getByRole("tab")).toHaveText(["build", "main", "third"]);
  await expect(tabs(page).getByRole("tab", { name: "third" })).toHaveAttribute("aria-selected", "true");
});
