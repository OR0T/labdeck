import type { Page } from "@playwright/test";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { age, append, expect, say, test, type Lab } from "./fixtures";

/** Gives the session's file more, as Claude Code writes it. */
function about(lab: Lab, pid: number, more: Record<string, unknown>) {
  const file = join(lab.claudeDir, "sessions", `${pid}.json`);
  writeFileSync(file, JSON.stringify({ ...JSON.parse(readFileSync(file, "utf8")), ...more }));
}

function tasks(lab: Lab, session: string, list: [string, "completed" | "in_progress" | "pending"][]) {
  const folder = join(lab.claudeDir, "tasks", session);
  mkdirSync(folder, { recursive: true });
  list.forEach(([subject, status], n) => writeFileSync(join(folder, `${n + 1}.json`), JSON.stringify({ id: String(n + 1), subject, description: "", status, blocks: [], blockedBy: [] })));
}

function subagent(lab: Lab, session: string, id: string, description: string, finished: boolean, ...lines: string[]) {
  const folder = join(lab.claudeDir, "projects", "-work-proj", session, "subagents");
  mkdirSync(folder, { recursive: true });
  writeFileSync(join(folder, `agent-${id}.meta.json`), JSON.stringify({ agentType: "general-purpose", description, ...(finished && { finished }) }));
  append(join(folder, `agent-${id}.jsonl`), ...lines);
}

/** One session of each kind: one that asks, one at work with steps and subagents, one at rest outside tmux. */
function office(lab: Lab) {
  for (const name of ["asks", "works"]) lab.tmux("new-window", "-d", "-t", "main:", "-n", name, "/bin/sh");
  const asks = lab.claude("main:asks", { pid: 4301 });
  about(lab, 4301, { name: "표 정리" });
  append(asks, say.user("표를 정리해줘"), say.question("q1", "빈 칸이 있는 행은 어떻게 할까요?", ["지우기", "두기"]));

  const works = lab.claude("main:works", { pid: 4302 });
  about(lab, 4302, { name: "보고서 만들기" });
  append(works, say.user("보고서를 처음부터 다시 만들어줘"), say.tool("t1", "Bash", { command: "make", description: "Build the figures" }));
  tasks(lab, "sess-4302", [
    ["자료 모으기", "completed"],
    ["지난 분기 자료와 이번 분기 자료를 견주어 표로 만들기", "completed"],
    ["본문에 들어갈 그림을 새 자료로 다시 그리기", "in_progress"],
    ["머리말과 맺음말 고치기", "pending"],
    ["검토받고 고칠 곳 고치기", "pending"],
  ]);
  subagent(lab, "sess-4302", "a1", "Draw the first figure", false, say.tool("s1", "Read", { file_path: "/work/proj/first.csv" }));
  subagent(lab, "sess-4302", "a2", "Check the numbers", true, say.assistant("done"));

  const rests = lab.claude("main:shell", { pid: 4303, status: "idle" });
  about(lab, 4303, { name: "메모" });
  append(rests, say.user("메모를 옮겨줘"), say.assistant("옮겼습니다."));
  age(rests, 60);
  // Its process hangs on none of the panes.
  const stat = join(lab.procDir, "4303", "stat");
  writeFileSync(stat, readFileSync(stat, "utf8").replace(/\) S \d+/, ") S 1"));
}

const card = (page: Page, name: string) => page.getByRole("article", { name });

/** Whether anything in the page is wider than what holds it. */
const overflows = (page: Page) =>
  page.evaluate(() => {
    const main = document.querySelector(".tool-main")!;
    const right = main.getBoundingClientRect().right;
    return main.scrollWidth > main.clientWidth || [...main.querySelectorAll("*")].some((element) => element.getBoundingClientRect().right > right + 0.5);
  });

test("shows what every session does, the one that waits first", async ({ lab, signedIn: page }, info) => {
  office(lab);
  await page.goto(lab.url);
  await page.getByRole("link", { name: "에이전트", exact: true }).click();
  await expect(page).toHaveURL(/\/agents$/);
  const cards = page.getByTestId("agent-session");
  await expect(cards).toHaveCount(3);
  // A session is taken to be at work for a moment after it wrote, whatever it wrote.
  await expect(page.locator(".tool-note")).toHaveText("답 필요 1 · 진행 중 1 · 쉬는 중 1");
  await expect(cards.nth(0)).toContainText("표 정리");
  await expect(cards.nth(0)).toContainText("빈 칸이 있는 행은 어떻게 할까요?");
  await expect(cards.nth(0)).toContainText("표를 정리해줘");

  const works = cards.nth(1);
  await expect(works).toContainText("보고서를 처음부터 다시 만들어줘");
  await expect(works).toContainText("2/5");
  await expect(works.locator('[aria-current="step"]')).toHaveText("본문에 들어갈 그림을 새 자료로 다시 그리기");
  await expect(works).toContainText("Build the figures");
  await expect(works).toContainText("하위 에이전트 2개, 1개 진행 중");
  await expect(works.locator(".agent-subs li").nth(0)).toContainText("first.csv 읽는 중");
  await expect(works.locator(".agent-subs li").nth(1)).toContainText("끝남");

  const rests = cards.nth(2);
  await expect(rests).toContainText("메모를 옮겨줘");
  await expect(rests).toContainText("tmux 밖");
  await expect(rests.getByRole("link")).toHaveCount(0);
  expect(await overflows(page)).toBe(false);

  // Steps beside each other where there is room, under each other on a phone.
  const [first, second] = [await works.locator(".agent-steps li").nth(0).boundingBox(), await works.locator(".agent-steps li").nth(1).boundingBox()];
  if (info.project.name === "phone") expect(second!.y).toBeGreaterThan(first!.y);
  else expect(second!.y).toBe(first!.y);
});

test("opens the conversation of the session that asks", async ({ lab, signedIn: page }) => {
  office(lab);
  await page.goto(`${lab.url}/agents`);
  await card(page, "표 정리").getByRole("link", { name: "답하러 가기" }).click();
  await expect(page).toHaveURL(/\/s\/main\?w=.*&p=/);
  await expect(page.getByText("빈 칸이 있는 행은 어떻게 할까요?").first()).toBeVisible();
  await page.goBack();
  await card(page, "보고서 만들기").getByRole("link", { name: "보고서 만들기" }).click();
  await expect(page).toHaveURL(/\/s\/main\?w=.*&p=/);
  await expect(page.getByText("보고서를 처음부터 다시 만들어줘").first()).toBeVisible();
});

test("the list at the left shows one kind", async ({ lab, signedIn: page }, info) => {
  test.skip(info.project.name === "phone", "a phone has no list at the left");
  office(lab);
  await page.goto(`${lab.url}/agents`);
  const side = page.getByRole("navigation", { name: "에이전트" });
  await expect(side.getByRole("button", { name: /진행 중\s*1/ })).toBeVisible();
  await side.getByRole("button", { name: /진행 중/ }).click();
  await expect(page.getByTestId("agent-session")).toHaveCount(1);
  await expect(card(page, "보고서 만들기")).toBeVisible();
  await side.getByRole("button", { name: /전체/ }).click();
  await expect(page.getByTestId("agent-session")).toHaveCount(3);
});

test("long words, many steps and many agents stay inside the card", async ({ lab, signedIn: page }) => {
  const works = lab.claude("main:shell", { pid: 4302 });
  about(lab, 4302, { name: "이름이 아주 긴 세션".repeat(12), cwd: `/work/${"deep/".repeat(40)}` });
  // The folder it reports now is not the one its transcript is in, which is found all the same.
  append(works, say.user(`이것도 봐줘 ${"<img src=x onerror=alert(1)> ".repeat(8)}`), say.tool("t1", "Read", { file_path: `/work/${"x".repeat(200)}.csv` }));
  tasks(lab, "sess-4302", Array.from({ length: 12 }, (_, n) => [`${n + 1}번째 단계는 이름이 길어서 여러 줄로 나뉘는 단계입니다 ${"y".repeat(60)}`, n < 6 ? "completed" : n === 6 ? "in_progress" : "pending"]));
  for (let n = 0; n < 12; n++) subagent(lab, "sess-4302", `e${n}`, `${"Finished work ".repeat(8)}${n}`, true, say.assistant("done"));
  await page.goto(`${lab.url}/agents`);
  const only = page.getByTestId("agent-session");
  await expect(only).toHaveCount(1);
  await expect(only.locator(".agent-steps li")).toHaveCount(7);
  await expect(only.locator(".agent-steps li").first()).toHaveText("+4");
  await expect(only.locator(".agent-steps li").last()).toHaveText("+3");
  await expect(only.locator(".agent-subs li")).toHaveCount(8);
  await expect(only).toContainText("+4");
  await expect(only).toContainText("<img src=x onerror=alert(1)>");
  await expect(only.locator("img")).toHaveCount(0);
  expect(await overflows(page)).toBe(false);
});

test("asks nothing while the page is hidden, and goes on when it is back", async ({ lab, signedIn: page }) => {
  office(lab);
  await page.goto(`${lab.url}/agents`);
  await expect(page.getByTestId("agent-session")).toHaveCount(3);
  const show = (state: string) =>
    page.evaluate((state) => {
      Object.defineProperty(document, "visibilityState", { value: state, configurable: true });
      document.dispatchEvent(new Event("visibilitychange"));
    }, state);
  await show("hidden");
  // One on its way may still come.
  await page.waitForTimeout(300);
  let asked = 0;
  page.on("request", (request) => request.url().endsWith("/api/agents") && asked++);
  await page.waitForTimeout(4500);
  expect(asked).toBe(0);
  tasks(lab, "sess-4302", [["새로 넣은 단계", "in_progress"]]);
  await show("visible");
  await expect(card(page, "보고서 만들기")).toContainText("새로 넣은 단계");
  expect(asked).toBeGreaterThan(0);
});

test("every name in the bar of a phone stays on one line, inside its tab", async ({ lab, signedIn: page }, info) => {
  test.skip(info.project.name !== "phone", "the bar of a phone");
  await page.setViewportSize({ width: 360, height: 740 });
  await page.goto(`${lab.url}/agents`);
  const tabs = page.locator(".tabbar a");
  await expect(tabs).toHaveCount(8);
  const wrong = await tabs.evaluateAll((all) =>
    all.filter((tab) => {
      const range = document.createRange();
      range.selectNodeContents(tab.lastChild!);
      const [name, box] = [range.getBoundingClientRect(), tab.getBoundingClientRect()];
      return range.getClientRects().length > 1 || name.left < box.left || name.right > box.right;
    }).map((tab) => tab.textContent),
  );
  expect(wrong).toEqual([]);
});
