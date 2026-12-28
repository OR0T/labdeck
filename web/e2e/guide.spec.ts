import { expect, test } from "./fixtures";

test("a first tour only uses examples, and an empty first folder starts in the lab home", async ({ lab, page }) => {
  await lab.signIn(page);
  lab.tmux("kill-session", "-t", "main");
  const changes: string[] = [];
  page.on("request", (request) => {
    const path = new URL(request.url()).pathname;
    if (request.method() !== "GET" && path.startsWith("/api/") && path !== "/api/desk") changes.push(path);
  });
  await page.goto(lab.url);
  await page.getByRole("button", { name: "3단계 둘러보기" }).click();
  const guide = page.getByRole("dialog", { name: "사용 안내" });
  for (const [i, name] of ["서버", "새 세션", "새 작업 공간"].entries()) {
    await guide.getByRole("button", { name, exact: true }).click();
    const next = guide.getByRole("button", { name: i === 2 ? "기능 선택하기" : "다음" });
    await expect(next).toBeFocused();
    await next.press("Enter");
  }
  await guide.getByRole("searchbox").fill("터미널");
  await guide.getByRole("button", { name: /터미널에서 작업 이어가기/ }).click();
  expect(changes).toEqual([]);
  await guide.getByRole("button", { name: /^(터미널|세션) 열기$/ }).click();
  await page.getByRole("button", { name: "새 세션", exact: true }).click();
  const create = page.getByRole("dialog", { name: "새 세션" });
  await expect(create.getByLabel("시작 폴더")).toBeEmpty();
  await create.getByLabel("이름").fill("study");
  await create.getByRole("button", { name: "만들기" }).click();
  await expect(page.getByTestId("terminal").first()).toBeVisible();
  expect(lab.tmux("display-message", "-p", "-t", "study", "#{pane_current_path}")).toBe(lab.home);
});

test("can dismiss, reload and replay with the keyboard without changing a session", async ({ lab, page }) => {
  await lab.signIn(page);
  await page.goto(lab.url);
  await page.getByRole("button", { name: "건너뛰기", exact: true }).press("Enter");
  const fallback = page.viewportSize()!.width < 600 ? "새 세션" : "사용 안내";
  await expect(page.getByRole("button", { name: fallback, exact: true })).toBeFocused();
  await page.reload();
  if (page.viewportSize()!.width < 600) await page.getByRole("link", { name: "설정" }).click();
  const open = page.getByRole("button", { name: "사용 안내", exact: true });
  await expect(open).toBeVisible();
  await expect(page.getByText("3단계 둘러보기")).toHaveCount(0);
  const original = page.url();
  await open.press("Enter");
  const guide = page.getByRole("dialog", { name: "사용 안내" });
  await expect(guide).toBeVisible();
  await guide.getByRole("searchbox").fill("Codex");
  await page.keyboard.press("Control+Alt+n");
  await guide.getByRole("button", { name: /프로그램을 열고/ }).click();
  await expect(guide.getByText(/Codex만 쓰려면/)).toBeVisible();
  await expect(guide.getByText(/그래픽 화면에는 서버의 xpra/)).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(guide).toHaveCount(0);
  await expect(open).toBeFocused();
  await expect(page).toHaveURL(original);
  expect(lab.tmux("list-sessions", "-F", "#{session_name}")).toBe("main");
});

test("a missing help chunk leaves the signed-in page intact", async ({ lab, page }) => {
  await lab.signIn(page);
  await page.route("**/assets/Guide-*.js", (route) => route.abort());
  await page.goto(lab.url);
  await page.getByRole("button", { name: "기능 찾기", exact: true }).click();
  const failure = page.getByRole("dialog", { name: "사용 안내" });
  await expect(failure).toContainText("불러오지 못했습니다");
  await failure.getByRole("button", { name: "닫기" }).click();
  await expect(failure).toHaveCount(0);
  expect(await page.evaluate(() => sessionStorage.getItem("labdeck.reloadedFor"))).toBeNull();
  const fallback = page.viewportSize()!.width < 600 ? "새 세션" : "사용 안내";
  await expect(page.getByRole("button", { name: fallback, exact: true })).toBeFocused();
  expect(lab.tmux("list-sessions", "-F", "#{session_name}")).toBe("main");
});

test("an unhandled screen load failure still reloads once after an update", async ({ lab, page }) => {
  await lab.signIn(page);
  await page.goto(lab.url);
  await expect(page.getByRole("button", { name: "기능 찾기", exact: true })).toBeVisible();
  const loaded = page.waitForEvent("load");
  await page.evaluate(() => window.dispatchEvent(Object.assign(new Event("vite:preloadError"), { payload: new Error("stale file") })));
  await loaded;
  expect(await page.evaluate(() => sessionStorage.getItem("labdeck.reloadedFor"))).toBeTruthy();
});

test("a temporary failure on arrival reports the retry and preserves the deep link", async ({ lab, page }) => {
  await lab.signIn(page);
  await page.route("**/api/auth/state", (route) => route.abort(), { times: 1 });
  await page.goto(lab.url + "/settings");
  await expect(page.getByRole("status").filter({ hasText: "2초 후" })).toBeVisible();
  await expect(page.getByRole("heading", { name: "설정", exact: true })).toBeVisible({ timeout: 10_000 });
  await expect(page.getByText("3단계 둘러보기")).toHaveCount(0);
  await expect(page).toHaveURL(lab.url + "/settings");
});

test("desktop search finds both names for the terminal and can reopen the guide", async ({ lab, page }) => {
  await page.setViewportSize({ width: 600, height: 480 });
  await lab.signIn(page);
  await page.goto(lab.url);
  const bar = page.getByRole("banner", { name: "메뉴 막대" });
  await bar.getByRole("button", { name: "검색" }).click();
  const input = page.getByRole("combobox", { name: "검색" });
  for (const name of ["세션", "터미널"]) {
    await input.fill(name);
    await expect(page.getByRole("option", { name: "터미널 앱" })).toBeVisible();
    await expect(input).toHaveAttribute("aria-activedescendant", "search-choice-0");
  }
  await input.fill("도움말");
  await input.press("Enter");
  const guide = page.getByRole("dialog", { name: "사용 안내" });
  await expect(guide).toContainText("Dock");
  await page.setViewportSize({ width: 320, height: 480 });
  await expect(guide).toContainText("아래 메뉴");
  expect(await guide.evaluate((node) => node.scrollWidth <= node.clientWidth)).toBe(true);
});
