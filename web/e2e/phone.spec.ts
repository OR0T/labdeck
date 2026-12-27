import { createServer } from "node:http";
import type { AddressInfo } from "node:net";
import { append, expect, say, test } from "./fixtures";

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

test("the bar over a page, a session and a file is no taller than its signs", async ({ lab, signedIn: page }) => {
  const tool = createServer((request, response) => {
    if (request.url === "/paper") response.setHeader("content-type", "application/json").end(JSON.stringify({ main_file: "main.tex", watch_dir: "/work/papers/fusion cell", compiling: false, comments: { open: 0, resolved: 0, archived: 0, stale: 0 } }));
    else response.setHeader("content-type", "text/html; charset=utf-8").end("<!doctype html><title>paper</title><h1>paper</h1>");
  });
  await new Promise<void>((done) => tool.listen(0, "127.0.0.1", () => done()));
  try {
    lab.review(100, "tex-mcp", (tool.address() as AddressInfo).port);
    lab.inHome("notes/readme.txt", "hello\n");
    await lab.signInOneSite(page);
    const tall = async (bar: string) => {
      await expect(page.locator(bar)).toBeVisible();
      return Math.round((await page.locator(bar).boundingBox())!.height);
    };
    await page.goto(`${lab.oneSite}/reviews`);
    await page.getByTestId("review").getByRole("link").click();
    expect(await tall(".review-head")).toBeLessThanOrEqual(45);
    // The way back and the way to a tab of its own are signs that say what they are.
    await expect(page.locator(".review-head").getByRole("link", { name: "새 탭에서 열기" })).toBeVisible();
    await page.locator(".review-head").getByRole("link", { name: "페이지", exact: true }).click();
    await expect(page).toHaveURL(/\/reviews$/);
    await page.goto(`${lab.oneSite}/sessions`);
    await page.getByRole("link", { name: /main/ }).first().click();
    expect(await tall(".session-head")).toBeLessThanOrEqual(45);
    await page.goto(`${lab.oneSite}/files/view?path=${encodeURIComponent(`${lab.home}/notes/readme.txt`)}`);
    expect(await tall(".fileview-head")).toBeLessThanOrEqual(45);
  } finally {
    tool.close();
  }
});

test("a list goes on under the menu, and its last row can be brought clear of it", async ({ lab, signedIn: page }) => {
  for (let i = 10; i < 40; i++) lab.inHome(`many/file-${i}.txt`, "hello\n");
  await page.goto(`${lab.url}/files?path=${encodeURIComponent(`${lab.home}/many`)}`);
  await expect(page.getByText("file-10.txt")).toBeVisible();
  const list = page.locator(".files-canvas");
  const box = (await list.boundingBox())!;
  expect(Math.round(box.y + box.height)).toBe(page.viewportSize()!.height);
  await list.evaluate((el) => el.scrollTo(0, el.scrollHeight));
  const last = page.getByTestId("file-row").filter({ hasText: "file-39.txt" });
  await expect(last).toBeVisible();
  const menu = (await page.locator(".tabbar").boundingBox())!;
  const row = (await last.boundingBox())!;
  expect(row.y + row.height).toBeLessThanOrEqual(menu.y);
});

test("a talk goes on under the bars, and its end stays over the box as the box grows", async ({ lab, signedIn: page }) => {
  const transcript = lab.claude("main:0.0", { status: "idle" });
  for (let i = 0; i < 12; i++) append(transcript, say.user(`question ${i}`), say.assistant(`answer ${i}\n\nmore\n\nand more`));
  await page.goto(`${lab.url}/s/main`);
  const list = page.getByTestId("conversation-list");
  await expect(list.getByText("answer 11")).toBeVisible();
  const box = (await list.boundingBox())!;
  expect([Math.round(box.y), Math.round(box.y + box.height)]).toEqual([0, page.viewportSize()!.height]);
  const clear = async () => {
    const last = (await page.getByTestId("item").last().boundingBox())!;
    const field = (await page.getByTestId("composer-field").boundingBox())!;
    return field.y - (last.y + last.height);
  };
  await expect.poll(clear).toBeGreaterThanOrEqual(0);
  await page.getByLabel("메시지").first().fill("one\ntwo\nthree\nfour\nfive");
  await expect.poll(async () => (await page.getByTestId("composer-field").boundingBox())!.height).toBeGreaterThan(120);
  await expect.poll(clear).toBeGreaterThanOrEqual(0);
  // The start of the talk can be read below the head.
  await list.evaluate((el) => el.scrollTo(0, 0));
  const head = (await page.locator(".session-top").boundingBox())!;
  await expect.poll(async () => (await page.getByText("question 0", { exact: true }).boundingBox())?.y ?? 0).toBeGreaterThanOrEqual(head.y + head.height);
});

test("held on its side, a phone gives its bars all but the room of the corners", async ({ lab, signedIn: page }) => {
  await page.setViewportSize({ width: 852, height: 393 });
  const cdp = await page.context().newCDPSession(page);
  await cdp.send("Emulation.setSafeAreaInsetsOverride" as never, { insets: { top: 0, bottom: 21, left: 59, right: 59 } } as never);
  await page.goto(`${lab.url}/s/main`);
  const back = (await page.locator(".session-head .head-btn").first().boundingBox())!;
  expect(Math.round(back.x)).toBe(20);
  await page.goto(`${lab.url}/sessions`);
  const menu = (await page.locator(".tabbar").boundingBox())!;
  expect([Math.round(menu.x), Math.round(menu.x + menu.width)]).toEqual([20, 832]);
});

test("the list has the same room on both sides after a talk was open", async ({ lab, signedIn: page }) => {
  const transcript = lab.claude("main:0.0", { status: "idle" });
  append(transcript, say.user("look"), say.tool("t1", "Bash", { command: "ls" }), say.result("t1", "total 0"), say.assistant("done"));
  await page.goto(`${lab.url}/s/main`);
  await expect(page.getByTestId("conversation-list").getByText("done")).toBeVisible();
  // Within the app, so the styles the talk brought stay.
  await page.locator(".session-head .head-btn").first().click();
  await expect(page.getByTestId("session-row").first()).toBeVisible();
  const list = (await page.locator(".tool-main > .group").boundingBox())!;
  expect(Math.round(list.x)).toBe(Math.round(page.viewportSize()!.width - list.x - list.width));
});
