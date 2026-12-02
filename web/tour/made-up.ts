import { mkdirSync, rmSync, writeFileSync } from "node:fs";
import { hostname, userInfo } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import type { Page } from "@playwright/test";
import { append, say, type Lab } from "../e2e/fixtures";

const here = dirname(fileURLToPath(import.meta.url));
/** Where the tour leaves its pictures, for gif.py to put together into docs/images. */
export const FRAMES = resolve(here, "../test-results/tour");

/**
 * Shows a made-up host, account and home in place of those of the machine the pictures are taken on.
 * A screen that sends a path back to the server keeps the real home, which it does not show.
 */
export async function disguise(page: Page, lab: Lab, home = true) {
  const swaps: [string, string][] = [[hostname(), "lab-server"], [userInfo().username, "you"]];
  if (home) swaps.unshift([lab.home, "/home/you"]);
  await page.route("**/api/**", async (route) => {
    try {
      const response = await route.fetch();
      if (!(response.headers()["content-type"] ?? "").includes("json")) return await route.fulfill({ response });
      let body = await response.text();
      for (const [real, shown] of swaps) body = body.split(real).join(shown);
      await route.fulfill({ response, body });
    } catch {
      // The page was closed while this one was on its way.
    }
  });
}

const KB_PER_GIB = 1024 * 1024;

/** Keeps the made-up machine about half busy until the returned function is called. */
export function busy(lab: Lab): () => void {
  let [turns, user] = [0, 4200];
  const timer = setInterval(() => {
    turns += 1;
    user += 40 + (turns % 5) * 6;
    lab.cpu(user, 600 + turns * 6, 5200 + turns * 50);
  }, 300);
  return () => clearInterval(timer);
}

/** A machine with two GPUs, a training job in the pane main:0.0 and an AI subscription in use. */
export function machine(lab: Lab) {
  lab.cpu(4200, 600, 5200);
  lab.proc("meminfo", `MemTotal: ${128 * KB_PER_GIB} kB\nMemAvailable: ${71 * KB_PER_GIB} kB\n`);
  lab.proc("loadavg", "6.10 5.42 4.80 3/812 4242\n");
  const shell = Number(lab.tmux("display-message", "-p", "-t", "main:0.0", "#{pane_pid}"));
  lab.process({ pid: shell, comm: "sh", foreground: 500 });
  lab.process({ pid: 500, comm: "python", group: 500, session: shell, foreground: 500, ticks: 90000, start: 200, pages: 2_400_000, command: ["python", "train.py", "--epochs", "30"] });
  lab.gpus(
    "0, GPU-aaa, NVIDIA RTX A6000, 92, 38120, 49140, 71\n1, GPU-bbb, NVIDIA RTX A6000, 8, 1210, 49140, 43\n",
    "GPU-aaa, 500, 38120\n",
  );
  const now = Math.floor(Date.now() / 1000);
  const window = (pct: number, hours: number) => ({ pct, resets_at: now + hours * 3600, t: now - 5 });
  lab.inHome(".cache/xu/claude-usage.json", JSON.stringify({ current: "a", accounts: { a: { plan: "Max 20x", five_hour: window(42, 2.5), seven_day: window(63, 80) } }, sessions: {} }));
}

/** A shell with a short prompt in a project folder, and a script that looks like a training run. */
export function shell(lab: Lab) {
  lab.inHome("proj/train.sh", 'for e in 1 2 3 4 5 6; do echo "epoch $e/30  loss 0.$((91 - e * 9))  acc 0.$((52 + e * 6))  1m 12s"; sleep 0.45; done\n');
  lab.tmux("send-keys", "-t", "main:0.0", `cd ${join(lab.home, "proj")}; PS1='lab:~/proj$ '; clear`, "Enter");
}

/** A conversation with Claude Code in the pane main:0.0; returns its transcript. */
export function conversation(lab: Lab): string {
  const transcript = lab.claude("main:0.0", { status: "idle" });
  append(
    transcript,
    say.user("학습이 12 epoch에서 멈췄어. 로그 보고 원인 알려줘."),
    say.thinking("로그의 마지막 줄부터 확인한다."),
    say.tool("t1", "Bash", { command: "tail -n 5 runs/exp7/train.log" }),
    say.result("t1", "epoch 12/30  loss 0.212  acc 0.871\nRuntimeError: CUDA out of memory. Tried to allocate 2.00 GiB\n"),
    say.assistant("GPU 메모리가 부족해서 멈췄습니다.\n\n- 12 epoch에서 검증 배치가 `256`으로 커지면서 2 GiB를 더 요청했습니다.\n- GPU 0은 이미 38 GB를 쓰고 있었습니다.\n\n`--eval-batch 64`로 다시 시작하면 됩니다."),
    say.user("그렇게 다시 돌려줘."),
    say.tool("t2", "Bash", { command: "python train.py --resume runs/exp7 --eval-batch 64" }),
    say.result("t2", "resumed from epoch 12\nepoch 13/30  loss 0.204  acc 0.875\n"),
    say.assistant("13 epoch부터 이어서 돌고 있습니다. 끝나면 알려드리겠습니다."),
  );
  return transcript;
}

const escape = (text: string) => text.replace(/[\\()]/g, (c) => `\\${c}`);

/** A one-page PDF that looks like the first page of a paper. Every word of it is made up. */
export function paper(): Buffer {
  const body = [
    "Routing congestion is usually predicted after placement, when most of the",
    "decisions that cause it can no longer be changed. We ask how early a useful",
    "prediction can be made. On a made-up benchmark of forty designs, a model that",
    "sees only the netlist and the floorplan ranks congested regions nearly as",
    "well as one that sees the placed design, and it answers in seconds.",
    "",
    "The result suggests that a floorplan can be scored for routability before",
    "any cell is placed, which makes a search over floorplans practical.",
  ];
  const lines = ["BT", "/F2 15 Tf 48 520 Td (How Early Can Routing Congestion Be Predicted?) Tj", "/F1 9 Tf 0 -22 Td (A. Author, B. Author and C. Author) Tj", "/F2 10 Tf 0 -34 Td (Abstract) Tj", "/F1 9 Tf 0 -6 Td"];
  for (const line of body) lines.push(`0 -14 Td (${escape(line)}) Tj`);
  lines.push("/F2 10 Tf 0 -30 Td (1  Introduction) Tj", "/F1 9 Tf 0 -6 Td");
  for (const line of body.slice(0, 5)) lines.push(`0 -14 Td (${escape(line)}) Tj`);
  lines.push("ET");
  const stream = lines.join("\n");
  const objects = [
    "<< /Type /Catalog /Pages 2 0 R >>",
    "<< /Type /Pages /Count 1 /Kids [3 0 R] >>",
    "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 420 595] /Resources << /Font << /F1 5 0 R /F2 6 0 R >> >> /Contents 4 0 R >>",
    `<< /Length ${stream.length} >>\nstream\n${stream}\nendstream`,
    "<< /Type /Font /Subtype /Type1 /BaseFont /Times-Roman >>",
    "<< /Type /Font /Subtype /Type1 /BaseFont /Times-Bold >>",
  ];
  let text = "%PDF-1.4\n";
  const offsets: number[] = [];
  objects.forEach((object, n) => {
    offsets.push(text.length);
    text += `${n + 1} 0 obj\n${object}\nendobj\n`;
  });
  const xref = text.length;
  text += `xref\n0 ${objects.length + 1}\n0000000000 65535 f \n${offsets.map((at) => `${String(at).padStart(10, "0")} 00000 n \n`).join("")}`;
  text += `trailer\n<< /Size ${objects.length + 1} /Root 1 0 R >>\nstartxref\n${xref}\n%%EOF\n`;
  return Buffer.from(text, "latin1");
}

/** Frames of one film: pictures of the page with how long each is shown. */
export class Film {
  private count = 0;
  private readonly shown: number[] = [];
  private readonly dir: string;

  constructor(name: string) {
    this.dir = join(FRAMES, name);
    rmSync(this.dir, { recursive: true, force: true });
    mkdirSync(this.dir, { recursive: true });
  }

  /** One picture, shown for so long. */
  async still(page: Page, ms: number) {
    await page.screenshot({ path: join(this.dir, `${String(this.count++).padStart(4, "0")}.png`) });
    this.shown.push(ms);
    writeFileSync(join(this.dir, "shown.json"), JSON.stringify(this.shown));
  }

  /** Pictures one after another for so long, for what moves by itself. */
  async roll(page: Page, ms: number) {
    const end = Date.now() + ms;
    let last = Date.now();
    while (Date.now() < end) {
      await page.screenshot({ path: join(this.dir, `${String(this.count++).padStart(4, "0")}.png`) });
      this.shown.push(Math.max(60, Date.now() - last));
      last = Date.now();
    }
    writeFileSync(join(this.dir, "shown.json"), JSON.stringify(this.shown));
  }
}
