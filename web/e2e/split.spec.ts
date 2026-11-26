import type { Page } from "@playwright/test";
import { age, append, expect, say, test, type Lab } from "./fixtures";

const columns = (page: Page) => page.getByTestId("column");
const divider = (page: Page) => page.getByRole("separator");

function second(lab: Lab, name = "paper") {
  lab.tmux("new-session", "-d", "-s", name, "-n", "w", "-x", "100", "-y", "30", "/bin/sh");
}

async function widths(page: Page) {
  const boxes = await Promise.all((await columns(page).all()).map((c) => c.boundingBox()));
  return boxes.map((b) => Math.round(b!.width));
}

async function dragTo(page: Page, x: number) {
  const box = (await divider(page).boundingBox())!;
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  await page.mouse.down();
  await page.mouse.move(x, box.y + box.height / 2, { steps: 5 });
  await page.mouse.up();
}

test.describe("wide screens", () => {
  test.beforeEach(({}, info) => {
    test.skip(info.project.name !== "tablet", "the split exists only on wide screens");
  });

  test("the sidebar lists sessions and switches without a reload", async ({ lab, signedIn: page }) => {
    second(lab);
    const menu = page.getByRole("navigation", { name: "주 메뉴" });
    await expect(menu.getByRole("link", { name: "paper", exact: true })).toBeVisible();
    await page.evaluate(() => ((window as unknown as { marker: number }).marker = 7));
    await menu.getByRole("link", { name: "main", exact: true }).click();
    await expect(page).toHaveURL(/\/s\/main/);
    await expect(page.getByTestId("terminal")).toBeVisible();
    await menu.getByRole("link", { name: "paper", exact: true }).click();
    await expect(page).toHaveURL(/\/s\/paper/);
    await expect(menu.getByRole("link", { name: "paper", exact: true })).toHaveAttribute("aria-current", "page");
    expect(await page.evaluate(() => (window as unknown as { marker: number }).marker)).toBe(7);
  });

  test("open beside shows two panes", async ({ lab, signedIn: page }) => {
    second(lab);
    await page.goto(`${lab.url}/s/main`);
    await expect(columns(page)).toHaveCount(1);
    await page.getByRole("button", { name: "paper 옆에 열기" }).click();
    await expect(columns(page)).toHaveCount(2);
    await expect(page).toHaveURL(/r=paper/);
    const panes = [lab.tmux("display-message", "-p", "-t", "main:0.0", "#{pane_id}"), lab.tmux("display-message", "-p", "-t", "paper:0.0", "#{pane_id}")];
    await expect(columns(page).nth(0).getByTestId("terminal")).toHaveAttribute("data-pane", panes[0]);
    await expect(columns(page).nth(1).getByTestId("terminal")).toHaveAttribute("data-pane", panes[1]);
    await expect(columns(page).nth(1).getByRole("heading", { name: "paper" })).toBeVisible();
  });

  test("dragging the divider resizes the columns and is remembered", async ({ lab, signedIn: page }) => {
    second(lab);
    await page.goto(`${lab.url}/s/main?r=paper`);
    await expect(columns(page)).toHaveCount(2);
    const [left, right] = await widths(page);
    expect(Math.abs(left - right)).toBeLessThan(12);

    await dragTo(page, 0);
    expect((await widths(page))[0]).toBe(320);
    await dragTo(page, 5000);
    expect((await widths(page))[1]).toBe(320);

    const start = (await columns(page).nth(0).boundingBox())!.x;
    await dragTo(page, start + 400);
    const chosen = await widths(page);
    expect(Math.abs(chosen[0] - 400)).toBeLessThan(8);
    await page.reload();
    await expect(columns(page)).toHaveCount(2);
    expect(await widths(page)).toEqual(chosen);
    // The terminal in the narrower column follows its new width.
    await expect
      .poll(async () => Number(await columns(page).nth(0).getByTestId("terminal").getAttribute("data-cols")))
      .toBeLessThan(60);
  });

  test("the second column can be closed and stays closed", async ({ lab, signedIn: page }) => {
    second(lab);
    await page.goto(`${lab.url}/s/main?r=paper`);
    await expect(columns(page)).toHaveCount(2);
    await page.getByRole("button", { name: "옆 칸 닫기" }).click();
    await expect(columns(page)).toHaveCount(1);
    await expect(page).not.toHaveURL(/r=/);
    await page.goto(`${lab.url}/sessions`);
    await page.getByTestId("session-row").filter({ hasText: "main" }).click();
    await expect(page.getByTestId("terminal")).toBeVisible();
    await expect(columns(page)).toHaveCount(1);
  });

  test("the arrangement comes back after leaving the session", async ({ lab, signedIn: page }) => {
    second(lab);
    await page.goto(`${lab.url}/s/main`);
    await page.getByRole("button", { name: "paper 옆에 열기" }).click();
    await expect(columns(page)).toHaveCount(2);
    await page.getByRole("link", { name: "서버", exact: true }).click();
    await expect(page.getByRole("heading", { name: "서버" })).toBeVisible();
    await page.getByRole("navigation", { name: "주 메뉴" }).getByRole("link", { name: "main", exact: true }).click();
    await expect(columns(page)).toHaveCount(2);
  });

  test("the same window in both columns makes the second one native", async ({ lab, signedIn: page }) => {
    await page.goto(`${lab.url}/s/main`);
    await expect(page.getByTestId("terminal")).toHaveAttribute("data-cols", /\d+/);
    await page.getByRole("button", { name: "세션 메뉴" }).click();
    await page.getByRole("button", { name: "옆에 열기", exact: true }).click();
    await expect(columns(page)).toHaveCount(2);
    await expect(columns(page).nth(0).getByTestId("terminal")).toHaveAttribute("data-mode", "fit");
    await expect(columns(page).nth(1).getByTestId("terminal")).toHaveAttribute("data-mode", "native");
    await expect(columns(page).nth(1).getByText("원본 크기로 보는 중")).toBeVisible();
    // The first column still decides the size of the window.
    await expect
      .poll(async () => (await columns(page).nth(0).getByTestId("terminal").getAttribute("data-cols")) === lab.tmux("display-message", "-p", "-t", "main:0", "#{window_width}"))
      .toBe(true);
  });

  test("each column sends to its own pane", async ({ lab, signedIn: page }) => {
    second(lab);
    for (const [target, pid] of [["main:0.0", 4242], ["paper:0.0", 4300]] as const) {
      const transcript = lab.claude(target, { pid, status: "idle" });
      append(transcript, say.assistant(`${target} 준비`));
      age(transcript, 60);
      lab.tmux("send-keys", "-t", target, "cat", "Enter");
    }
    await page.goto(`${lab.url}/s/main?r=paper`);
    await expect(columns(page)).toHaveCount(2);
    await columns(page).nth(0).getByLabel("메시지").fill("왼쪽에서 보낸 글");
    await columns(page).nth(0).getByRole("button", { name: "보내기" }).click();
    await expect.poll(() => lab.screen("main:0.0")).toContain("왼쪽에서 보낸 글");
    await columns(page).nth(1).getByLabel("메시지").fill("오른쪽에서 보낸 글");
    await columns(page).nth(1).getByRole("button", { name: "보내기" }).click();
    await expect.poll(() => lab.screen("paper:0.0")).toContain("오른쪽에서 보낸 글");
    expect(lab.screen("paper:0.0")).not.toContain("왼쪽에서 보낸 글");
    expect(lab.screen("main:0.0")).not.toContain("오른쪽에서 보낸 글");
  });

  test("a second column whose session ended can be closed", async ({ lab, signedIn: page }) => {
    await page.goto(`${lab.url}/s/main?r=ghost`);
    await expect(columns(page)).toHaveCount(2);
    await expect(columns(page).nth(1).getByText("이 세션은 끝났습니다")).toBeVisible();
    await columns(page).nth(1).getByRole("button", { name: "옆 칸 닫기" }).click();
    await expect(columns(page)).toHaveCount(1);
  });
});

test("a phone never shows the split", async ({ lab, signedIn: page }, info) => {
  test.skip(info.project.name !== "phone", "phone only");
  second(lab);
  await page.goto(`${lab.url}/s/main?r=paper`);
  await expect(page.getByTestId("terminal")).toHaveCount(1);
  await expect(page.getByRole("separator")).toHaveCount(0);
  await page.getByRole("button", { name: "세션 메뉴" }).click();
  await expect(page.getByRole("button", { name: "세션 삭제" })).toBeVisible();
  await expect(page.getByRole("button", { name: "옆에 열기" })).toHaveCount(0);
});
