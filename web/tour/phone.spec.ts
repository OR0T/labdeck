import { mkdirSync } from "node:fs";
import { join } from "node:path";
import { append, expect, say, test } from "../e2e/fixtures";
import { FRAMES, Film, busy, conversation, disguise, machine, shell } from "./made-up";

test("the phone: sessions, a conversation, the terminal and the server", async ({ lab, page }) => {
  const shots = join(FRAMES, "phone");
  mkdirSync(shots, { recursive: true });
  machine(lab);
  const rest = busy(lab);
  shell(lab);
  lab.tmux("new-session", "-d", "-s", "paper", "-n", "write", "/bin/sh");
  lab.tmux("new-session", "-d", "-s", "sweep", "-n", "lr", "/bin/sh");
  const transcript = conversation(lab);
  await lab.signIn(page);
  await disguise(page, lab);

  await page.goto(`${lab.url}/sessions`);
  await expect(page.getByRole("heading", { name: "세션" })).toBeVisible();
  await expect(page.getByText("sweep")).toBeVisible();
  await page.screenshot({ path: join(shots, "1-sessions.png") });

  await page.goto(`${lab.url}/s/main`);
  await expect(page.getByTestId("conversation")).toBeVisible();
  await expect(page.getByText("13 epoch부터")).toBeVisible();
  await page.screenshot({ path: join(shots, "2-conversation.png") });

  // A turn arriving while the conversation is open.
  const film = new Film("chat");
  await film.still(page, 1200);
  append(transcript, say.user("끝났어?"));
  await expect(page.getByText("끝났어?")).toBeVisible();
  await film.roll(page, 500);
  await film.still(page, 900);
  append(transcript, say.tool("t3", "Bash", { command: "tail -n 1 runs/exp7/train.log" }));
  await film.roll(page, 500);
  await film.still(page, 900);
  append(transcript, say.result("t3", "epoch 30/30  loss 0.118  acc 0.923\n"), say.assistant("끝났습니다. 30 epoch에서 정확도 **0.923**입니다."));
  await expect(page.getByText("끝났습니다.")).toBeVisible();
  await film.roll(page, 500);
  await film.still(page, 3000);

  await page.getByRole("button", { name: "터미널", exact: true }).click();
  await expect(page.getByTestId("terminal")).toHaveAttribute("data-cols", /\d+/);
  lab.tmux("send-keys", "-t", "main:0.0", "sh train.sh", "Enter");
  await expect(page.locator(".xterm-rows")).toContainText("epoch 6/30");
  await page.screenshot({ path: join(shots, "3-terminal.png") });

  await page.goto(`${lab.url}/machine`);
  await expect(page.getByTestId("meter-memory")).toBeVisible();
  await page.waitForTimeout(2500);
  await page.screenshot({ path: join(shots, "4-server.png") });
  rest();
});
