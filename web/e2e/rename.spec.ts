import { expect, test } from "./fixtures";

test("a session is renamed from its menu, and stays on screen under its new name", async ({ lab, signedIn: page, viewport }) => {
  lab.tmux("new-session", "-d", "-s", "build", "-x", "100", "-y", "30", "/bin/sh");
  lab.tmux("new-session", "-d", "-s", "zeta", "-x", "100", "-y", "30", "/bin/sh");
  const wide = (viewport?.width ?? 0) >= 900;
  await page.goto(`${lab.url}/s/main${wide ? "?r=build" : ""}`);
  const column = page.getByTestId("column").first();
  const terminal = column.getByTestId("terminal");
  await expect(terminal).toHaveAttribute("data-cols", /\d+/);
  // The same terminal afterwards, not one opened anew.
  await terminal.evaluate((element) => element.setAttribute("data-same", "yes"));
  await page.evaluate(() => localStorage.setItem("labdeck.tab-order.sessions", JSON.stringify(["zeta", "main", "build"])));

  await column.getByRole("button", { name: "세션 메뉴" }).click();
  await page.getByRole("button", { name: "세션 이름 바꾸기" }).click();
  const dialog = page.getByRole("dialog", { name: "세션 이름 바꾸기" });
  await expect(dialog.getByLabel("세션 이름")).toHaveValue("main");
  // A name another session has is refused, and says so.
  await dialog.getByLabel("세션 이름").fill("build");
  await dialog.getByRole("button", { name: "저장" }).click();
  await expect(dialog.getByRole("alert")).toHaveText("같은 이름의 세션이 이미 있습니다.");
  await dialog.getByLabel("세션 이름").fill("칩 #2");
  await dialog.getByRole("button", { name: "저장" }).click();
  await expect(dialog).toBeHidden();
  await expect.poll(() => new URL(page.url()).pathname).toBe(`/s/${encodeURIComponent("칩 #2")}`);
  expect(lab.tmux("list-sessions", "-F", "#{session_name}")).toContain("칩 #2");
  await expect(terminal).toHaveAttribute("data-same", "yes");
  if (wide) {
    await expect(page.getByRole("tab", { selected: true })).toHaveText("칩 #2");
    await expect(page.getByRole("tablist", { name: "세션" }).getByRole("tab")).toHaveText(["zeta", "칩 #2", "build"]);
  }

  // Renamed in tmux itself: both columns follow.
  lab.tmux("rename-session", "-t", "=칩 #2", "work");
  await expect.poll(() => new URL(page.url()).pathname).toBe("/s/work");
  await expect(terminal).toHaveAttribute("data-same", "yes");
  if (wide) {
    lab.tmux("rename-session", "-t", "=build", "made");
    await expect.poll(() => new URL(page.url()).searchParams.get("r")).toMatch(/^made/);
    await expect(page.getByTestId("column").nth(1).getByRole("heading", { name: "made" })).toBeVisible();
  }
});
