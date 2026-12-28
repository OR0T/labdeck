import type { Page } from "@playwright/test";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { age, append, expect, say, test, type Lab } from "./fixtures";

const list = (page: Page) => page.getByTestId("conversation-list");
const box = (page: Page) => page.getByLabel("메시지");
const atBottom = (page: Page) => list(page).evaluate((el) => el.scrollHeight - el.scrollTop - el.clientHeight < 4);

async function open(lab: Lab, page: Page) {
  await page.goto(`${lab.url}/s/main`);
  await expect(page.getByTestId("conversation")).toBeVisible();
}

function talk(count: number, from = 0): string[] {
  const lines: string[] = [];
  for (let i = from; i < from + count; i++) {
    lines.push(say.user(`질문 ${i}`), say.assistant(`답변 ${i} 입니다.\n\n둘째 문단입니다.`));
  }
  return lines;
}

test("shows the latest items and sticks to the bottom", async ({ lab, signedIn: page }) => {
  append(lab.claude("main:0.0"), ...talk(40));
  await open(lab, page);
  await expect(page.getByText("답변 39 입니다.")).toBeVisible();
  await expect.poll(() => atBottom(page)).toBe(true);
});

test("a new item appears live", async ({ lab, signedIn: page }) => {
  const transcript = lab.claude("main:0.0");
  append(transcript, ...talk(3));
  await open(lab, page);
  await expect(page.getByText("답변 2 입니다.")).toBeVisible();
  append(transcript, say.user("새 질문"), say.assistant("방금 도착한 답변"));
  await expect(page.getByText("방금 도착한 답변")).toBeVisible();
  await expect.poll(() => atBottom(page)).toBe(true);
});

test("a tool result arriving later fills in its tool", async ({ lab, signedIn: page }) => {
  const transcript = lab.claude("main:0.0");
  append(transcript, say.user("목록"), say.tool("tool-1", "Bash", { command: "ls" }));
  await open(lab, page);
  const row = page.getByRole("button", { name: /Bash/ });
  await expect(row.getByRole("img", { name: "실행 중" })).toBeVisible();
  append(transcript, say.result("tool-1", "a.txt\nb.txt"));
  await expect(row.getByRole("img", { name: "실행 중" })).toHaveCount(0);
  await row.click();
  await expect(page.getByText("b.txt")).toBeVisible();
});

test("scrolling up loads older items and keeps the place", async ({ lab, signedIn: page }) => {
  append(lab.claude("main:0.0"), ...talk(150));
  await open(lab, page);
  await expect(page.getByText("답변 149 입니다.")).toBeVisible();
  await expect(page.getByText("질문 149", { exact: true })).toBeVisible();
  // The first page holds the last 50 items: questions 125 to 149.
  await list(page).evaluate((el) => (el.scrollTop = 0));
  await expect.poll(() => list(page).evaluate((el) => el.scrollTop)).toBeGreaterThan(200);
  await expect(page.getByText("질문 125", { exact: true })).toBeVisible();
  // Keep going to the very beginning.
  await expect(async () => {
    await list(page).evaluate((el) => (el.scrollTop = 0));
    await expect(page.getByText("질문 0", { exact: true })).toBeVisible({ timeout: 500 });
  }).toPass({ timeout: 15000 });
});

test("ten thousand items keep the page small", async ({ lab, signedIn: page }) => {
  const transcript = lab.claude("main:0.0");
  writeFileSync(transcript, talk(5000).map((l) => `${l}\n`).join(""));
  const started = Date.now();
  await open(lab, page);
  await expect(page.getByText("답변 4999 입니다.")).toBeVisible();
  expect(Date.now() - started).toBeLessThan(2500);
  for (let round = 0; round < 8; round++) {
    await list(page).evaluate((el) => (el.scrollTop = 0));
    await page.waitForTimeout(250);
  }
  await expect(page.getByText(/^질문 48\d\d$/).first()).toBeVisible();
  expect(await page.getByTestId("item").count()).toBeLessThanOrEqual(150);
});

test("stays put when reading older items and offers a jump to the latest", async ({ lab, signedIn: page }) => {
  const transcript = lab.claude("main:0.0");
  append(transcript, ...talk(40));
  await open(lab, page);
  await expect(page.getByText("답변 39 입니다.")).toBeVisible();
  await list(page).evaluate((el) => (el.scrollTop = el.scrollTop - 600));
  const jump = page.getByRole("button", { name: "최신으로" });
  await expect(jump).toBeVisible();
  const before = await list(page).evaluate((el) => el.scrollTop);
  append(transcript, say.user("읽는 중에 온 질문"), say.assistant("읽는 중에 온 답변"));
  await page.waitForTimeout(1200);
  expect(Math.abs((await list(page).evaluate((el) => el.scrollTop)) - before)).toBeLessThan(4);
  await jump.click();
  await expect(page.getByText("읽는 중에 온 답변")).toBeVisible();
  await expect(jump).toHaveCount(0);
});

test("the send button pastes the text and submits it", async ({ lab, signedIn: page }) => {
  const transcript = lab.claude("main:0.0", { status: "idle" });
  append(transcript, say.user("시작"), say.assistant("준비됐습니다."));
  age(transcript, 60);
  lab.tmux("send-keys", "-t", "main:0.0", "cat", "Enter");
  await open(lab, page);
  await box(page).fill("첫 줄입니다\n둘째 줄 with spaces");
  await page.getByRole("button", { name: "보내기" }).click();
  await expect(box(page)).toHaveValue("");
  await expect.poll(() => lab.screen("main:0.0")).toContain("둘째 줄 with spaces");
  expect(lab.screen("main:0.0")).toContain("첫 줄입니다");
});

test("enter is a new line on the phone and sends on the tablet", async ({ lab, signedIn: page }, info) => {
  const transcript = lab.claude("main:0.0", { status: "idle" });
  append(transcript, say.assistant("준비됐습니다."));
  age(transcript, 60);
  lab.tmux("send-keys", "-t", "main:0.0", "cat", "Enter");
  await open(lab, page);
  await box(page).click();
  await page.keyboard.type("enter-check");
  await page.keyboard.press("Enter");
  if (info.project.name === "phone") {
    await expect(box(page)).toHaveValue("enter-check\n");
    expect(lab.screen("main:0.0")).not.toContain("enter-check");
  } else {
    await expect(box(page)).toHaveValue("");
    await expect.poll(() => lab.screen("main:0.0")).toContain("enter-check");
    await page.keyboard.type("a");
    await page.keyboard.press("Shift+Enter");
    await page.keyboard.type("b");
    await expect(box(page)).toHaveValue("a\nb");
  }
});

test("the box grows with its text up to eight lines", async ({ lab, signedIn: page }) => {
  append(lab.claude("main:0.0"), say.assistant("준비됐습니다."));
  await open(lab, page);
  const height = () => box(page).evaluate((el) => el.getBoundingClientRect().height);
  const one = await height();
  await box(page).fill("1\n2\n3");
  const three = await height();
  expect(three).toBeGreaterThan(one + 20);
  await box(page).fill(Array.from({ length: 30 }, (_, i) => String(i)).join("\n"));
  const many = await height();
  expect(many).toBeGreaterThan(three);
  expect(many).toBeLessThan(one * 8 + 8);
});

test("a draft survives leaving and coming back, per pane", async ({ lab, signedIn: page }) => {
  lab.tmux("new-window", "-d", "-t", "main", "-n", "other", "/bin/sh");
  append(lab.claude("main:0.0"), say.assistant("첫째 pane"));
  append(lab.claude("main:other.0", { pid: 4300 }), say.assistant("둘째 pane"));
  await open(lab, page);
  await box(page).fill("쓰다 만 글");
  await page.getByRole("tab", { name: /other/ }).click();
  await expect(page.getByText("둘째 pane")).toBeVisible();
  await expect(box(page)).toHaveValue("");
  await page.goto(`${lab.url}/sessions`);
  await page.goto(`${lab.url}/s/main`);
  await page.getByRole("tab", { name: /shell/ }).click();
  await expect(box(page)).toHaveValue("쓰다 만 글");
});

test("a waiting question replaces the box with a way to the terminal", async ({ lab, signedIn: page }) => {
  append(lab.claude("main:0.0"), say.user("진행"), say.question("q1", "어느 쪽으로 할까요?", ["A안", "B안"]));
  await open(lab, page);
  const card = page.getByTestId("item").filter({ hasText: "어느 쪽으로 할까요?" });
  await expect(card.getByRole("listitem")).toHaveCount(2);
  await expect(card.getByText("B안 설명")).toBeVisible();
  await expect(box(page)).toHaveCount(0);
  await page.getByRole("button", { name: "터미널에서 답하기" }).click();
  await expect(page.getByTestId("terminal")).toBeVisible();
  await expect(page).toHaveURL(/view=term/);
});

test("an answered question shows what was picked, live and after a reload", async ({ lab, signedIn: page }) => {
  const transcript = lab.claude("main:0.0");
  append(transcript, say.user("진행"), say.question("q1", "어느 쪽으로 할까요?", ["A안", "B안"]));
  await open(lab, page);
  const card = page.getByTestId("item").filter({ hasText: "어느 쪽으로 할까요?" });
  await expect(card).toBeVisible();
  append(transcript, say.answer("q1", { "어느 쪽으로 할까요?": "B안" }));
  await expect(card.getByText("답함 · B안")).toBeVisible();
  await page.reload();
  await expect(page.getByTestId("item").filter({ hasText: "어느 쪽으로 할까요?" }).getByText("답함 · B안")).toBeVisible();
});

test("finished tools in a row fold into one line that opens to each of them", async ({ lab, signedIn: page }) => {
  append(
    lab.claude("main:0.0"),
    say.user("살펴봐"),
    say.tool("t1", "Bash", { command: "ls" }),
    say.result("t1", "a\nb"),
    say.tool("t2", "Read", { file_path: "/work/proj/a.txt" }),
    say.result("t2", "내용"),
    say.tool("t3", "Grep", { pattern: "todo" }),
    say.result("t3", "없음"),
    say.tool("t4", "Bash", { command: "make" }),
  );
  await open(lab, page);
  const group = page.getByRole("button", { name: /도구 3개/ });
  await expect(group).toContainText("Bash, Read, Grep");
  await expect(page.getByRole("button", { name: /Read/ }).filter({ hasNotText: "도구" })).toHaveCount(0);
  // The one still running stays on its own row, with its spinner.
  await expect(page.getByRole("button", { name: /make/ }).getByRole("img", { name: "실행 중" })).toBeVisible();
  await group.click();
  await expect(group).toHaveAttribute("aria-expanded", "true");
  await page.getByRole("button", { name: /a\.txt/ }).click();
  await expect(page.getByText("내용")).toBeVisible();
});

test("a code block and a whole answer are copied with a tap", async ({ lab, signedIn: page, context }) => {
  await context.grantPermissions(["clipboard-read", "clipboard-write"]);
  append(lab.claude("main:0.0"), say.user("코드"), say.assistant("이렇게 합니다.\n\n```sh\nmake test\n```\n\n끝."));
  await open(lab, page);
  const answer = page.getByTestId("item").filter({ hasText: "이렇게 합니다." });
  await answer.getByRole("button", { name: "코드 복사" }).click();
  await expect.poll(() => page.evaluate(() => navigator.clipboard.readText())).toBe("make test\n");
  await answer.getByRole("button", { name: "답변 복사" }).click();
  await expect.poll(() => page.evaluate(() => navigator.clipboard.readText())).toBe("이렇게 합니다.\n\n```sh\nmake test\n```\n\n끝.");
  await expect(answer.getByRole("status")).toHaveText("복사했습니다");
});

test("the composer is one field with its buttons inside it, and stop shows only while Claude works", async ({ lab, signedIn: page }) => {
  const transcript = lab.claude("main:0.0", { status: "idle" });
  append(transcript, say.user("안녕"), say.assistant("네."));
  age(transcript, 60);
  await open(lab, page);
  const field = page.getByTestId("composer-field");
  const inside = async (name: string) => {
    const outer = (await field.boundingBox())!;
    const inner = (await page.getByRole("button", { name, exact: true }).boundingBox())!;
    return inner.x >= outer.x && inner.y >= outer.y && inner.x + inner.width <= outer.x + outer.width && inner.y + inner.height <= outer.y + outer.height;
  };
  expect(await inside("보내기")).toBe(true);
  expect(await inside("첨부")).toBe(true);
  expect((await page.locator(".composer").boundingBox())!.height).toBeLessThanOrEqual(100);
  // One line is one pill: attach, the text and send stand side by side.
  const at = async (locator: ReturnType<Page["locator"]>) => (await locator.boundingBox())!;
  const [plus, text, send] = [await at(page.getByRole("button", { name: "첨부", exact: true })), await at(box(page)), await at(page.getByRole("button", { name: "보내기" }))];
  expect(plus.x + plus.width).toBeLessThanOrEqual(text.x);
  expect(text.x + text.width).toBeLessThanOrEqual(send.x);
  expect((await at(field)).height).toBeLessThanOrEqual(58);
  await expect(box(page)).toHaveAttribute("placeholder", "명령은 / 입력하세요");
  await expect(page.getByRole("button", { name: "중단" })).toHaveCount(0);
  lab.claude("main:0.0", { status: "busy" });
  append(transcript, say.user("다음"));
  await expect(page.getByRole("button", { name: "중단" })).toBeVisible();
});

test("the stop and mode buttons send their keys", async ({ lab, signedIn: page }) => {
  append(lab.claude("main:0.0"), say.assistant("작업 중입니다."));
  lab.tmux("send-keys", "-t", "main:0.0", "cat -v", "Enter");
  await open(lab, page);
  await page.getByRole("button", { name: "중단" }).click();
  await expect.poll(() => lab.screen("main:0.0")).toContain("^[");
  await page.getByRole("button", { name: "모드 바꾸기" }).click();
  await expect.poll(() => lab.screen("main:0.0")).toContain("^[[Z");
});

test("sending to an agent that has gone shows why and keeps the text", async ({ lab, signedIn: page }) => {
  append(lab.claude("main:0.0"), say.assistant("곧 끝납니다."));
  await open(lab, page);
  await box(page).fill("아직 계신가요");
  // The server refuses on its own check, whatever this browser last heard.
  await page.route("**/api/panes/*/message", (route) =>
    route.fulfill({ status: 409, contentType: "application/json", body: JSON.stringify({ error: "agent_gone", message: "이 pane에서 Claude Code가 끝났습니다. 터미널로 확인해 주세요." }) }),
  );
  await page.getByRole("button", { name: "보내기" }).click();
  await expect(page.getByRole("alert")).toContainText("끝났습니다");
  await expect(box(page)).toHaveValue("아직 계신가요");
});

test("thinking and tools start collapsed", async ({ lab, signedIn: page }) => {
  append(
    lab.claude("main:0.0"),
    say.user("고쳐 주세요"),
    say.thinking("속으로 따져 본 내용"),
    say.tool("tool-9", "Bash", { command: "pytest -q" }),
    say.result("tool-9", "3 passed in 0.12s"),
    say.assistant("고쳤습니다."),
  );
  await open(lab, page);
  await expect(page.getByText("고쳤습니다.")).toBeVisible();
  await expect(page.getByText("속으로 따져 본 내용")).toHaveCount(0);
  await expect(page.getByText("3 passed in 0.12s")).toHaveCount(0);
  await page.getByRole("button", { name: "생각" }).click();
  await expect(page.getByText("속으로 따져 본 내용")).toBeVisible();
  await page.getByRole("button", { name: /Bash/ }).click();
  await expect(page.getByText("3 passed in 0.12s")).toBeVisible();
});

test("an empty conversation says so", async ({ lab, signedIn: page }) => {
  lab.claude("main:0.0");
  await open(lab, page);
  await expect(page.getByText("아직 대화가 없습니다")).toBeVisible();
});

test("attaching files stores them on the server and adds their paths to the message", async ({ lab, signedIn: page }) => {
  append(lab.claude("main:0.0"), say.assistant("준비됐습니다."));
  await open(lab, page);
  await box(page).fill("이 그림을 봐 주세요");
  await page.getByLabel("파일 첨부").setInputFiles([
    { name: "화면 1.png", mimeType: "image/png", buffer: Buffer.from("PNG-ONE") },
    { name: "log.txt", mimeType: "text/plain", buffer: Buffer.from("LOG-TWO") },
  ]);
  await expect(box(page)).toHaveValue(/이 그림을 봐 주세요\n\/.+-화면_1\.png\n\/.+-log\.txt$/);
  const paths = (await box(page).inputValue()).split("\n").slice(1);
  expect(readFileSync(paths[0], "utf8")).toBe("PNG-ONE");
  expect(readFileSync(paths[1], "utf8")).toBe("LOG-TWO");
  expect(paths[0].startsWith(lab.dir)).toBe(true);
  await expect(page.getByRole("button", { name: "보내기" })).toBeEnabled();
});

test("a slash suggests commands and a tap completes the name", async ({ lab, signedIn: page }) => {
  mkdirSync(join(lab.claudeDir, "commands"), { recursive: true });
  writeFileSync(join(lab.claudeDir, "commands", "deploy-staging.md"), "---\ndescription: 스테이징에 올린다\n---\n");
  append(lab.claude("main:0.0"), say.assistant("준비됐습니다."));
  await open(lab, page);
  const options = page.getByRole("listbox", { name: "명령 추천" }).getByRole("option");
  await expect(options).toHaveCount(0);
  await box(page).click();
  await page.keyboard.type("/");
  await expect(options.first()).toBeVisible();
  expect(await options.count()).toBeLessThanOrEqual(8);
  await page.keyboard.type("dep");
  await expect(options).toHaveCount(1);
  await expect(options.first()).toContainText("/deploy-staging");
  await expect(options.first()).toContainText("스테이징에 올린다");
  await options.first().click();
  await expect(box(page)).toHaveValue("/deploy-staging ");
  await expect(box(page)).toBeFocused();
  await expect(options).toHaveCount(0);
  await page.keyboard.type("지금");
  await expect(box(page)).toHaveValue("/deploy-staging 지금");
});

test("the mode button says which mode Claude Code is in", async ({ lab, signedIn: page }) => {
  append(lab.claude("main:0.0"), say.assistant("작업 중입니다."));
  lab.tmux("send-keys", "-t", "main:0.0", "cat", "Enter");
  await open(lab, page);
  const button = page.getByRole("button", { name: "모드 바꾸기" });
  await expect(button).toHaveText("기본");
  await expect(button).toHaveAttribute("data-mode", "default");
  // Claude Code says its mode under the input box; changed there, it shows here by itself.
  lab.tmux("send-keys", "-t", "main:0.0", "-l", "  ⏸ plan mode on (shift+tab to cycle)");
  lab.tmux("send-keys", "-t", "main:0.0", "Enter");
  await expect(button).toHaveText("계획");
  await expect(button).toHaveAttribute("data-mode", "plan");
  await expect(button).toHaveAccessibleName("모드 바꾸기 (지금: 계획)");
});

// A 1x1 PNG.
const DOT = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==";

test("a message sent while Claude worked shows as the user's, also live", async ({ lab, signedIn: page }) => {
  const transcript = lab.claude("main:0.0");
  const queued = (uuid: string, prompt: string) =>
    JSON.stringify({ type: "attachment", uuid, attachment: { type: "queued_command", commandMode: "prompt", prompt, origin: { kind: "human" } } });
  append(transcript, say.user("처음 질문"), say.assistant("답하는 중"), queued("q1", "중간에 보낸 말"));
  await open(lab, page);
  await expect(page.locator(".item-user", { hasText: "중간에 보낸 말" })).toBeVisible();
  append(transcript, queued("q2", "또 보낸 말"));
  await expect(page.locator(".item-user", { hasText: "또 보낸 말" })).toBeVisible();
});

test("a picture that came back from a tool is shown and grows when touched", async ({ lab, signedIn: page }) => {
  const transcript = lab.claude("main:0.0");
  const picture = JSON.stringify({
    type: "user", uuid: "u-pic",
    message: { role: "user", content: [{ type: "tool_result", tool_use_id: "tool-1", content: [{ type: "image", source: { type: "base64", media_type: "image/png", data: DOT } }] }] },
  });
  append(transcript, say.user("그림 보여줘"), say.tool("tool-1", "Read", { file_path: "/made/up.png" }), picture);
  await open(lab, page);
  const image = page.locator(".pictures img");
  await expect(image).toBeVisible();
  await expect.poll(() => image.evaluate((el: HTMLImageElement) => el.naturalWidth)).toBe(1);
  await page.getByRole("button", { name: "그림 크게 보기" }).click();
  await expect(page.locator(".picture")).toHaveAttribute("data-wide", "true");
});

test("when the pane goes on with another session the new one is shown", async ({ lab, signedIn: page }) => {
  append(lab.claude("main:0.0"), say.user("옛 세션의 말"));
  await open(lab, page);
  await expect(page.getByText("옛 세션의 말")).toBeVisible();
  append(lab.claude("main:0.0", { session: "sess-next" }), say.user("새 세션의 말"));
  await expect(page.getByText("새 세션의 말")).toBeVisible({ timeout: 10_000 });
  await expect(page.getByText("옛 세션의 말")).toHaveCount(0);
});

test("an answer stands on the page with no box round it, as wide as the column", async ({ lab, signedIn: page }) => {
  append(lab.claude("main:0.0"), say.user("진행"), say.assistant("### 결과\n\n끝났습니다."));
  await open(lab, page);
  const answer = page.locator(".item-assistant");
  await expect(answer).toBeVisible();
  const look = await answer.evaluate((el) => {
    const style = getComputedStyle(el);
    const row = getComputedStyle(el.parentElement!);
    return { ground: style.backgroundColor, size: style.fontSize, short: el.parentElement!.clientWidth - parseFloat(row.paddingLeft) - parseFloat(row.paddingRight) - el.clientWidth };
  });
  expect(look).toEqual({ ground: "rgba(0, 0, 0, 0)", size: "17px", short: 0 });
  await expect(page.getByText("사용자 응답 대기 중")).toHaveCount(0);
});

test("the pill keeps room for the text with stop and the longest mode beside it", async ({ lab, signedIn: page }) => {
  append(lab.claude("main:0.0"), say.assistant("작업 중입니다."));
  await page.route("**/api/panes/*/mode", (route) => route.fulfill({ contentType: "application/json", body: JSON.stringify({ mode: "accept" }) }));
  await open(lab, page);
  await expect(page.getByRole("button", { name: "중단" })).toBeVisible();
  await expect(page.getByRole("button", { name: /모드 바꾸기/ })).toHaveText("수정 허용");
  expect((await box(page).boundingBox())!.width).toBeGreaterThanOrEqual(140);
  expect((await page.getByTestId("composer-field").boundingBox())!.height).toBeLessThanOrEqual(58);
});

test("a reader further up keeps the place when the connection comes back, and what came meanwhile is there", async ({ lab, signedIn: page }) => {
  const transcript = lab.claude("main:0.0");
  append(transcript, ...talk(40), say.tool("t9", "Bash", { command: "sleep 9" }));
  await open(lab, page);
  await expect.poll(() => atBottom(page)).toBe(true);
  await list(page).evaluate((el) => (el.scrollTop = el.scrollHeight / 2));
  await page.waitForTimeout(500);
  const onTop = () =>
    list(page).evaluate((el) => {
      const edge = el.getBoundingClientRect().top;
      const row = [...el.querySelectorAll<HTMLElement>("[data-testid=item]")]
        .map((one) => ({ text: one.textContent, at: Math.round(one.getBoundingClientRect().top - edge) }))
        .filter((one) => one.at >= 0)
        .sort((one, other) => one.at - other.at)[0];
      return `${row?.text} at ${row?.at}`;
    });
  const was = await onTop();
  lab.stopServer();
  await expect(page.getByText("다시 연결하는 중")).toBeVisible();
  append(transcript, say.result("t9", "done"), ...talk(3, 40));
  await lab.start();
  await expect(page.getByText("다시 연결하는 중")).toBeHidden({ timeout: 8_000 });
  await page.waitForTimeout(1000);
  expect(await onTop()).toBe(was);
  await page.getByRole("button", { name: "최신으로" }).click();
  await expect(page.getByText("답변 42 입니다.")).toBeVisible();
  await expect(page.getByText("답변 41 입니다.")).toHaveCount(1);
  await list(page).evaluate((el) => (el.scrollTop -= 700));
  await expect(page.getByRole("img", { name: "실행 중" })).toHaveCount(0);
});

test("older talk still on its way from the session before does not come into the new one", async ({ lab, signedIn: page }) => {
  append(lab.claude("main:0.0", { session: "sess-old" }), ...talk(120));
  await open(lab, page);
  await expect.poll(() => atBottom(page)).toBe(true);
  let go = () => {};
  const held = new Promise<void>((done) => (go = done));
  let asked = 0;
  await page.route("**/conversation?before=*", async (route) => {
    asked += 1;
    const response = await route.fetch();
    await held;
    await route.fulfill({ response });
  });
  await list(page).evaluate((el) => (el.scrollTop = 0));
  await expect.poll(() => asked).toBe(1);
  append(lab.claude("main:0.0", { session: "sess-new" }), say.user("새 질문"), say.assistant("새 답변"));
  await expect(page.getByText("새 답변")).toBeVisible({ timeout: 10_000 });
  await expect(page.getByTestId("item")).toHaveCount(2);
  go();
  await page.waitForTimeout(800);
  await expect(page.getByTestId("item")).toHaveCount(2);
});

test("older items load in a browser whose address queries do not tell their size (Safari 16)", async ({ lab, signedIn: page }) => {
  await page.addInitScript(() => void Reflect.deleteProperty(URLSearchParams.prototype, "size"));
  append(lab.claude("main:0.0"), ...talk(60));
  await open(lab, page);
  await expect(page.getByText("답변 59 입니다.")).toBeVisible();
  await expect(async () => {
    await list(page).evaluate((el) => (el.scrollTop = 0));
    await expect(page.getByText("질문 0", { exact: true })).toBeVisible({ timeout: 500 });
  }).toPass({ timeout: 10_000 });
});

test("older items still load after the connection broke while some were on their way", async ({ lab, signedIn: page }) => {
  append(lab.claude("main:0.0"), ...talk(120));
  await open(lab, page);
  await expect.poll(() => atBottom(page)).toBe(true);
  let go = () => {};
  const held = new Promise<void>((done) => (go = done));
  let asked = 0;
  await page.route("**/conversation?before=*", async (route) => {
    asked += 1;
    if (asked > 1) return route.continue();
    await held;
    await route.abort();
  });
  await list(page).evaluate((el) => (el.scrollTop = 0));
  await expect.poll(() => asked).toBe(1);
  lab.stopServer();
  await expect(page.getByText("다시 연결하는 중")).toBeVisible();
  go();
  await lab.start();
  await expect(page.getByText("다시 연결하는 중")).toBeHidden({ timeout: 8_000 });
  await expect(async () => {
    await list(page).evaluate((el) => (el.scrollTop = 0));
    await expect(page.getByText("질문 0", { exact: true })).toBeVisible({ timeout: 500 });
  }).toPass({ timeout: 10_000 });
});

test("what is being written stays when Claude Code goes on with another session, and can be sent at once", async ({ lab, signedIn: page }) => {
  append(lab.claude("main:0.0", { session: "sess-old", status: "idle" }), say.user("옛 질문"), say.assistant("옛 답변"));
  await open(lab, page);
  await expect(page.getByText("옛 답변")).toBeVisible();
  await box(page).fill("다음 일");
  await box(page).focus();
  // As after /clear, or a plan taken with a fresh context.
  const next = lab.claude("main:0.0", { session: "sess-new", status: "idle" });
  append(next, say.assistant("새 세션"));
  const sent = page.waitForResponse((response) => response.url().endsWith("/message"));
  await page.getByRole("button", { name: "보내기" }).click();
  expect((await sent).status()).toBe(204);
  await box(page).fill("그다음 일");
  await expect(page.getByText("새 세션", { exact: true })).toBeVisible({ timeout: 10_000 });
  await expect(page.getByText("옛 답변")).toHaveCount(0);
  await expect(box(page)).toHaveValue("그다음 일");
  await expect(box(page)).toBeFocused();
});
