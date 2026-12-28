import { execFileSync, spawn, type ChildProcess } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import type { AddressInfo } from "node:net";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import type { FrameLocator, Locator, Page } from "@playwright/test";
import { expect, freePort, test, type Lab } from "./fixtures";

const here = dirname(fileURLToPath(import.meta.url));
const BIN = process.env.DATADECK_BIN ?? resolve(here, "../../../datadeck/target/debug/datadeck");

test.skip(
  !existsSync(BIN),
  `${BIN} is not there: build datadeck with \`npm run build\` in datadeck/web, then \`cargo build -p datadeck-server\` in datadeck, or set DATADECK_BIN`,
);

interface Datadeck {
  port: number;
  token: string;
  project: string;
  stop(): Promise<void>;
}

/** How long `datadeck init` or `apply` may take, and how long a stopped datadeck has before it is killed. */
const COMMAND_WAIT_MS = 60_000;
const STOP_WAIT_MS = 10_000;

/** The datadecks a test started, stopped after it whatever happened. */
const running = new Set<Datadeck>();
test.afterEach(async () => {
  for (const dd of running) await dd.stop();
});

/**
 * A real datadeck under the lab's home, where labdeck's description looks for its token, serving
 * `<home>/논문 그림/a&b #1+.datadeck` (made the first time, with a three-row workbook `iv` and the
 * graph `iv-curve`) on a free port or on `port`.
 */
async function startDatadeck(lab: Lab, port?: number): Promise<Datadeck> {
  const home = join(lab.home, ".local/share/datadeck");
  const env = { ...process.env, HOME: lab.home, DATADECK_HOME: home };
  const project = join(lab.home, "논문 그림", "a&b #1+.datadeck");
  if (!existsSync(project)) {
    const csv = join(lab.dir, "iv.csv");
    writeFileSync(csv, "V,I\n0,0\n1,2\n2,4\n");
    const ops = join(lab.dir, "ops.json");
    writeFileSync(
      ops,
      JSON.stringify([
        { op: "import_csv", path: csv },
        { op: "add_graph", graph: "iv-curve", spec: { layers: [{ plots: [{ type: "line", book: "iv", sheet: "Sheet1", x: "V", y: "I" }] }] } },
      ]),
    );
    mkdirSync(dirname(project), { recursive: true });
    execFileSync(BIN, ["init", project], { env, stdio: "pipe", timeout: COMMAND_WAIT_MS });
    execFileSync(BIN, ["apply", project, ops], { env, stdio: "pipe", timeout: COMMAND_WAIT_MS });
  }
  const at = port ?? (await freePort());
  const child: ChildProcess = spawn(BIN, ["serve", "--port", String(at)], { env, stdio: "ignore" });
  const exited = new Promise<void>((done) => child.once("exit", () => done()));
  const dd: Datadeck = {
    port: at,
    token: "",
    project,
    async stop() {
      running.delete(dd);
      const alive = () => child.exitCode === null && child.signalCode === null;
      if (alive()) child.kill("SIGTERM");
      // One that does not end on SIGTERM in time is killed.
      const deadline = setTimeout(() => alive() && child.kill("SIGKILL"), STOP_WAIT_MS);
      await exited;
      clearTimeout(deadline);
    },
  };
  running.add(dd);
  // session.json names this process and its port once it listens.
  for (let tries = 0; tries < 300 && !dd.token; tries++) {
    try {
      const session = JSON.parse(readFileSync(join(home, "session.json"), "utf8"));
      if (session.pid === child.pid && session.port === at) dd.token = session.token;
    } catch {
      // not written yet
    }
    if (!dd.token) {
      if (child.exitCode !== null) throw new Error(`datadeck serve ended with ${child.exitCode}`);
      await new Promise((r) => setTimeout(r, 100));
    }
  }
  if (!dd.token) throw new Error("datadeck did not start");
  // Opened once, the project is among those it lists.
  const opened = await fetch(`http://localhost:${at}/api/project?${new URLSearchParams({ path: project })}`, { headers: { "x-datadeck-token": dd.token } });
  expect(opened.status).toBe(200);
  // labdeck finds it in the made-up /proc; a restart reuses the entry of the first start.
  if (!existsSync(join(lab.procDir, "900"))) lab.review(900, "datadeck", at);
  return dd;
}

/** Calls datadeck's apply tool as an agent on the server would: straight to its port, with the token. */
async function agentApply(dd: Datadeck, ops: unknown[]) {
  const url = `http://localhost:${dd.port}/mcp`;
  const headers = { "content-type": "application/json", accept: "application/json, text/event-stream", "x-datadeck-token": dd.token };
  const init = await fetch(url, {
    method: "POST",
    headers,
    body: JSON.stringify({
      jsonrpc: "2.0",
      id: 1,
      method: "initialize",
      params: { protocolVersion: "2025-06-18", capabilities: {}, clientInfo: { name: "e2e", version: "0" } },
    }),
  });
  expect(init.status).toBe(200);
  await init.text();
  const session = { ...headers, "mcp-session-id": init.headers.get("mcp-session-id") ?? "" };
  await fetch(url, { method: "POST", headers: session, body: JSON.stringify({ jsonrpc: "2.0", method: "notifications/initialized" }) });
  const call = await fetch(url, {
    method: "POST",
    headers: session,
    body: JSON.stringify({ jsonrpc: "2.0", id: 2, method: "tools/call", params: { name: "apply", arguments: { project: dd.project, ops } } }),
  });
  const body = await call.text();
  expect(body).not.toContain('"isError":true');
  expect(body).toContain("seq");
}

/** datadeck's explorer in the frame, opened first when it is a closed drawer. */
async function explorer(frame: FrameLocator): Promise<Locator> {
  const toggle = frame.getByRole("button", { name: "탐색기" });
  if ((await toggle.getAttribute("aria-expanded")) === "false") await toggle.click();
  return frame.locator("nav");
}

async function pick(frame: FrameLocator, name: string) {
  await (await explorer(frame)).getByText(name, { exact: true }).click();
}

/** The sheet's cell at 0-based `row` and `column`, as datadeck's own tests find it in its grid. */
const sheetCell = (frame: FrameLocator, row: number, column: number): Locator =>
  frame.getByRole("grid").locator(`[role="row"][aria-rowindex="${row + 2}"] [role="gridcell"][aria-colindex="${column + 2}"]`);

/**
 * Whether the graph `name` is drawn in the frame. datadeck draws it with its wasm module on a canvas; where that cannot
 * run (Chromium here has no GPU) it shows the server's picture, graph.svg, instead. Either comes through the relay.
 */
const graphDrawn = (frame: FrameLocator, name: string) =>
  frame.locator(`figure[data-graph="${name}"]`).evaluate((figure) => {
    const picture = figure.querySelector<HTMLImageElement>('img[src*="graph.svg"]');
    if (picture) return picture.naturalWidth > 0 ? "picture" : "loading";
    const canvas = figure.querySelector("canvas");
    return canvas && canvas.width > 0 && figure.getAttribute("aria-busy") === "false" && figure.getAttribute("data-backend") ? "canvas" : "drawing";
  });

/**
 * Holds a finger on `target` for 700 ms, past datadeck's 500 ms, as datadeck's own e2e does. Chromium gets a real
 * touch through CDP at page coordinates, which reach into the frame. WebKit gets the pointer events on the target at
 * client coordinates of the frame's own document, then the lift's mouse events and click where the finger lifts.
 */
async function hold(page: Page, target: Locator, browserName: string) {
  if (browserName !== "webkit") {
    const box = (await target.boundingBox())!;
    const [x, y] = [box.x + 10, box.y + box.height / 2];
    const cdp = await page.context().newCDPSession(page);
    await cdp.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x, y }] });
    await page.waitForTimeout(700);
    await cdp.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
    await cdp.detach();
    return;
  }
  const { x, y } = await target.evaluate((t) => {
    const r = t.getBoundingClientRect();
    return { x: r.x + 10, y: r.y + r.height / 2 };
  });
  const e = { pointerType: "touch", pointerId: 1, isPrimary: true, clientX: x, clientY: y, bubbles: true };
  await target.dispatchEvent("pointerdown", e);
  await page.waitForTimeout(700);
  await target.dispatchEvent("pointerup", e);
  await target.evaluate(
    (t, [x, y]) => {
      const at = t.ownerDocument.elementFromPoint(x, y);
      const view = t.ownerDocument.defaultView;
      for (const type of ["mousedown", "mouseup", "click"]) {
        at?.dispatchEvent(new MouseEvent(type, { bubbles: true, cancelable: true, composed: true, view, detail: 1, clientX: x, clientY: y }));
      }
    },
    [x, y],
  );
}

/** Opens the project from the Pages screen, under the name that makes labdeck and the tools it relays one site. */
async function openProject(lab: Lab, page: Page): Promise<FrameLocator> {
  await lab.signInOneSite(page);
  await page.goto(`${lab.oneSite}/reviews`);
  const group = page.getByRole("region", { name: "datadeck" });
  await group.getByRole("link", { name: "a&b #1+" }).click();
  const frame = page.frameLocator('iframe[title="a&b #1+"]');
  await expect(frame.getByText("워크북", { exact: true })).toBeVisible();
  return frame;
}

/** The project's tool start: a script that notes how it was called, never the real datadeck. */
function markScript(lab: Lab): string {
  const mark = join(lab.dir, "started");
  mkdirSync(join(lab.home, ".local/bin"), { recursive: true });
  writeFileSync(join(lab.home, ".local/bin/datadeck"), `#!/bin/sh\necho "$@" > '${mark}'\n`, { mode: 0o755 });
  return mark;
}

const marked = (mark: string) => (existsSync(mark) ? readFileSync(mark, "utf8").trim() : "");

/**
 * The tools labdeck started when the page asked it to from now on. Whether the page starts nothing is told by these,
 * not by the mark: labdeck keeps datadeck running by itself, so the mark script, which ends at once, is run again
 * every few seconds whatever the page does.
 */
function startedForPage(page: Page): string[] {
  const started: string[] = [];
  page.on("response", async (response) => {
    if (response.request().method() !== "POST" || new URL(response.url()).pathname !== "/api/reviews/start") return;
    started.push(...((await response.json()) as { started: string[] }).started);
  });
  return started;
}

test("a datadeck project opens inside labdeck and its changes go both ways", async ({ lab, signedIn: page }) => {
  const dd = await startDatadeck(lab);
  try {
    // Every frame of the page reports a refusal of its policy as it happens.
    const refused: { directive: string; blocked: string; url: string }[] = [];
    await page.context().exposeBinding("__cspReport", (_source, seen: { directive: string; blocked: string; url: string }) => void refused.push(seen));
    await page.context().addInitScript(() => {
      window.addEventListener("securitypolicyviolation", (e) => {
        const report = (window as unknown as { __cspReport?: (seen: unknown) => void }).__cspReport;
        report?.({ directive: e.violatedDirective, blocked: e.blockedURI, url: location.href });
      });
      (window as unknown as { __cspWatching?: boolean }).__cspWatching = true;
    });
    const frame = await openProject(lab, page);
    // The frame is datadeck under the relay's name for it, and the recorder runs inside it.
    const origin = new URL((await page.locator("iframe").getAttribute("src"))!).origin;
    expect(origin).toMatch(new RegExp(`^http://p${dd.port}-[0-9a-f]{32}\\.labdeck\\.localhost:${new URL(lab.oneSite).port}$`));
    await expect
      .poll(() => frame.locator("html").evaluate(() => {
        const w = window as unknown as { __cspReport?: unknown; __cspWatching?: boolean };
        return [location.origin, typeof w.__cspReport, w.__cspWatching === true];
      }))
      .toEqual([origin, "function", true]);
    await pick(frame, "iv-curve");
    await expect.poll(() => graphDrawn(frame, "iv-curve")).toMatch(/^(picture|canvas)$/);

    await pick(frame, "Sheet1");
    const cell = sheetCell(frame, 0, 1);
    await expect(cell).toHaveText("0");
    // An agent's change shows in the frame.
    await agentApply(dd, [{ op: "set_cells", book: "iv", sheet: "Sheet1", column: "I", row: 0, values: [99.5] }]);
    await expect(cell).toHaveText("99.5");
    // Undo in the frame goes through the relay; the events socket brings the old value.
    await frame.getByRole("button", { name: "실행 취소" }).click();
    await expect(cell).toHaveText("0");

    const nav = await explorer(frame);
    await nav.getByRole("textbox", { name: "지금 상태에 이름 붙이기" }).fill("e2e");
    await nav.getByRole("button", { name: "붙이기", exact: true }).click();
    const named = nav.getByRole("list", { name: "이름 붙인 상태" }).getByRole("listitem").filter({ hasText: "e2e" });
    await expect(named).toBeVisible();
    await agentApply(dd, [{ op: "set_cells", book: "iv", sheet: "Sheet1", column: "I", row: 0, values: [7] }]);
    await expect(cell).toHaveText("7");
    page.once("dialog", (d) => void d.accept());
    await named.getByRole("button", { name: /^e2e \(.+\) 상태로 되돌리기$/ }).click();
    await expect(cell).toHaveText("0");

    // A round trip through the frame lets reports still on their way arrive.
    await cell.evaluate(() => new Promise((done) => setTimeout(done, 0)));
    expect(refused.filter((seen) => seen.url.startsWith(origin))).toEqual([]);
  } finally {
    await dd.stop();
  }
});

test("a long press inside the frame opens datadeck's menu", async ({ lab, signedIn: page, browserName }) => {
  await startDatadeck(lab);
  const frame = await openProject(lab, page);
  const entry = (await explorer(frame)).getByRole("button", { name: "Sheet1 3행", exact: true });
  await expect(entry).toBeVisible();
  await hold(page, entry, browserName);
  await expect(frame.getByRole("menu", { name: "메뉴" }).getByRole("menuitem", { name: "워크북 iv 지우기" })).toBeVisible();
});

test("datadeck restarted under the frame comes back", async ({ lab, signedIn: page }) => {
  const dd = await startDatadeck(lab);
  const frame = await openProject(lab, page);
  const reconnecting = frame.getByText("다시 연결하는 중…");
  await expect(reconnecting).toHaveCount(0);
  await dd.stop();
  // In the gap the made-up /proc still lists datadeck, so the relay passes the requests on and they get 502. On a
  // real host the kernel says nothing listens and the relay answers 404 (이 포트에는 돌고 있는 도구가 없습니다.)
  // until datadeck is back.
  await expect(reconnecting).toBeVisible();
  // Same home, same port, same token.
  const again = await startDatadeck(lab, dd.port);
  expect(again.token).toBe(dd.token);
  await expect(reconnecting).toHaveCount(0, { timeout: 10_000 });
  await expect(frame.getByText("워크북", { exact: true })).toBeVisible();
  // The relay still signs the frame in: an agent's change shows in it.
  await pick(frame, "Sheet1");
  const cell = sheetCell(frame, 0, 1);
  await expect(cell).toHaveText("0");
  await agentApply(again, [{ op: "set_cells", book: "iv", sheet: "Sheet1", column: "I", row: 0, values: [5] }]);
  await expect(cell).toHaveText("5");
});

test("the Pages screen starts datadeck when it is not running", async ({ lab, signedIn: page }) => {
  const mark = markScript(lab);
  await page.goto(`${lab.url}/reviews`);
  await expect.poll(() => marked(mark)).toBe("serve");
  await expect(page.getByRole("status")).toHaveText("datadeck 시작하는 중…");
});

test("the Pages screen says when datadeck could not be started", async ({ lab, signedIn: page }) => {
  await page.route("**/api/reviews/start", (route) => route.abort());
  await page.goto(`${lab.url}/reviews`);
  await expect(page.getByRole("alert")).toHaveText("도구를 시작하지 못했습니다.");
});

test("the Pages screen says when a started datadeck never appears", async ({ lab, signedIn: page }) => {
  const mark = markScript(lab);
  // The page's clock runs the 20 s of looking at once.
  await page.clock.install();
  await page.goto(`${lab.url}/reviews`);
  await expect.poll(() => marked(mark)).toBe("serve");
  await expect(page.getByRole("status")).toHaveText("datadeck 시작하는 중…");
  await page.clock.runFor(21_000);
  await expect(page.getByRole("alert")).toHaveText("20초를 기다렸지만 시작한 도구가 목록에 나오지 않았습니다: datadeck");
  await expect(page.getByRole("status")).toHaveCount(0);
  // One that comes later, on a slow server, takes the note away at the next look.
  await startDatadeck(lab);
  await page.clock.runFor(10_000);
  await expect(page.getByRole("link", { name: "a&b #1+" })).toBeVisible();
  await expect(page.getByRole("alert")).toHaveCount(0);
});

test("another account's datadeck shared with the user is not the one the Pages screen waits for", async ({ lab, signedIn: page }) => {
  const mark = markScript(lab);
  // It answers its list to anyone, so labdeck lists it as shared.
  const theirs = createServer((_request, response) => {
    response.setHeader("content-type", "application/json");
    response.end(JSON.stringify({ projects: [{ path: "/work/theirs.datadeck", name: "theirs" }] }));
  });
  await new Promise<void>((done) => theirs.listen(0, "127.0.0.1", done));
  try {
    await lab.listShared();
    const port = (theirs.address() as AddressInfo).port;
    lab.review(901, "datadeck", port, process.getuid!() + 1);
    await page.goto(`${lab.url}/reviews`);
    await expect.poll(() => marked(mark)).toBe("serve");
    await expect(page.getByRole("link", { name: "theirs" })).toBeVisible();
    await expect(page.getByRole("status")).toHaveText("datadeck 시작하는 중…");
    // A kept window of the user's own datadeck on that port does not open their page: it starts the user's own.
    await page.goto(`${lab.url}/reviews/open?port=${port}&name=a&mark=datadeck`);
    await expect(page.getByRole("status")).toHaveText("datadeck 시작하는 중…");
    await expect(page.locator("iframe")).toHaveCount(0);
    // Their window, once their page is gone, says so and starts nothing of the user's.
    theirs.close();
    rmSync(join(lab.procDir, "901"), { recursive: true });
    const started = startedForPage(page);
    await page.goto(`${lab.url}/reviews/open?port=${port}&name=theirs&mark=datadeck&owner=someone`);
    await expect(page.getByRole("alert")).toContainText("이 포트에는 띄워 둔 페이지가 없습니다.");
    expect(started).toEqual([]);
  } finally {
    theirs.close();
  }
});

test("a kept datadeck window starts datadeck, and one of another tool starts nothing", async ({ lab, signedIn: page }) => {
  const mark = markScript(lab);
  const port = await freePort();
  const started = startedForPage(page);
  await page.goto(`${lab.url}/reviews/open?port=${port}&name=a&mark=TeX`);
  await expect(page.getByRole("alert")).toContainText("이 포트에는 띄워 둔 페이지가 없습니다.");
  expect(started).toEqual([]);
  // Looking for the started tool does not ask about Sunlight's library.
  const library: string[] = [];
  page.on("request", (request) => new URL(request.url()).pathname === "/api/papers" && library.push(request.url()));
  await page.goto(`${lab.url}/reviews/open?port=${port}&name=a&mark=datadeck`);
  await expect(page.getByRole("status")).toHaveText("datadeck 시작하는 중…");
  await expect.poll(() => marked(mark)).toBe("serve");
  await expect.poll(() => started).toEqual(["datadeck"]);
  await page.waitForTimeout(2500);
  expect(library).toEqual([]);
});
