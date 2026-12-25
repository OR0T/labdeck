import { execFile, execFileSync } from "node:child_process";
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { ProgramsOverview, Workspace } from "../src/programs/types";
import { BINARY, expect, keyHeader, Lab, test } from "./fixtures";

const REAL_XPRA = process.env.LABDECK_TEST_XPRA ?? "";
const REAL_HTML = "/usr/share/xpra/www";
const PYTHON = "/usr/bin/python3";

/** One line of text in a window; what is in it is also in a file. Arguments: the file, the title, the place. */
const ENTRY = `
import tkinter as tk, sys
r = tk.Tk(); r.title(sys.argv[2]); r.geometry(sys.argv[3]); v = tk.StringVar()
e = tk.Entry(r, textvariable=v, width=60, font=("TkFixedFont", 14)); e.pack(); e.focus_set()
v.trace_add("write", lambda *a: open(sys.argv[1], "w").write(v.get())); r.mainloop()
`;

function works() {
  if (!existsSync(REAL_XPRA) || !existsSync(join(REAL_HTML, "index.html"))) return false;
  try {
    execFileSync(PYTHON, ["-c", "import tkinter"], { stdio: "ignore" });
    return true;
  } catch {
    return false;
  }
}

test("real xpra: a person and an agent type in two windows, and no letter goes astray", async ({ page }, testInfo) => {
  test.skip(testInfo.project.name !== "tablet", "one screen is enough");
  test.skip(!works(), "LABDECK_TEST_XPRA is not set, or xpra-html5 or python3-tk is missing");
  test.setTimeout(180_000);
  const lab = new Lab();
  lab.env = { LABDECK_XPRA: REAL_XPRA, LABDECK_XPRA_HTML: REAL_HTML, LABDECK_XPRA_LOGIN_ENV: "0", LABDECK_XPRA_DISPLAY_BASE: "700" };
  let headers = {};
  const api = (path: string) => `${lab.url}/api/programs${path}`;
  const all = async () => ((await (await page.request.get(api(""), { headers })).json()) as ProgramsOverview).workspaces;
  try {
    await lab.start();
    await lab.signIn(page);
    await page.goto(`${lab.url}/programs`);
    headers = await keyHeader(page);
    const made = (await (await page.request.post(api("/workspaces"), { headers, data: {} })).json()) as Workspace;
    await expect.poll(async () => (await all())[0].display.state, { timeout: 60_000 }).toBe("on");
    writeFileSync(join(lab.home, "entry.py"), ENTRY);
    const text = (name: string) => (existsSync(join(lab.home, name)) ? readFileSync(join(lab.home, name), "utf8") : "");
    for (const [name, place] of [["agents", "+40+60"], ["persons", "+40+360"]]) {
      const line = `${PYTHON} ${join(lab.home, "entry.py")} ${join(lab.home, name)} ${name} ${place} &`;
      lab.tmux("send-keys", "-t", made.terminal!.pane, "-l", line);
      lab.tmux("send-keys", "-t", made.terminal!.pane, "Enter");
    }

    // The programs' page alone in a frame, whatever labdeck's own screen looks like round it.
    const { name } = (await (await page.request.post(api(`/workspaces/${made.id}/open`), { headers, data: { viewer: "e2e", take: true } })).json()) as { name: string };
    await page.evaluate((src) => {
      const frame = document.createElement("iframe");
      frame.src = src;
      frame.style.cssText = "position:fixed;inset:0;width:100%;height:100%;border:0;z-index:99999;background:#fff";
      document.body.append(frame);
    }, `http://${name}.labdeck.localhost:${lab.port}/index.html?floating_menu=false&sound=false&clipboard=true&steal=true&encoding=webp&keyboard_layout=us`);
    const frame = page.frameLocator(`iframe[src*="${name}"]`);
    const persons = frame.locator("div.window").filter({ hasText: "persons" }).locator("canvas");
    await expect(persons).toBeVisible({ timeout: 60_000 });
    await expect(frame.locator("div.window canvas")).toHaveCount(2, { timeout: 60_000 });

    const agent = (...args: string[]) => {
      const answer = new Promise<string>((done, fail) => {
        execFile(BINARY, ["tool", ...args], { env: { ...process.env, LABDECK_WORKSPACE: join(lab.dir, "state/xpra/w", made.id) } }, (error, out, err) => (error ? fail(new Error(out + err)) : done(out)));
      });
      // A refusal counts where it is awaited. Before that it would end the run without the cleaning up.
      answer.catch(() => {});
      return answer;
    };
    /** Types as an agent does: it looks, thinks, and begins again when the person was there meanwhile. */
    const types = async (window: string, words: string) => {
      await agent("look", window);
      for (;;) {
        await new Promise((done) => setTimeout(done, 800));
        try {
          return await agent("type", "--window", window, words);
        } catch (refused) {
          // A new picture came with it.
          if (!String(refused).includes("Nothing was sent")) throw refused;
        }
      }
    };
    const id = (await agent("windows")).split("\n").find((line) => line.includes('"agents"'))!.split(" ")[0];
    const box = (await persons.boundingBox())!;
    await page.mouse.click(box.x + box.width / 2, box.y + box.height / 2);
    let [agents, person] = ["", ""];
    for (let round = 0; round < 4; round++) {
      // The person types in bursts for as long as the agent is at it: it needs a pause of theirs
      // that is long enough to look and to type, and they go on whenever they like.
      let typing = true;
      const typed = types(id, `Agent_${round};`).finally(() => (typing = false));
      typed.catch(() => {});
      do {
        await page.keyboard.type("the person types ", { delay: 25 });
        person += "the person types ";
        await page.waitForTimeout(3000 + round * 400);
      } while (typing);
      await typed;
      agents += `Agent_${round};`;
      // Hangul of both goes over the one clipboard: the person's when the keyboard has put a
      // syllable together, the agent's when the person has paused.
      const pasted = types(id, `에${round};`);
      pasted.catch(() => {});
      await page.waitForTimeout(round * 300);
      await frame.locator("#labdeck-ime").evaluate((field: HTMLTextAreaElement, data) => {
        field.value = data;
        field.dispatchEvent(new CompositionEvent("compositionend", { data, bubbles: true }));
      }, `주${round}`);
      person += `주${round}`;
      await expect.poll(() => text("persons"), { timeout: 20_000 }).toBe(person);
      await pasted;
      agents += `에${round};`;
      await expect.poll(() => text("agents"), { timeout: 20_000 }).toBe(agents);
    }
    expect(text("persons")).toBe(person);
  } finally {
    // The display would outlive the server.
    for (const { id } of await all().catch(() => [])) await page.request.delete(api(`/workspaces/${id}`), { headers }).catch(() => {});
    lab.cleanup();
  }
});
