import { once } from "node:events";
import { mkdirSync, readFileSync, realpathSync, symlinkSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import type { AddressInfo } from "node:net";
import { isAbsolute, join } from "node:path";
import type { ProgramsOverview } from "../src/programs/types";
import { expect, keyHeader, Lab, test } from "./fixtures";

// LABDECK_TEST_CODEX=/absolute/path/to/npm/bin/codex playwright test codex-workspace --project=tablet
const cli = process.env.LABDECK_TEST_CODEX ?? "";
test.skip(process.platform !== "linux" || !isAbsolute(cli), "requires an installed Linux npm Codex CLI");

const turns = [
  ["Check the first sample", "First sample checked"],
  ["두 번째 표본도 확인해 줘", "두 번째 표본도 확인했습니다"],
];

test("Programs keeps the running terminal while switching Claude to real npm Codex", async ({ page }, info) => {
  test.skip(info.project.name !== "tablet", "one Chromium screen is enough");
  test.setTimeout(150_000);
  expect(realpathSync(cli)).toMatch(/\/@openai\/codex\/bin\/codex\.js$/);

  let calls = 0;
  let labdeckTools = false;
  const mock = createServer((req, res) => {
    if (req.method !== "POST" || req.url !== "/responses" || "authorization" in req.headers) {
      res.writeHead(403).end();
      return;
    }
    const id = String(++calls);
    let body = "";
    req.setEncoding("utf8").on("data", chunk => body += chunk).on("end", () => {
      const { input, tools } = JSON.parse(body);
      // The CLI may also ask for a title. Only the latest user message earns a test answer.
      const content = Array.isArray(input) ? input.filter(item => item.role === "user").at(-1)?.content : input;
      const texts = Array.isArray(content) ? content.map(part => part.text) : [content];
      const turn = turns.find(([prompt]) => texts.includes(prompt));
      if (turn && /"name":"mcp__labdeck(?:__[^"]+)?"/.test(JSON.stringify(tools ?? []))) labdeckTools = true;
      const msg = { id: `msg_${id}`, type: "message", role: "assistant",
        content: [{ type: "output_text", text: turn?.[1] ?? "Local title" }] };
      res.writeHead(200, { "Content-Type": "text/event-stream" });
      for (const event of [
        { type: "response.created", response: { id: `resp_${id}` } },
        { type: "response.output_item.done", output_index: 0, item: msg },
        { type: "response.completed", response: { id: `resp_${id}`, output: [msg] } },
      ]) res.write(`event: ${event.type}\ndata: ${JSON.stringify(event)}\n\n`);
      res.end();
    });
  });

  const lab = new class extends Lab {
    // Follow the real npm launcher and its child in our private tmux panes.
    override get procDir() { return "/proc"; }
  }();
  try {
    mock.listen(0, "127.0.0.1");
    await once(mock, "listening");
    const bin = join(lab.home, "bin");
    mkdirSync(bin, { recursive: true });
    symlinkSync(process.execPath, join(bin, "node"));
    symlinkSync(cli, join(bin, "codex"));
    writeFileSync(join(bin, "claude"), '#!/bin/sh\nread -r name < /proc/$$/comm\necho "fixture: $name"\nread -r reply\n', { mode: 0o755 });
    lab.inHome(".codex/config.toml", `model_provider = "test"
model = "gpt-5"
check_for_update_on_startup = false
[projects.${JSON.stringify(realpathSync(lab.home))}]
trust_level = "trusted"
[model_providers.test]
name = "test"
base_url = "http://127.0.0.1:${(mock.address() as AddressInfo).port}"
wire_api = "responses"
[analytics]
enabled = false
`);
    lab.env = { LABDECK_XPRA: "", LABDECK_XPRA_LOGIN_ENV: "0", PATH: `${bin}:/usr/bin:/bin` };
    // Pin every new shell as well as server discovery. Keep the real npm launcher and job control.
    lab.tmux("new-session", "-d", "-s", "bootstrap", "-c", lab.home, "/usr/bin/env", "-i", "/bin/sh");
    lab.tmux("set-environment", "-g", "HOME", lab.home);
    lab.tmux("set-option", "-g", "default-shell", "/bin/sh");
    lab.tmux("set-option", "-g", "default-command", [
      'exec /usr/bin/env -i HOME="$HOME" CODEX_HOME="$HOME/.codex" PATH="$HOME/bin:/usr/bin:/bin"',
      'LABDECK_WORKSPACE="$LABDECK_WORKSPACE" SHELL=/bin/sh TERM=xterm-256color LANG=C.UTF-8',
      "NO_PROXY=127.0.0.1 ALL_PROXY=http://127.0.0.1:1 HTTP_PROXY=http://127.0.0.1:1 HTTPS_PROXY=http://127.0.0.1:1 /bin/sh -i",
    ].join(" "));
    await lab.start();
    await page.addInitScript(() => {
      localStorage.setItem("labdeck.layout", '"classic"');
      localStorage.setItem("labdeck.term.tools", '"show"');
    });
    await lab.signIn(page);
    await page.goto(`${lab.url}/programs`);
    await page.getByRole("button", { name: "새 작업 공간", exact: true }).click();
    const terminal = page.getByTestId("workspace-terminal");
    await expect(terminal.getByTestId("terminal")).toHaveAttribute("data-cols", /\d+/);
    const headers = await keyHeader(page);
    const workspace = async () => {
      const data: ProgramsOverview = await (await page.request.get(`${lab.url}/api/programs`, { headers })).json();
      return data.workspaces[0];
    };
    const first = await workspace();
    expect(first.agent).toBeNull();
    expect(first.folder).toBe(realpathSync(lab.home));
    const pane = first.terminal!.pane;
    const line = terminal.getByLabel("명령 입력");
    await line.fill("sleep 300");
    await line.press("Enter");
    const command = () => lab.tmux("display-message", "-p", "-t", pane, "#{pane_current_command}");
    await expect.poll(command).toBe("sleep");
    const shell = lab.tmux("display-message", "-p", "-t", pane, "#{pane_pid}");
    const children = () => readFileSync(`/proc/${shell}/task/${shell}/children`, "utf8").trim();
    const program = children();
    expect(program).toMatch(/^\d+$/);

    await page.getByRole("button", { name: "AI 연결", exact: true }).click();
    await page.getByRole("button", { name: "Claude 시작" }).click();
    const agent = page.getByTestId("agent");
    const change = agent.getByRole("button", { name: "AI 변경, 현재 Claude" });
    await expect(change).toBeVisible({ timeout: 15_000 });
    const old = (await workspace()).agent!;
    expect(lab.screen(old.pane)).toContain("fixture: claude");
    await change.click();
    const dialog = page.getByRole("dialog");
    await dialog.getByRole("button", { name: "Codex", exact: true }).click();
    await dialog.getByRole("button", { name: "끝내고 변경" }).click();
    await expect(agent.getByRole("button", { name: "AI 변경, 현재 Codex" })).toBeVisible({ timeout: 15_000 });
    const now = await workspace();
    expect(now.terminal).toEqual(first.terminal);
    expect(children()).toBe(program);
    const codex = now.agent!.pane;
    expect(codex).not.toBe(old.pane);
    const panes = () => lab.tmux("list-panes", "-a", "-F", "#{pane_id}").split("\n");
    expect(panes()).not.toContain(old.pane);

    const composer = () => {
      const [row, ...screen] = lab.tmux("display-message", "-p", "-t", codex, "#{cursor_y}", ";", "capture-pane", "-p", "-t", codex).split("\n");
      return screen[Number(row)]?.trim();
    };
    const send = agent.getByRole("button", { name: "보내기", exact: true });
    for (const [index, [prompt, answer]] of turns.entries()) {
      await expect.poll(composer, { timeout: 30_000 }).toMatch(/^›(?: Ask Codex to do anything| Ask a follow-up question)?$/);
      await agent.getByLabel("메시지", { exact: true }).fill(prompt);
      await expect(send).toBeEnabled({ timeout: 15_000 });
      if (index === 0) expect(calls).toBe(0);
      const sent = page.waitForResponse(r => r.url().endsWith(`/api/panes/${encodeURIComponent(codex)}/message`) && r.request().method() === "POST");
      await send.click();
      const response = await sent;
      expect(response.status(), response.ok() ? undefined : await response.text()).toBe(204);
      await expect(agent.getByText(answer, { exact: true })).toBeVisible({ timeout: 30_000 });
      await expect(agent.getByText(prompt, { exact: true })).toBeVisible();
    }
    expect(labdeckTools, "Labdeck MCP tools in the Responses request").toBe(true);
    await agent.getByRole("button", { name: "끝내기" }).click();
    await dialog.getByRole("button", { name: "끝내기" }).click();
    await expect(page.getByTestId("agent-start")).toBeVisible();
    expect(await workspace()).toMatchObject({ id: first.id, terminal: first.terminal, agent: null });
    expect(panes()).not.toContain(codex);
    expect(command()).toBe("sleep");
    expect(children()).toBe(program);
  } finally {
    mock.close();
    lab.cleanup();
  }
});
