// What the page costs with windows open, each screen alone and a whole desktop: run by hand, not
// with the suite, as
//   LABDECK_BENCH=1 npx playwright test e2e/memory-bench.spec.ts --project tablet --repeat-each 3 --workers 4 > bench.log
//   node scripts/memory-report.mjs bench.log [after.log]
// LABDECK_E2E_BINARY names another build to measure (a release build carries its own page).
// Headless Chromium draws on the processor, so CPU figures of the GPU process are not those of a
// machine with a GPU; the second desktop forces WebGL to count its contexts and canvases.
import { createServer } from "node:http";
import type { AddressInfo } from "node:net";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { loadavg } from "node:os";
import { join } from "node:path";
import type { CDPSession, Page } from "@playwright/test";
import { expect, keyHeader, test, type Lab } from "./fixtures";

test.skip(!process.env.LABDECK_BENCH, "a benchmark, run by hand with LABDECK_BENCH=1");
test.use({ viewport: { width: 1920, height: 1200 }, hasTouch: false, deviceScaleFactor: 2 });

const SECONDS = Number(process.env.LABDECK_BENCH_SECONDS ?? 20);
/** Longer than a terminal waits to give its GPU context back. */
const SETTLE_MS = 7000;
/** Longer than a window on another desktop waits for anything. */
const AWAY_MS = 35_000;
const TERMINALS = ["t1", "t2", "t3", "t4", "t5", "t6"];
const BUILD_LOG = 'seq -f "line %g of a long build log with some words to fill the row out to some length" 10000';
const STEADY = 'i=0; while true; do i=$((i+1)); echo "steady line $i of a job that goes on printing its progress"; sleep 0.05; done';

/** A PDF with some text on every page. */
function longPdf(pages: number): Buffer {
  const objects = ["<< /Type /Catalog /Pages 2 0 R >>", "", "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>"];
  const kids: string[] = [];
  for (let n = 0; n < pages; n++) {
    let text = "BT /F1 9 Tf 40 560 Td 11 TL";
    for (let line = 0; line < 48; line++) text += ` (Page ${n + 1} line ${line}: placement and routing results for the block under test) '`;
    text += " ET";
    objects.push(`<< /Length ${text.length} >>\nstream\n${text}\nendstream`);
    objects.push(`<< /Type /Page /Parent 2 0 R /MediaBox [0 0 420 595] /Resources << /Font << /F1 3 0 R >> >> /Contents ${objects.length} 0 R >>`);
    kids.push(`${objects.length} 0 R`);
  }
  objects[1] = `<< /Type /Pages /Count ${pages} /Kids [${kids.join(" ")}] >>`;
  let text = "%PDF-1.4\n";
  const offsets: number[] = [];
  objects.forEach((body, n) => {
    offsets.push(text.length);
    text += `${n + 1} 0 obj\n${body}\nendobj\n`;
  });
  const xref = text.length;
  text += `xref\n0 ${objects.length + 1}\n0000000000 65535 f \n${offsets.map((at) => `${String(at).padStart(10, "0")} 00000 n \n`).join("")}`;
  text += `trailer\n<< /Size ${objects.length + 1} /Root 1 0 R >>\nstartxref\n${xref}\n%%EOF\n`;
  return Buffer.from(text, "latin1");
}

/** Keeps track of WebGL contexts, and lets the test say the tab is hidden: headless Chromium never does. */
function watching() {
  const made: WeakRef<WebGL2RenderingContext>[] = [];
  const get = HTMLCanvasElement.prototype.getContext;
  HTMLCanvasElement.prototype.getContext = function (this: HTMLCanvasElement, ...args: unknown[]) {
    const context = (get as (...all: unknown[]) => unknown).apply(this, args) as WebGL2RenderingContext | null;
    if (context && String(args[0]).startsWith("webgl") && !made.some((one) => one.deref() === context)) made.push(new WeakRef(context));
    return context;
  } as typeof get;
  let hidden = false;
  const held = new Map<number, FrameRequestCallback>();
  let next = 1 << 30;
  const frame = window.requestAnimationFrame.bind(window);
  const cancel = window.cancelAnimationFrame.bind(window);
  // A hidden tab gets no animation frames.
  window.requestAnimationFrame = (callback) => {
    if (!hidden) return frame(callback);
    held.set(++next, callback);
    return next;
  };
  window.cancelAnimationFrame = (id) => {
    if (!held.delete(id)) cancel(id);
  };
  Object.defineProperty(document, "visibilityState", { get: () => (hidden ? "hidden" : "visible") });
  Object.defineProperty(document, "hidden", { get: () => hidden });
  Object.assign(window, {
    __hide(on: boolean) {
      hidden = on;
      document.dispatchEvent(new Event("visibilitychange"));
      if (!on) {
        for (const callback of held.values()) frame(callback);
        held.clear();
      }
    },
    __contexts: () => made.filter((one) => one.deref() && !one.deref()!.isContextLost()).length,
  });
}

function cpuSeconds(pid: number): number {
  try {
    const stat = readFileSync(`/proc/${pid}/stat`, "utf8");
    const fields = stat.slice(stat.lastIndexOf(")") + 2).split(" ");
    return (Number(fields[11]) + Number(fields[12])) / 100;
  } catch {
    return 0;
  }
}

/** Memory of its own and its share of what it shares, MB. */
function pss(pid: number): number {
  try {
    return Number(/^Pss:\s+(\d+)/m.exec(readFileSync(`/proc/${pid}/smaps_rollup`, "utf8"))?.[1] ?? 0) / 1024;
  } catch {
    return 0;
  }
}

interface Probe {
  page: Page;
  cdp: CDPSession;
  processes: () => Promise<{ type: string; id: number }[]>;
  lab: Lab;
}

async function memory({ page, cdp, processes, lab }: Probe) {
  await cdp.send("HeapProfiler.collectGarbage");
  await cdp.send("HeapProfiler.collectGarbage");
  const heap = (await cdp.send("Runtime.getHeapUsage")) as unknown as { usedSize: number; embedderHeapUsedSize: number; backingStorageSize: number };
  const all = await processes();
  const sum = (type: string) => all.filter((one) => one.type === type).reduce((total, one) => total + pss(one.id), 0);
  const nodes = (await cdp.send("Memory.getDOMCounters")).nodes;
  const drawn = await page.evaluate(() => {
    const canvases = [...document.querySelectorAll("canvas")];
    return {
      canvases: canvases.filter((one) => one.width > 0 && one.height > 0).length,
      canvasMB: canvases.reduce((total, one) => total + one.width * one.height * 4, 0) / 1e6,
      webgl: (window as unknown as { __contexts(): number }).__contexts(),
    };
  });
  return {
    heapMB: (heap.usedSize + heap.embedderHeapUsedSize + heap.backingStorageSize) / 1e6,
    rendererMB: sum("renderer"),
    gpuMB: sum("GPU"),
    nodes,
    ...drawn,
    serverMB: pss(lab.serverPid()),
  };
}

/** CPU seconds of the page's processes, the GPU process and the server over `SECONDS`, while `work` goes on. */
async function cpu({ page, processes, lab }: Probe, work?: (until: number) => Promise<void>) {
  const all = await processes();
  const read = () => ({
    page: all.filter((one) => one.type === "renderer").reduce((total, one) => total + cpuSeconds(one.id), 0),
    gpu: all.filter((one) => one.type === "GPU").reduce((total, one) => total + cpuSeconds(one.id), 0),
    server: cpuSeconds(lab.serverPid()),
  });
  const from = read();
  const until = Date.now() + SECONDS * 1000;
  await work?.(until);
  if (until > Date.now()) await page.waitForTimeout(until - Date.now());
  const to = read();
  return { page: to.page - from.page, gpu: to.gpu - from.gpu, server: to.server - from.server };
}

interface Screen {
  path: string;
  /** What shows that the window has what it shows. */
  ready: (page: Page) => Promise<void>;
}

/** Lays the windows out side by side and measures them in every state. */
async function measure(name: string, lab: Lab, page: Page, screens: Screen[], options: { printers: string[]; fill: string[]; scroll: boolean; renderer: string }) {
  await page.addInitScript(watching);
  await page.addInitScript((renderer) => localStorage.setItem("labdeck.terminal-renderer", JSON.stringify(renderer)), options.renderer);
  await lab.signIn(page);
  await lab.signInOneSite(page);
  await page.goto(`${lab.oneSite}/api/desk`);
  await page.evaluate(() => localStorage.setItem("labdeck.layout", '"desktop"'));
  const columns = screens.length === 1 ? 1 : 5;
  const rows = Math.ceil(screens.length / columns);
  const w = Math.floor(1920 / columns);
  const h = Math.floor(1160 / rows);
  const windows = screens.map((screen, n) => ({ id: n + 1, path: screen.path, x: (n % columns) * w, y: Math.floor(n / columns) * h, w, h, min: false, full: false, space: 0 }));
  // Put away until it is asked for, to cover the others with.
  const cover = { id: windows.length + 1, path: "/settings", x: 0, y: 0, w: 900, h: 700, min: true, full: true, space: 0 };
  await page.request.put(`${lab.oneSite}/api/desk`, { headers: await keyHeader(page), data: { desk: { spaces: ["", ""], space: 0, next: cover.id + 1, windows: [cover, ...windows] } } });
  await page.goto(`${lab.oneSite}/`);
  await expect(page.getByTestId("window")).toHaveCount(screens.length + 1);
  for (const screen of screens) await screen.ready(page);
  for (const session of options.fill) lab.tmux("send-keys", "-t", `${session}:0.0`, BUILD_LOG, "Enter");
  if (options.fill.length) await expect.poll(() => options.fill.every((session) => lab.screen(`${session}:0.0`).includes("line 10000 ")), { timeout: 60_000 }).toBe(true);

  const cdp = await page.context().newCDPSession(page);
  const browser = await page.context().browser()!.newBrowserCDPSession();
  const probe: Probe = { page, cdp, lab, processes: async () => (await browser.send("SystemInfo.getProcessInfo")).processInfo };

  const printing = (on: boolean) => {
    for (const session of options.printers) lab.tmux("send-keys", "-t", `${session}:0.0`, ...(on ? [STEADY, "Enter"] : ["C-c"]));
  };
  const scrolling = async (until: number) => {
    const box = (await page.getByTestId("window").first().boundingBox())!;
    await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
    // The pointer stays out of the way of a window laid over it.
    for (let n = 0; Date.now() < until; n++) {
      await page.mouse.wheel(0, Math.floor(n / 40) % 2 ? -200 : 200);
      await page.waitForTimeout(50);
    }
  };
  let requests = 0;
  page.on("request", (request) => {
    if (new URL(request.url()).pathname.startsWith("/api/")) requests++;
  });
  const record = async (state: string) => {
    await page.waitForTimeout(SETTLE_MS);
    const mem = await memory(probe);
    requests = 0;
    const idle = { ...(await cpu(probe)), requests };
    let busy: Awaited<ReturnType<typeof cpu>> | undefined;
    if (options.printers.length) {
      printing(true);
      await page.waitForTimeout(1000);
      busy = await cpu(probe);
      printing(false);
    } else if (options.scroll && state === "visible") busy = await cpu(probe, scrolling);
    console.log(`MEM ${JSON.stringify({ name, state, load: loadavg()[0], mem, idle, busy })}`);
  };

  await record("visible");
  // A window that asks for nothing, brought over all of them, filling the desktop.
  await page.keyboard.press("Control+Alt+KeyK");
  await page.keyboard.type("설정");
  await page.keyboard.press("Enter");
  await expect(page.getByTestId("window").filter({ hasText: "설정" }).first()).toBeVisible();
  await record("covered");
  await page.keyboard.press("Control+Alt+KeyM");
  await expect(page.getByRole("dialog", { name: "설정" })).toBeHidden();
  await page.evaluate(() => (window as unknown as { __hide(on: boolean): void }).__hide(true));
  await record("tab hidden");
  await page.evaluate(() => (window as unknown as { __hide(on: boolean): void }).__hide(false));
  await page.keyboard.press("Control+Alt+Digit2");
  await page.waitForTimeout(AWAY_MS);
  await record("other desktop");
}

/** A tmux session with a shell, and its window's screen. */
function terminal(lab: Lab, name: string): Screen {
  lab.tmux("new-session", "-d", "-s", name, "-x", "100", "-y", "30", "/bin/sh");
  return { path: `/s/${name}?view=term`, ready: (page) => expect(page.getByRole("dialog", { name }).locator(".term-host[data-renderer]")).toBeVisible() };
}

function pdf(lab: Lab): Screen {
  const path = join(lab.home, "papers", "long.pdf");
  mkdirSync(join(path, ".."), { recursive: true });
  writeFileSync(path, longPdf(60));
  return { path: `/papers/view?path=${encodeURIComponent(path)}`, ready: (page) => expect(page.locator('[data-testid="page"] canvas[data-drawn]').first()).toBeAttached() };
}

function files(lab: Lab): Screen {
  const folder = join(lab.home, "many");
  mkdirSync(folder, { recursive: true });
  for (let n = 0; n < 10_000; n++) writeFileSync(join(folder, `result-${String(n).padStart(5, "0")}.log`), "x\n");
  return { path: `/files?path=${encodeURIComponent(folder)}`, ready: (page) => expect(page.getByText("result-00001.log").first()).toBeVisible() };
}

const machine: Screen = { path: "/machine", ready: (page) => expect(page.getByTestId("meter-cpu").first()).toBeVisible() };

async function review(lab: Lab): Promise<Screen & { close: () => void }> {
  const rows = Array.from({ length: 300 }, (_, n) => `<p>Paragraph ${n}: a paragraph of the reviewed document.</p>`).join("");
  const server = createServer((_, res) => {
    res.setHeader("content-type", "text/html; charset=utf-8");
    res.end(`<!doctype html><h1>reviewed</h1>${rows}`);
  });
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
  const port = (server.address() as AddressInfo).port;
  lab.review(100, "tex-mcp", port);
  return {
    path: `/reviews/open?port=${port}&name=paper&path=%2F`,
    ready: (page) => expect(page.frameLocator('iframe[title="paper"]').getByRole("heading")).toBeVisible(),
    close: () => void server.close(),
  };
}

test.beforeEach(({ browserName }) => {
  test.skip(browserName !== "chromium" || test.info().project.name !== "tablet", "measured once, in Chromium");
  test.setTimeout(600_000);
});

test("terminal alone", async ({ lab, page }) => {
  await measure("terminal", lab, page, [terminal(lab, "t1")], { printers: ["t1"], fill: ["t1"], scroll: false, renderer: "dom" });
});

test("terminal alone, WebGL", async ({ lab, page }) => {
  await measure("terminal (WebGL)", lab, page, [terminal(lab, "t1")], { printers: ["t1"], fill: ["t1"], scroll: false, renderer: "webgl" });
});

test("PDF alone", async ({ lab, page }) => {
  await measure("PDF", lab, page, [pdf(lab)], { printers: [], fill: [], scroll: true, renderer: "dom" });
});

test("files alone", async ({ lab, page }) => {
  await measure("files", lab, page, [files(lab)], { printers: [], fill: [], scroll: true, renderer: "dom" });
});

test("server screen alone", async ({ lab, page }) => {
  await measure("server screen", lab, page, [machine], { printers: [], fill: [], scroll: false, renderer: "dom" });
});

test("review page alone", async ({ lab, page }) => {
  const reviewed = await review(lab);
  try {
    await measure("review page", lab, page, [reviewed], { printers: [], fill: [], scroll: false, renderer: "dom" });
  } finally {
    reviewed.close();
  }
});

for (const renderer of ["dom", "webgl"]) {
  test(`a whole desktop, ${renderer}`, async ({ lab, page }) => {
    const reviewed = await review(lab);
    try {
      const screens = [...TERMINALS.map((name) => terminal(lab, name)), pdf(lab), files(lab), machine, reviewed];
      await measure(`desktop (${renderer})`, lab, page, screens, { printers: ["t1", "t2"], fill: TERMINALS, scroll: false, renderer });
    } finally {
      reviewed.close();
    }
  });
}
