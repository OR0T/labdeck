// How fast the terminal takes a flood of output and a fast scroll: run by hand, not with the
// suite, as `LABDECK_BENCH=1 npx playwright test e2e/terminal-bench.spec.ts --project tablet`.
// Each renderer is measured in turn; the numbers go to the test's output.
import type { Page } from "@playwright/test";
import { readFileSync } from "node:fs";
import { expect, test, type Lab } from "./fixtures";

test.skip(!process.env.LABDECK_BENCH, "a benchmark, run by hand with LABDECK_BENCH=1");

// Headless Chromium draws WebGL on SwiftShader, on the processor, unless it is given the GPU:
// LABDECK_BENCH_GPU=1 asks for it through Vulkan, as a browser on a desktop has it.
if (process.env.LABDECK_BENCH_GPU) test.use({ launchOptions: { args: ["--ignore-gpu-blocklist", "--use-angle=vulkan", "--enable-features=Vulkan"] } });

/** About 27 MB: 2,000,000 numbered lines from `seq`, then 200,000 coloured ones. */
const FLOOD =
  "seq 1 2000000; awk 'BEGIN { for (i = 0; i < 200000; i++) printf \"\\033[3%dm%08d a coloured line of output with some words to fill it\\033[0m\\n\", i % 8, i }'; echo BENCH-$((40+2))";
/** About 20 MB of lines whose every character has a colour of its own, as a full-screen program draws. */
const RAINBOW =
  "awk 'BEGIN { for (i = 0; i < 20000; i++) { line = \"\"; for (j = 0; j < 100; j++) line = line sprintf(\"\\033[38;5;%dm%c\", (i + j) % 256, 33 + (i + j) % 90); print line \"\\033[0m\" } }'; echo BENCH-$((40+2))";

interface Bench {
  frames: number;
  /** The time between frames, ms. */
  gaps: number[];
  long: number[];
  last: number;
  busyUntil: number;
  bytes: number;
  markerAt: number;
}

/** Counts, in the page, frames, long tasks and what the terminal's socket brings, and when the end marker came. */
function counting() {
  const bench: Bench = { frames: 0, gaps: [], long: [], last: performance.now(), busyUntil: 0, bytes: 0, markerAt: 0 };
  (window as unknown as { __bench: Bench }).__bench = bench;
  const tick = (now: number) => {
    bench.frames++;
    bench.gaps.push(now - bench.last);
    // A frame that came late means the page was busy until it came.
    if (now - bench.last > 50) bench.busyUntil = now;
    bench.last = now;
    requestAnimationFrame(tick);
  };
  requestAnimationFrame(tick);
  new PerformanceObserver((list) => {
    for (const entry of list.getEntries()) {
      bench.long.push(entry.duration);
      bench.busyUntil = Math.max(bench.busyUntil, entry.startTime + entry.duration);
    }
  }).observe({ type: "longtask" });
  const decoder = new TextDecoder();
  const Original = window.WebSocket;
  window.WebSocket = class extends Original {
    constructor(url: string | URL, protocols?: string | string[]) {
      super(url, protocols);
      if (!String(url).includes("/ws/term")) return;
      this.addEventListener("message", (event) => {
        if (typeof event.data === "string") return;
        bench.bytes += (event.data as ArrayBuffer).byteLength;
        if (decoder.decode(event.data as ArrayBuffer).includes("BENCH-42")) bench.markerAt = performance.now();
      });
    }
  };
}

/** What was counted since `from`: until the end marker came and the page was then quiet for half a second. */
async function settle(page: Page, from: number, marker: boolean) {
  const quiet = () =>
    page.evaluate((marker) => {
      const bench = (window as unknown as { __bench: Bench }).__bench;
      return (!marker || bench.markerAt > 0) && performance.now() - Math.max(bench.busyUntil, bench.markerAt) > 500;
    }, marker);
  await expect.poll(quiet, { timeout: 180_000, intervals: [100] }).toBe(true);
  return page.evaluate((from) => {
    const bench = (window as unknown as { __bench: Bench }).__bench;
    const ms = Math.max(bench.busyUntil, bench.markerAt, from) - from;
    const long = bench.long;
    const gaps = [...bench.gaps].sort((a, b) => a - b);
    return {
      ms: Math.round(ms),
      frames: bench.frames,
      p95FrameMs: Math.round(gaps[Math.floor(gaps.length * 0.95)] ?? 0),
      slowFrames: gaps.filter((gap) => gap > 33).length,
      longTasks: long.length,
      longMs: Math.round(long.reduce((a, b) => a + b, 0)),
      longestMs: Math.round(Math.max(0, ...long)),
      mb: Number((bench.bytes / 1e6).toFixed(1)),
    };
  }, from);
}

async function reset(page: Page) {
  return page.evaluate(() => {
    const bench = (window as unknown as { __bench: Bench }).__bench;
    Object.assign(bench, { frames: 0, gaps: [], long: [], busyUntil: 0, bytes: 0, markerAt: 0, last: performance.now() });
    return performance.now();
  });
}

/** CPU seconds the server has used. */
function serverCpu(lab: Lab): number {
  const stat = readFileSync(`/proc/${lab.serverPid()}/stat`, "utf8");
  const fields = stat.slice(stat.lastIndexOf(")") + 2).split(" ");
  return (Number(fields[11]) + Number(fields[12])) / 100;
}

for (const renderer of ["dom", "webgl"] as const) {
  test(`a flood of output and a fast scroll, ${renderer} renderer`, async ({ lab, signedIn: page, browserName }) => {
    test.skip(browserName !== "chromium" || test.info().project.name !== "tablet", "measured once, in Chromium");
    test.setTimeout(300_000);
    await page.addInitScript((renderer) => localStorage.setItem("labdeck.terminal-renderer", JSON.stringify(renderer)), renderer);
    await page.addInitScript(counting);
    // A large screen, where the renderer has the most cells to draw.
    await page.setViewportSize({ width: 1600, height: 1000 });
    await page.goto(`${lab.url}/s/main`);
    await expect(page.getByTestId("terminal")).toHaveAttribute("data-cols", /\d+/);
    await expect(page.locator(".term-host")).toHaveAttribute("data-renderer", renderer);
    const run = async (command: string) => {
      lab.tmux("send-keys", "-t", "main:0.0", "clear", "Enter");
      await page.waitForTimeout(500);
      const cpu = serverCpu(lab);
      const from = await reset(page);
      const sent = Date.now();
      lab.tmux("send-keys", "-t", "main:0.0", command, "Enter");
      // How long tmux itself takes: the terminal cannot be faster.
      await expect.poll(() => lab.screen("main:0.0").includes("BENCH-42"), { timeout: 120_000, intervals: [50] }).toBe(true);
      const tmuxMs = Date.now() - sent;
      return { ...(await settle(page, from, true)), tmuxMs, serverCpuS: Number((serverCpu(lab) - cpu).toFixed(2)) };
    };
    const flood = await run(FLOOD);
    const rainbow = await run(RAINBOW);

    // A fast scroll back through what scrolled away, then down again.
    const box = (await page.getByTestId("terminal").boundingBox())!;
    await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
    const scrolledFrom = await reset(page);
    const started = Date.now();
    for (let i = 0; i < 120; i++) await page.mouse.wheel(0, i < 60 ? -600 : 600);
    const scroll = { ...(await settle(page, scrolledFrom, false)), wallMs: Date.now() - started };
    console.log(`BENCH ${renderer} ${JSON.stringify({ flood, rainbow, scroll })}`);
  });
}
