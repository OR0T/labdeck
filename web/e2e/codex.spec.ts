import { copyFileSync, mkdirSync, symlinkSync, unlinkSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { append, expect, test, type Lab } from "./fixtures";

function codex(lab: Lab, prompt: string) {
  // A synthetic terminal and process table. No Codex login or model required.
  const exe = join(lab.dir, "codex");
  copyFileSync("/bin/cat", exe);
  lab.tmux("respawn-pane", "-k", "-t", "main:0.0", `printf '%b' '${prompt}'; exec ${exe}`);
  const pid = lab.tmux("display-message", "-p", "-t", "main:0.0", "#{pane_pid}");
  const dir = join(lab.procDir, pid);
  mkdirSync(join(dir, "fd"), { recursive: true });
  writeFileSync(join(dir, "stat"), `${pid} (codex) S 1 ${pid} ${pid} 12 ${pid} 0 0 0 0 0 0 0 0 0 20 0 1 0 123 0\n`);
  writeFileSync(join(dir, "cmdline"), "codex\0");
  const sessions = join(lab.home, ".codex/sessions/2026/12/28");
  mkdirSync(sessions, { recursive: true });
  return (id: string, text: string, fd = "4") => {
    const path = join(sessions, `rollout-2026-12-28T10-20-30-${id}.jsonl`);
    const record = (type: string, payload: object) => JSON.stringify({ type, payload, timestamp: "2026-12-28T10:20:30Z" });
    append(path, record("session_meta", { id, source: "cli" }),
      record("response_item", { type: "message", role: "user", content: [{ type: "input_text", text: "hidden env" }] }),
      record("event_msg", { type: "item_completed", item: { type: "UserMessage", content: [{ type: "Text", text }] } }),
      record("event_msg", { type: "task_complete" }));
    const link = join(dir, "fd", fd);
    symlinkSync(path, link);
    return { path, unlink: () => unlinkSync(link) };
  };
}

test("Codex shows the right thread, updates live and isolates a draft on resume", async ({ lab, signedIn: page }) => {
  const attach = codex(lab, "› ");
  const first = attach("first", "원격 실험 확인");
  await page.goto(`${lab.url}/s/main`);
  await expect(page.getByText("원격 실험 확인", { exact: true })).toBeVisible();
  await expect(page.getByText("hidden env")).toHaveCount(0);
  const box = page.getByLabel("메시지", { exact: true });
  await box.fill("미발송 초안");
  await page.getByRole("button", { name: "Codex 명령 보기" }).click();
  await expect(page.getByText("/permissions", { exact: true })).toBeVisible();
  await expect(box).toHaveValue("미발송 초안");
  append(first.path, JSON.stringify({type:"event_msg", payload:{type:"agent_message", message:"실험 완료"}}));
  await expect(page.getByText("실험 완료", { exact: true })).toBeVisible();
  first.unlink();
  attach("next", "새 대화입니다");
  await expect(page.getByText("새 대화입니다", { exact: true })).toBeVisible();
  await expect(box).toHaveValue("");
  await expect(page.getByText("원격 실험 확인")).toHaveCount(0);
});

test("Codex shows the exact command and rejects a stale approval", async ({ lab, signedIn: page }) => {
  const attach = codex(lab, "Would you like to run the following command?\\n$ echo sample\\n› 1. Yes, proceed (y)\\n  2. No (esc)\\nPress enter to confirm or esc to cancel");
  const first = attach("asked", "선택 대기");
  await page.goto(`${lab.url}/s/main`);
  const yes = page.getByRole("button", { name: /Yes, proceed/ });
  await expect(yes).toBeVisible();
  await expect(page.getByText("$ echo sample", { exact: true })).toBeVisible();
  await page.route("**/menu", async (route) => {
    if (route.request().method() === "POST") {
      first.unlink();
      attach("replaced", "또 다른 대화");
    }
    await route.continue();
  });
  const response = page.waitForResponse(r => r.url().endsWith("/menu") && r.request().method() === "POST");
  await yes.click();
  expect((await response).status()).toBe(409);
});
