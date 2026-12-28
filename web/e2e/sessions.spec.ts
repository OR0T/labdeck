import type { Locator, Page } from "@playwright/test";
import { age, append, expect, say, test } from "./fixtures";

async function longPress(page: Page, target: Locator) {
  const box = (await target.boundingBox())!;
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  await page.mouse.down();
  await page.waitForTimeout(700);
  await page.mouse.up();
}

test("the session list is dense and searchable", async ({ lab, signedIn: page }) => {
  for (const name of ["paper-draft", "train-run", "notes"]) {
    lab.tmux("new-session", "-d", "-s", name, "-n", "w", "/bin/sh");
  }
  await page.goto(`${lab.url}/sessions`);
  const rows = page.getByTestId("session-row");
  await expect(rows).toHaveCount(4);
  for (const row of await rows.all()) {
    const { height } = (await row.boundingBox())!;
    expect(height).toBeGreaterThanOrEqual(48);
    expect(height).toBeLessThanOrEqual(56);
  }
  await page.getByLabel("세션 찾기").fill("PAPER");
  await expect(rows).toHaveCount(1);
  await expect(rows.first()).toContainText("paper-draft");
  await rows.first().click();
  await expect(page).toHaveURL(/\/s\/paper-draft/);
});

test("a session with Claude in it says its state and its last line", async ({ lab, signedIn: page }) => {
  lab.tmux("new-session", "-d", "-s", "asking", "-n", "w", "/bin/sh");
  const done = lab.claude("main:0.0", { status: "idle" });
  append(done, say.user("정리해 줘"), say.assistant("표를 정리했습니다. 세 줄로 줄였습니다."));
  age(done, 60);
  append(lab.claude("asking:0.0", { pid: 4343 }), say.question("q1", "어느 표부터 할까요?", ["첫째", "둘째"]));
  await page.goto(`${lab.url}/sessions`);
  const main = page.getByTestId("session-row").filter({ hasText: "main" });
  await expect(main).toContainText("끝남");
  await expect(main).toContainText("표를 정리했습니다. 세 줄로 줄였습니다.");
  const asking = page.getByTestId("session-row").filter({ hasText: "asking" });
  await expect(asking).toContainText("답을 기다림");
  await expect(asking).toContainText("어느 표부터 할까요?");
});

test("window and pane rows hide when there is only one", async ({ lab, signedIn: page }) => {
  await page.goto(`${lab.url}/s/main`);
  await expect(page.getByTestId("terminal")).toBeVisible();
  await expect(page.getByRole("tablist", { name: "window" })).toHaveCount(0);
  await expect(page.getByRole("tablist", { name: "pane" })).toHaveCount(0);
});

test("picking a window and then a pane updates the address and the body", async ({ lab, signedIn: page }) => {
  lab.tmux("new-window", "-d", "-t", "main", "-n", "logs", "/bin/sh");
  lab.tmux("split-window", "-d", "-t", "main:logs", "/bin/sh");
  const ids = lab.tmux("list-panes", "-t", "main:logs", "-F", "#{pane_id}").split("\n");
  await page.goto(`${lab.url}/s/main`);
  await page.getByRole("tablist", { name: "window" }).getByRole("tab", { name: /logs/ }).click();
  // A wide screen shows the split window whole; a narrow one starts with one pane.
  if (test.info().project.name === "tablet") await expect(page.getByTestId("tile")).toHaveCount(2);
  else await expect(page.getByTestId("terminal")).toHaveAttribute("data-pane", ids[0]);
  const panes = page.getByRole("tablist", { name: "pane" }).getByRole("tab");
  await expect(panes).toHaveText([/전체/, /sh/, /sh/]);
  await panes.nth(2).click();
  await expect(page.getByTestId("terminal")).toHaveAttribute("data-pane", ids[1]);
  await expect(page).toHaveURL(new RegExp(`p=${encodeURIComponent(ids[1])}`));
  // Coming back later opens the pane that was looked at last.
  await page.goto(`${lab.url}/sessions`);
  await page.getByTestId("session-row").first().click();
  await expect(page.getByTestId("terminal")).toHaveAttribute("data-pane", ids[1]);
});

test("a waiting pane has a dot with an accessible name", async ({ lab, signedIn: page }) => {
  lab.tmux("new-window", "-d", "-t", "main", "-n", "agent", "/bin/sh");
  const transcript = lab.claude("main:agent.0");
  append(transcript, say.question("q1", "계속할까요?", ["예", "아니오"]));
  await page.goto(`${lab.url}/s/main`);
  const tab = page.getByRole("tablist", { name: "window" }).getByRole("tab", { name: /agent/ });
  await expect(tab.getByRole("img", { name: "답을 기다림" })).toBeVisible();
  await page.goto(`${lab.url}/sessions`);
  await expect(page.getByTestId("session-row").getByRole("img", { name: "답을 기다림" })).toBeVisible();
});

test("the new window button adds a window", async ({ lab, signedIn: page }) => {
  lab.tmux("new-window", "-d", "-t", "main", "-n", "second", "/bin/sh");
  await page.goto(`${lab.url}/s/main`);
  const tabs = page.getByRole("tablist", { name: "window" }).getByRole("tab");
  await expect(tabs).toHaveCount(2);
  await page.getByRole("button", { name: "새 window" }).click();
  await expect(tabs).toHaveCount(3);
  expect(lab.tmux("list-windows", "-t", "main").split("\n")).toHaveLength(3);
});

test("long press on a window offers rename and close with a confirmation", async ({ lab, signedIn: page }) => {
  lab.tmux("new-window", "-d", "-t", "main", "-n", "logs", "/bin/sh");
  await page.goto(`${lab.url}/s/main`);
  const windows = page.getByRole("tablist", { name: "window" });
  await longPress(page, windows.getByRole("tab", { name: /logs/ }));
  await page.getByRole("button", { name: "이름 바꾸기" }).click();
  await page.getByLabel("window 이름").fill("결과");
  await page.getByRole("dialog").getByRole("button", { name: "저장" }).click();
  await expect(windows.getByRole("tab", { name: /결과/ })).toBeVisible();

  await longPress(page, windows.getByRole("tab", { name: /결과/ }));
  await page.getByRole("button", { name: "닫기" }).click();
  const dialog = page.getByRole("dialog");
  await expect(dialog).toContainText("결과");
  // Nothing is closed until the second answer.
  expect(lab.tmux("list-windows", "-t", "main").split("\n")).toHaveLength(2);
  await dialog.getByRole("button", { name: "취소" }).click();
  await expect(dialog).toHaveCount(0);
  expect(lab.tmux("list-windows", "-t", "main").split("\n")).toHaveLength(2);

  await longPress(page, windows.getByRole("tab", { name: /결과/ }));
  await page.getByRole("button", { name: "닫기" }).click();
  await page.getByRole("dialog").getByRole("button", { name: "닫기" }).click();
  await expect(windows).toHaveCount(0);
  expect(lab.tmux("list-windows", "-t", "main").split("\n")).toHaveLength(1);
});

test("the new session dialog validates and creates", async ({ lab, signedIn: page }) => {
  await page.goto(`${lab.url}/sessions`);
  await page.getByRole("button", { name: "새 세션" }).click();
  const dialog = page.getByRole("dialog");
  await dialog.getByLabel("이름").fill("bad.name");
  await dialog.getByLabel("시작 폴더").fill(lab.dir);
  await dialog.getByRole("button", { name: "만들기" }).click();
  await expect(dialog.getByRole("alert")).toContainText("마침표");
  await dialog.getByLabel("이름").fill("exp-17");
  await dialog.getByLabel("시작 폴더").fill("/no/such/folder");
  await dialog.getByRole("button", { name: "만들기" }).click();
  await expect(dialog.getByRole("alert")).toContainText("폴더");
  await dialog.getByLabel("시작 폴더").fill(lab.dir);
  await dialog.getByRole("button", { name: "만들기" }).click();
  await expect(page).toHaveURL(/\/s\/exp-17/);
  expect(lab.tmux("list-sessions", "-F", "#{session_name}").split("\n")).toContain("exp-17");
});

test("deleting a session needs a confirmation", async ({ lab, signedIn: page }) => {
  lab.tmux("new-session", "-d", "-s", "scratch", "-n", "w", "/bin/sh");
  await page.goto(`${lab.url}/s/scratch`);
  await page.getByRole("button", { name: "세션 메뉴" }).click();
  await page.getByRole("button", { name: "세션 삭제" }).click();
  const dialog = page.getByRole("dialog");
  await expect(dialog).toContainText("scratch");
  expect(lab.tmux("list-sessions", "-F", "#{session_name}").split("\n")).toContain("scratch");
  await dialog.getByRole("button", { name: "삭제" }).click();
  await expect(page).toHaveURL(/\/sessions$/);
  await expect(page.getByTestId("session-row")).toHaveCount(1);
  expect(lab.tmux("list-sessions", "-F", "#{session_name}").split("\n")).not.toContain("scratch");
});

test("a plain shell pane is a terminal without a chat toggle", async ({ lab, signedIn: page }) => {
  await page.goto(`${lab.url}/s/main`);
  await expect(page.getByTestId("terminal")).toBeVisible();
  await expect(page.getByRole("group", { name: "보기" })).toHaveCount(0);
});

test("a pane with an agent opens as a conversation and can switch to the terminal", async ({ lab, signedIn: page }) => {
  append(lab.claude("main:0.0"), say.user("안녕하세요"));
  await page.goto(`${lab.url}/s/main`);
  await expect(page.getByTestId("conversation")).toBeVisible();
  const toggle = page.getByRole("group", { name: "보기" });
  await toggle.getByRole("button", { name: "터미널" }).click();
  await expect(page.getByTestId("terminal")).toBeVisible();
  await expect(page).toHaveURL(/view=term/);
  await expect(toggle.getByRole("button", { name: "터미널" })).toHaveAttribute("aria-pressed", "true");
});

test("a session that has gone says so and leads back", async ({ lab, signedIn: page }) => {
  await page.goto(`${lab.url}/s/no-such-session`);
  await expect(page.getByText("이 세션은 끝났습니다")).toBeVisible();
  await page.getByRole("link", { name: "세션 목록으로" }).click();
  await expect(page).toHaveURL(/\/sessions$/);
});

test("the tab bar is hidden inside a session on the phone", async ({ lab, signedIn: page }, info) => {
  test.skip(info.project.name !== "phone", "only the phone has a tab bar");
  await expect(page.getByRole("navigation", { name: "주 메뉴" })).toBeVisible();
  await page.goto(`${lab.url}/s/main`);
  await expect(page.getByTestId("terminal")).toBeVisible();
  await expect(page.getByRole("navigation", { name: "주 메뉴" })).toHaveCount(0);
  await page.getByRole("link", { name: "뒤로" }).click();
  await expect(page.getByRole("navigation", { name: "주 메뉴" })).toBeVisible();
});

test("a pane that starts waiting raises a notice that opens it, and the title counts it", async ({ lab, signedIn: page }) => {
  const transcript = lab.claude("main:0.0");
  append(transcript, say.user("실험을 돌려 주세요"));
  await page.goto(`${lab.url}/settings`);
  await expect(page).toHaveTitle("labdeck");
  const notice = page.getByTestId("notice");
  await expect(notice).toHaveCount(0);
  append(transcript, say.question("q1", "같은 시드로 다시 돌릴까요?", ["예", "아니오"]));
  await expect(notice).toContainText("main");
  await expect(notice).toContainText("같은 시드로 다시 돌릴까요?");
  await expect(page).toHaveTitle("(1) labdeck");
  await notice.getByRole("link").click();
  await expect(page).toHaveURL(/\/s\/main/);
  await expect(page.getByTestId("conversation")).toBeVisible();
  await expect(notice).toHaveCount(0);
});

test("no notice is raised for the pane on screen, and a notice goes away by itself", async ({ lab, signedIn: page }) => {
  const transcript = lab.claude("main:0.0");
  append(transcript, say.user("시작"));
  await page.goto(`${lab.url}/s/main`);
  await expect(page.getByTestId("conversation")).toBeVisible();
  append(transcript, say.question("q1", "계속할까요?", ["예", "아니오"]));
  await expect(page.getByRole("button", { name: "터미널에서 답하기" })).toBeVisible();
  await expect(page).toHaveTitle("(1) labdeck");
  await expect(page.getByTestId("notice")).toHaveCount(0);

  lab.tmux("new-session", "-d", "-s", "other", "-n", "w", "/bin/sh");
  const second = lab.claude("other:0.0", { pid: 5151 });
  append(second, say.question("q2", "다른 세션의 질문", ["예", "아니오"]));
  await expect(page.getByTestId("notice")).toContainText("다른 세션의 질문");
  await expect(page.getByTestId("notice")).toHaveCount(0, { timeout: 8000 });
});

test("a pane waiting in another window of the session on screen raises a notice", async ({ lab, signedIn: page }) => {
  append(lab.claude("main:0.0"), say.user("시작"));
  lab.tmux("new-window", "-d", "-t", "main", "-n", "second", "/bin/sh");
  const second = lab.claude("main:1.0", { pid: 5252 });
  append(second, say.user("다른 창"));
  await page.goto(`${lab.url}/s/main`);
  await expect(page.getByTestId("conversation")).toBeVisible();
  append(second, say.question("q9", "두 번째 창의 질문", ["예", "아니오"]));
  await expect(page.getByTestId("notice")).toContainText("두 번째 창의 질문");
});

test("a name marked with the mouse past the edge of its box does not close the box", async ({ lab, signedIn: page }) => {
  await page.goto(`${lab.url}/sessions`);
  await page.getByRole("button", { name: "새 세션" }).click();
  const field = page.getByRole("dialog").getByLabel("이름");
  await field.fill("long-name");
  const at = (await field.boundingBox())!;
  await page.mouse.move(at.x + 60, at.y + at.height / 2);
  await page.mouse.down();
  await page.mouse.move(2, at.y + at.height / 2, { steps: 5 });
  await page.mouse.up();
  await expect(field).toHaveValue("long-name");
  // A press beside it closes it as before.
  await page.mouse.click(2, 200);
  await expect(page.getByRole("dialog")).toHaveCount(0);
});

test("a window that could not be made says why, and the next box does not say it again", async ({ lab, signedIn: page }) => {
  await page.route("**/api/tmux/sessions/*/windows", (route) => route.fulfill({ status: 500, json: { error: "tmux", message: "창을 만들지 못했습니다." } }));
  await page.goto(`${lab.url}/s/main`);
  await page.getByRole("button", { name: "세션 메뉴" }).click();
  await page.getByRole("button", { name: "새 window" }).last().click();
  await expect(page.getByRole("alert")).toContainText("창을 만들지 못했습니다.");
  await page.getByRole("dialog").getByRole("button", { name: "닫기" }).click();
  await page.getByRole("button", { name: "세션 메뉴" }).click();
  await page.getByRole("button", { name: "세션 이름 바꾸기" }).click();
  await expect(page.getByRole("dialog")).toBeVisible();
  await expect(page.getByRole("alert")).toHaveCount(0);
});
