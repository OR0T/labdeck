import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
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

const CHECK_BOXES = `──────────────────────────────────────────
  Ask  색 ✔   토핑   Submit
  토핑?
  ❯ 1. [ ] 햄
           햄
    2. [✔] 달걀
           달걀
    3. [ ] Type something else
       Next
  ↑/↓ to navigate · ←/→ to switch · space to toggle · esc to cancel
`;

const sheet = (page: import("@playwright/test").Page) => page.getByRole("group", { name: "Claude의 선택지" });

test("a question waiting on screen is answered with a tap", async ({ lab, signedIn: page }) => {
  append(lab.claude("main:0.0"), say.user("진행"), say.question("q1", "어느 쪽으로 할까요?", ["A안", "B안"]));
  const keys = drawMenu(lab, QUESTION);
  await expect.poll(() => lab.screen("main:0.0")).toContain("esc to cancel");
  await page.goto(`${lab.url}/s/main`);
  await expect(sheet(page).getByText("어느 쪽으로 할까요?")).toBeVisible();
  await expect(sheet(page).getByRole("button", { name: /A안/ })).toBeVisible();
  // What follows is typed, so it stays the terminal's.
  await expect(sheet(page).getByRole("button", { name: /Type something else/ })).toHaveCount(0);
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
  append(lab.claude("main:0.0"), say.user("골라"), say.question("q1", "토핑?", ["햄", "달걀"]));
  const keys = drawMenu(lab, CHECK_BOXES);
  await expect.poll(() => lab.screen("main:0.0")).toContain("esc to cancel");
  await page.goto(`${lab.url}/s/main`);
  await expect(sheet(page).getByRole("checkbox", { name: /달걀/ })).toBeChecked();
  await expect(sheet(page).getByRole("checkbox", { name: /햄/ })).not.toBeChecked();
  await sheet(page).getByRole("checkbox", { name: /햄/ }).click();
  await expect.poll(keys).toBe("b'1'\n");
  await sheet(page).getByRole("button", { name: "다음" }).click();
  await expect.poll(keys).toBe("b'1'\nb'\\x1b[C'\n");
});
