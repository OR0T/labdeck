import { readFileSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { append, expect, say, test, type Lab } from "./fixtures";

/** Draws `screen` in the pane, as Claude Code draws a menu, and writes each key it gets to a log. */
function drawMenu(lab: Lab, screen: string): () => string {
  const script = join(lab.dir, "draw.py");
  const shown = join(lab.dir, "screen.txt");
  const log = join(lab.dir, "keys.log");
  writeFileSync(
    script,
    [
      "import os, sys, tty",
      "screen, log = open(sys.argv[1]).read(), sys.argv[2]",
      'sys.stdout.write("\\x1b[2J\\x1b[H" + screen.replace("\\n", "\\r\\n")); sys.stdout.flush()',
      "tty.setraw(0)",
      "while True:",
      "    key = os.read(0, 8)",
      '    with open(log, "a") as out: out.write(repr(key) + "\\n")',
    ].join("\n"),
  );
  writeFileSync(shown, screen);
  writeFileSync(log, "");
  lab.tmux("send-keys", "-t", "main:0.0", `python3 ${script} ${shown} ${log}`, "Enter");
  return () => readFileSync(log, "utf8");
}

const QUESTION = `──────────────────────────────────────────
  Ask · 방향
  어느 쪽으로 할까요?
  ❯ 1. A안
       A안 설명
    2. B안
       B안 설명
    3. Type something else
  ↑/↓ to navigate · enter to select · esc to cancel
`;

const PERMISSION = `──────────────────────────────────────────
 Bash command
 Remove the build folder
 rm -rf build
 Do you want to proceed?
 ❯ 1. Yes
   2. Yes, and don't ask again for: rm *
   3. No
 tab to amend · esc to cancel
`;

/** Asks in the pane as Claude Code does, with a stand-in that answers to keys as it does; gives what was answered. */
function ask(lab: Lab, title: string, options: string[], under?: "Next" | "Submit"): () => string {
  const question = join(lab.dir, "question.json");
  const log = join(lab.dir, "answer.log");
  writeFileSync(question, JSON.stringify({ head: "Ask · 방향", title, options, under }));
  writeFileSync(log, "");
  // The transcript has no question until it is answered: the session's own file says that one waits.
  append(lab.claude("main:0.0", { status: "waiting", waitingFor: "input needed" }), say.user("진행"));
  lab.tmux("send-keys", "-t", "main:0.0", `python3 ${resolve("../server/tests/common/form.py")} ${question} ${log}`, "Enter");
  return () => readFileSync(log, "utf8");
}

const sheet = (page: import("@playwright/test").Page) => page.getByRole("group", { name: "Claude의 선택지" });

test("a question waiting on screen is answered with a tap", async ({ lab, signedIn: page }) => {
  append(lab.claude("main:0.0"), say.user("진행"), say.question("q1", "어느 쪽으로 할까요?", ["A안", "B안"]));
  const keys = drawMenu(lab, QUESTION);
  await expect.poll(() => lab.screen("main:0.0")).toContain("esc to cancel");
  await page.goto(`${lab.url}/s/main`);
  await expect(sheet(page).getByText("어느 쪽으로 할까요?")).toBeVisible();
  await expect(sheet(page).getByRole("button", { name: /A안/ })).toBeVisible();
  await sheet(page).getByRole("button", { name: /B안/ }).click();
  await expect.poll(keys).toBe("b'2'\n");
  await expect(page.getByRole("button", { name: "터미널에서 답하기" })).toBeVisible();
});

test("a permission prompt says what it would run, and Yes is sent as 1", async ({ lab, signedIn: page }) => {
  append(lab.claude("main:0.0"), say.user("지워 줘"), say.tool("t1", "Bash", { command: "rm -rf build" }));
  const keys = drawMenu(lab, PERMISSION);
  await expect.poll(() => lab.screen("main:0.0")).toContain("esc to cancel");
  await page.goto(`${lab.url}/s/main`);
  // The transcript says "working" for a few seconds yet; the menu on screen is what counts.
  await expect(sheet(page).getByText("rm -rf build")).toBeVisible({ timeout: 15_000 });
  await expect(sheet(page).getByText("Do you want to proceed?")).toBeVisible();
  await sheet(page).getByRole("button", { name: "Yes", exact: true }).click();
  await expect.poll(keys).toBe("b'1'\n");
});

test("check boxes show what is ticked, and Next moves on", async ({ lab, signedIn: page }) => {
  const answered = ask(lab, "토핑?", ["햄", "달걀"], "Next");
  await expect.poll(() => lab.screen("main:0.0")).toContain("esc to cancel");
  await page.goto(`${lab.url}/s/main`);
  await sheet(page).getByRole("checkbox", { name: /햄/ }).click();
  await expect(sheet(page).getByRole("checkbox", { name: /햄/ })).toBeChecked();
  await expect(sheet(page).getByRole("checkbox", { name: /달걀/ })).not.toBeChecked();
  await sheet(page).getByRole("button", { name: "다음" }).click();
  await expect.poll(answered).toBe('["햄"]\n');
});

test("an answer of one's own is written here, and is kept until it is taken", async ({ lab, signedIn: page }, info) => {
  const answered = ask(lab, "어느 쪽으로 할까요?", ["A안", "B안"]);
  await expect.poll(() => lab.screen("main:0.0")).toContain("esc to cancel");
  await page.goto(`${lab.url}/s/main`);
  await sheet(page).getByRole("button", { name: "직접 쓰기" }).click();
  const box = sheet(page).getByRole("textbox", { name: "직접 쓰는 답" });
  await expect(box).toBeFocused();
  await expect(sheet(page).getByRole("button", { name: "보내기" })).toBeDisabled();
  await box.fill("둘 다 아님\n1. 먼저 C안");
  await info.attach("writing", { body: await page.screenshot(), contentType: "image/png" });
  // A second tap and a reload leave what is written.
  await sheet(page).getByRole("button", { name: "직접 쓰기" }).click();
  await page.reload();
  await expect(box).toHaveValue("둘 다 아님\n1. 먼저 C안");
  await sheet(page).getByRole("button", { name: "보내기" }).click();
  await expect.poll(answered).toBe('"둘 다 아님\\n1. 먼저 C안"\n');
  await expect(box).toHaveCount(0);
  expect(await page.evaluate(() => Object.keys(localStorage).filter((key) => key.startsWith("labdeck.answer.")))).toEqual([]);
});

test("an answer of one's own goes beside the ticked boxes, and all are handed in", async ({ lab, signedIn: page }) => {
  const answered = ask(lab, "토핑?", ["햄", "달걀"], "Submit");
  await expect.poll(() => lab.screen("main:0.0")).toContain("esc to cancel");
  await page.goto(`${lab.url}/s/main`);
  await sheet(page).getByRole("button", { name: "직접 쓰기" }).click();
  await sheet(page).getByRole("textbox", { name: "직접 쓰는 답" }).fill("치즈");
  await sheet(page).getByRole("button", { name: "넣기" }).click();
  await expect(sheet(page).getByRole("checkbox", { name: "치즈" })).toBeChecked();
  await sheet(page).getByRole("checkbox", { name: /달걀/ }).click();
  await expect(sheet(page).getByRole("checkbox", { name: /달걀/ })).toBeChecked();
  await sheet(page).getByRole("button", { name: "보내기" }).click();
  await expect.poll(answered).toBe('["달걀", "치즈"]\n');
});

test("Enter on a keyboard sends the answer, Shift+Enter breaks the line", async ({ lab, signedIn: page }, info) => {
  test.skip(info.project.name !== "tablet", "on a phone Enter breaks the line");
  const answered = ask(lab, "어느 쪽으로 할까요?", ["A안", "B안"]);
  await expect.poll(() => lab.screen("main:0.0")).toContain("esc to cancel");
  await page.goto(`${lab.url}/s/main`);
  await sheet(page).getByRole("button", { name: "직접 쓰기" }).click();
  await page.keyboard.type("하나");
  await page.keyboard.press("Shift+Enter");
  await page.keyboard.type("둘");
  await page.keyboard.press("Enter");
  await expect.poll(answered).toBe('"하나\\n둘"\n');
});
