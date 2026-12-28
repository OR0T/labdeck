import type net from "node:net";
import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { Frame, Page, TestInfo } from "@playwright/test";
import type { ProgramsOverview, Workspace } from "../src/programs/types";
import { BINARY, expect, keyHeader, Lab, otherPort, PASSWORD, test } from "./fixtures";

// Set LABDECK_TEST_XPRA to an xpra that works here; without it the tests of a real one are passed over.
const REAL_XPRA = process.env.LABDECK_TEST_XPRA ?? "";
const REAL_HTML = "/usr/share/xpra/www";

test("shows clear install guidance when xpra is missing", async ({ page }) => {
  const lab = new Lab();
  lab.env = { LABDECK_XPRA: "", LABDECK_XPRA_LOGIN_ENV: "0" };
  try {
    await lab.start();
    await page.addInitScript(() => localStorage.setItem("labdeck.layout", '"classic"'));
    await lab.signIn(page);
    await page.goto(`${lab.url}/programs`);
    await expect(page.getByTestId("xpra-unavailable")).toBeVisible();
    await expect(page.getByTestId("xpra-unavailable")).toContainText("xpra");
  } finally {
    lab.cleanup();
  }
});

async function overview(lab: Lab, page: Page): Promise<ProgramsOverview> {
  return (await page.request.get(`${lab.url}/api/programs`, { headers: await keyHeader(page) })).json();
}

/** Ends every display the test started: they would outlive the server. */
async function closeAll(lab: Lab, page: Page) {
  const headers = await keyHeader(page);
  const { workspaces } = await overview(lab, page);
  await Promise.all(workspaces.map(({ id }) => page.request.delete(`${lab.url}/api/programs/workspaces/${id}`, { headers })));
}

/** Ends what runs with the folder of this test on its command line or in its environment. */
function endAll(lab: Lab) {
  for (const pid of readdirSync("/proc").filter((name) => /^\d+$/.test(name))) {
    try {
      if (["cmdline", "environ"].some((file) => readFileSync(`/proc/${pid}/${file}`, "utf8").includes(lab.dir))) process.kill(Number(pid));
    } catch {
      // It has ended, or is not ours to read.
    }
  }
}

/** Numbers of its own for every test of every project: they run at the same time. */
const PROJECTS = ["phone", "tablet", "ipad", "webkit"];
const display = (testInfo: TestInfo, test: number) => String(300 + 100 * PROJECTS.indexOf(testInfo.project.name) + 10 * test);

/** A labdeck with a real xpra, and the page signed in with a mouse or a finger. */
async function real(page: Page, testInfo: TestInfo, number: number, run: (lab: Lab) => Promise<void>, env: Record<string, string> = {}) {
  test.skip(!existsSync(REAL_XPRA) || !existsSync(join(REAL_HTML, "index.html")), "LABDECK_TEST_XPRA is not set or xpra-html5 is missing");
  test.setTimeout(300_000);
  const lab = new Lab();
  // What runs in the terminals is looked for among the real processes.
  Object.defineProperty(lab, "procDir", { value: "/proc" });
  lab.env = { LABDECK_XPRA: REAL_XPRA, LABDECK_XPRA_HTML: REAL_HTML, LABDECK_XPRA_LOGIN_ENV: "0", LABDECK_XPRA_DISPLAY_BASE: display(testInfo, number), ...env };
  let done = false;
  try {
    await lab.start();
    await prepare(page);
    await lab.signIn(page);
    await run(lab);
    done = true;
  } finally {
    // A server that a test stopped has to be there to close them.
    if (!(await fetch(`${lab.url}/api/health`).catch(() => null))) await lab.start().catch(() => {});
    await closeAll(lab, page).catch(() => {});
    // Displays and programs; labdeck and the tmux server are the lab's own to end.
    const left = execFileSync("ps", ["-u", String(process.getuid!()), "-o", "pid=,args="], { encoding: "utf8" })
      .split("\n")
      .filter((line) => line.includes(lab.dir) && !line.includes("labdeck serve") && !line.includes("tmux -L"));
    // A test that ran out of time, or whose browser ended, has no page left to close them with.
    if (left.length) endAll(lab);
    lab.cleanup();
    // Of a test that failed, its own failure is told.
    if (done) expect(left).toEqual([]);
  }
}

/** One screen at a time. Without touch it is a computer with a mouse, which this browser does not say. */
async function prepare(page: Page) {
  await page.addInitScript(() => {
    if (window.top === window) localStorage.setItem("labdeck.layout", '"classic"');
    if (navigator.maxTouchPoints) return;
    const real = window.matchMedia.bind(window);
    window.matchMedia = (query) => (query === "(pointer: fine)" ? Object.assign(real("all")) : real(query));
  });
}

const terminal = (page: Page) => page.getByTestId("workspace-terminal");
const pills = (page: Page) => page.locator(".prog-win-pill");
const viewer = (page: Page) => page.locator(".prog-viewer");
const canvas = (page: Page) => page.frameLocator("iframe[title='프로그램 화면']").locator("div.window canvas").first();
const screenFrame = (page: Page): Frame | undefined => page.frames().find((frame) => frame.url().includes("//xpra-"));

/** A new workspace by its button; the page is there once the display is on. */
async function make(lab: Lab, page: Page): Promise<Workspace> {
  await page.goto(`${lab.url}/programs`);
  await page.getByRole("button", { name: "새 작업 공간", exact: true }).click();
  await expect(page).toHaveURL(/\/programs\/w\/[0-9a-f]{8}/);
  const id = /\/w\/([0-9a-f]{8})/.exec(page.url())![1];
  await expect.poll(async () => (await overview(lab, page)).workspaces.find((one) => one.id === id)?.display.state, { timeout: 60_000 }).toBe("on");
  return (await overview(lab, page)).workspaces.find((one) => one.id === id)!;
}

/** A line sent by the terminal's own keys, not the page's. */
function sendLine(lab: Lab, workspace: Workspace, line: string) {
  lab.tmux("send-keys", "-t", workspace.terminal!.pane, "-l", line);
  lab.tmux("send-keys", "-t", workspace.terminal!.pane, "Enter");
}

const said = (file: string) => (existsSync(file) ? readFileSync(file, "utf8").trim() : "");

/** Marks the page in the frame, to see later that it is still the same one. */
const mark = (page: Page) => screenFrame(page)!.evaluate(() => void Object.assign(window, { labdeckMark: 1 }));
const marked = (page: Page) => screenFrame(page)!.evaluate(() => "labdeckMark" in window);

async function drag(page: Page, dx: number) {
  const box = (await page.getByRole("separator", { name: "터미널과 툴 창 사이 경계" }).boundingBox())!;
  const [x, y] = [box.x + box.width / 2, box.y + box.height / 2];
  await page.mouse.move(x, y);
  await page.mouse.down();
  // Slow, with stops: longer than the terminal waits before it tells its size.
  for (let step = 1; step <= 5; step++) {
    await page.mouse.move(x + (dx * step) / 5, y);
    await page.waitForTimeout(250);
  }
  await page.mouse.up();
}

test.describe("on a wide screen with a mouse", () => {
  test.use({ hasTouch: false, viewport: { width: 1440, height: 900 } });
  test.beforeEach(({}, testInfo) => test.skip(testInfo.project.name === "phone" || testInfo.project.name === "ipad", "wide screens only"));

  test("real xpra: a program typed in the terminal opens beside it, and both live on through dragging, folding, a reload and a restart", async ({ page }, testInfo) => {
    await real(page, testInfo, 0, async (lab) => {
      const sizes: string[] = [];
      page.on("websocket", (socket) => socket.url().includes("/ws/term") && socket.on("framesent", ({ payload }) => typeof payload === "string" && payload.includes('"resize"') && sizes.push(payload)));
      const workspace = await make(lab, page);
      const pane = workspace.terminal!.pane;

      // The terminal has the keyboard, and the empty side says what comes there.
      await expect(page.getByText("터미널에서 프로그램을 실행하면 창이 여기에 나타납니다.")).toBeVisible({ timeout: 60_000 });
      await expect(terminal(page).locator(".term-capture")).toBeFocused();
      await page.keyboard.type("/usr/bin/xterm -u8 -geometry 80x24+20+20 -title e2e-first -e /bin/sh &\n");
      await expect(pills(page)).toHaveText(["e2e-first"], { timeout: 60_000 });
      await expect(canvas(page)).toBeVisible();
      // The new window does not take the keyboard from the terminal.
      await page.waitForTimeout(1500);
      await page.keyboard.type("echo still-here");
      await expect.poll(() => lab.screen(pane)).toContain("echo still-here");

      // Clicked, the program has it, and the terminal has not.
      const typed = join(lab.home, "typed.txt");
      const hands = page.waitForResponse((response) => response.url().endsWith("/__labdeck/hands"));
      await canvas(page).click();
      expect((await hands).status()).toBe(204);
      await page.waitForTimeout(500);
      await page.keyboard.type(`echo In_Tool-1 > ${typed}\n`, { delay: 20 });
      await expect.poll(() => said(typed), { timeout: 30_000 }).toBe("In_Tool-1");
      expect(lab.screen(pane)).not.toContain("In_Tool-1");
      // A button of the bar leaves it there.
      await page.getByRole("button", { name: "EN", exact: true }).click();
      await page.keyboard.type(`echo again > ${typed}\n`, { delay: 20 });
      await expect.poll(() => said(typed), { timeout: 30_000 }).toBe("again");
      await terminal(page).locator(".xterm-screen").click();
      await page.keyboard.type("-too");
      await expect.poll(() => lab.screen(pane)).toContain("echo still-here-too");

      // The divider: the terminal is told one size, at the end, and the programs' page stays.
      await mark(page);
      await page.waitForTimeout(500);
      sizes.length = 0;
      const columns = Number(await terminal(page).locator(".term").getAttribute("data-cols"));
      await drag(page, 160);
      await expect.poll(async () => Number(await terminal(page).locator(".term").getAttribute("data-cols"))).toBeGreaterThan(columns + 10);
      await page.waitForTimeout(1000);
      expect(sizes).toHaveLength(1);

      // Folded away, the terminal keeps its size and the program its place.
      const place = () => screenFrame(page)!.evaluate(() => [innerWidth, innerHeight, ...[...document.querySelectorAll("div.window")].map((win) => win.getBoundingClientRect().left)]);
      const before = await place();
      await page.getByRole("button", { name: "툴 창 접기" }).click();
      await expect(page.locator(".ws-tool")).toBeHidden();
      await page.waitForTimeout(800);
      expect(await place()).toEqual(before);
      await page.getByTitle("툴 창 펴기").click();
      await expect(canvas(page)).toBeVisible();
      await page.getByRole("button", { name: "터미널 쪽 접기" }).click();
      await expect(terminal(page)).toBeHidden();
      await page.getByTitle("터미널 펴기").click();
      await expect(terminal(page)).toBeVisible();
      await page.getByRole("tab", { name: "에이전트" }).click();
      await expect(page.getByTestId("agent-start")).toBeVisible();
      await page.getByRole("button", { name: "터미널과 에이전트를 위아래로 함께 보기" }).click();
      await expect(terminal(page)).toBeVisible();
      await expect(page.getByTestId("agent-start")).toBeVisible();
      await page.getByRole("button", { name: "터미널과 에이전트를 위아래로 함께 보기" }).click();
      await page.getByRole("tab", { name: "터미널" }).click();
      expect(await marked(page)).toBe(true);
      await expect(viewer(page)).toHaveAttribute("data-reach", "on");
      await expect(pills(page)).toHaveText(["e2e-first"]);

      // A reload brings the same panes back, and the program goes on.
      await page.reload();
      await expect(pills(page)).toHaveText(["e2e-first"], { timeout: 60_000 });
      await expect(terminal(page).locator(".term")).toHaveAttribute("data-pane", pane);
      // labdeck starts again: nobody has to press anything.
      lab.stopServer();
      await expect(viewer(page)).toHaveAttribute("data-reach", /lost|asking/, { timeout: 30_000 });
      await lab.start();
      await expect(viewer(page)).toHaveAttribute("data-reach", "on", { timeout: 90_000 });
      await expect(canvas(page)).toBeVisible({ timeout: 30_000 });
      await canvas(page).click();
      await page.waitForTimeout(500);
      await page.keyboard.type(`echo after > ${typed}\n`, { delay: 20 });
      await expect.poll(() => said(typed), { timeout: 30_000 }).toBe("after");

      // Closing names what is open.
      await page.getByRole("button", { name: "작업 공간 메뉴" }).click();
      await page.getByRole("button", { name: "작업 공간 닫기" }).click();
      const dialog = page.getByRole("dialog", { name: "작업 공간 닫기" });
      await expect(dialog).toContainText("e2e-first");
      await expect(dialog).toContainText("저장하지 않은 작업이 사라집니다");
      await dialog.getByRole("button", { name: "닫기" }).click();
      await expect(page).toHaveURL(/\/programs$/, { timeout: 30_000 });
      await expect(page.getByTestId("workspace-row")).toHaveCount(0);
    });
  });

  test("real xpra: a second device takes the programs' screen over, the first says so and takes it back only when asked", async ({ page, browser }, testInfo) => {
    await real(page, testInfo, 1, async (lab) => {
      const workspace = await make(lab, page);
      sendLine(lab, workspace, "/usr/bin/xterm -title e2e-shared &");
      await expect(pills(page)).toHaveText(["e2e-shared"], { timeout: 60_000 });

      const context = await browser.newContext({ viewport: { width: 1440, height: 900 } });
      try {
        const other = await context.newPage();
        await prepare(other);
        await lab.signInOneSite(other);
        const asked: string[] = [];
        for (const [name, one] of [["first", page], ["second", other]] as const) {
          one.on("request", (request) => request.url().endsWith(`/${workspace.id}/open`) && asked.push(name));
        }
        await other.goto(`${lab.oneSite}/programs/w/${workspace.id}`);
        await expect(pills(other)).toHaveText(["e2e-shared"], { timeout: 60_000 });
        await expect(page.getByText("다른 기기나 창에서 이 화면을 보고 있습니다.")).toBeVisible({ timeout: 30_000 });
        // Each asked once, and neither goes on asking.
        await page.waitForTimeout(12_000);
        expect(asked).toEqual(["second", "first"]);
        await expect(viewer(other)).toHaveAttribute("data-reach", "on");

        await page.getByRole("button", { name: "여기서 보기" }).click();
        await expect(pills(page)).toHaveText(["e2e-shared"], { timeout: 60_000 });
        await expect(other.getByText("다른 기기나 창에서 이 화면을 보고 있습니다.")).toBeVisible({ timeout: 30_000 });
      } finally {
        await context.close();
      }
    });
  });

  test("real xpra: an agent is started beside the programs, stopped with 멈춤 and let go on with 계속", async ({ page }, testInfo) => {
    // An agent that says what it was given and writes down the keys it gets.
    const bin = testInfo.outputPath("bin");
    mkdirSync(bin, { recursive: true });
    const keys = join(bin, "keys");
    writeFileSync(
      join(bin, "claude"),
      `#!/bin/bash\necho "agent in $PWD"\nstty -icanon -echo -isig\nwhile :; do k=$(dd bs=1 count=1 2>/dev/null | od -An -tx1); echo $k >> ${keys}; [ "$k" = " 71" ] && { stty sane; exit; }; done\n`,
      { mode: 0o755 },
    );
    await real(
      page,
      testInfo,
      2,
      async (lab) => {
        const workspace = await make(lab, page);
        await page.getByRole("tab", { name: "에이전트" }).click();
        await expect(page.getByTestId("agent-strip")).toHaveCount(0);
        await page.getByRole("button", { name: "Claude 시작" }).click();
        await expect(page.getByTestId("agent").locator(".term")).toBeVisible({ timeout: 60_000 });
        const strip = page.getByTestId("agent-strip");
        await expect(strip).toContainText("조작하지 않고 있습니다", { timeout: 60_000 });
        const agent = async () => (await overview(lab, page)).workspaces[0].agent!;
        await expect.poll(async () => lab.screen((await agent()).pane)).toContain("agent in");

        // The server is slow to answer: the press counts all the same, and says how far it is.
        await page.route(`**/${workspace.id}/control`, async (route) => {
          await new Promise((done) => setTimeout(done, 4000));
          await route.continue();
        });
        await strip.getByRole("button", { name: "멈춤" }).click();
        await expect(strip).toContainText("멈추는 중");
        await expect(strip).toContainText("아직 움직이고 있을 수 있습니다", { timeout: 4000 });
        await expect(strip).toContainText("멈췄습니다", { timeout: 15_000 });
        await expect.poll(() => said(keys)).toBe("1b");
        await page.unroute(`**/${workspace.id}/control`);
        // Refused, it is said where the button is.
        await page.route(`**/${workspace.id}/control`, (route) => route.abort());
        await strip.getByRole("button", { name: "계속" }).click();
        await expect(strip.getByRole("alert")).toContainText("계속하지 못했습니다");
        await page.unroute(`**/${workspace.id}/control`);
        await strip.getByRole("button", { name: "계속" }).click();
        await expect(strip).toContainText("조작하지 않고 있습니다");

        // It ends by itself: its last words stay, and it can be started again or put away.
        lab.tmux("send-keys", "-t", (await agent()).pane, "q");
        await expect(page.getByTestId("agent")).toContainText("Claude가 끝났습니다", { timeout: 20_000 });
        await expect(strip).toHaveCount(0);
        await page.getByTestId("agent").getByRole("button", { name: "끝내기" }).click();
        await page.getByRole("dialog").getByRole("button", { name: "끝내기" }).click();
        await expect(page.getByTestId("agent-start")).toBeVisible();

        // One that labdeck did not start uses the tools: it can be stopped all the same.
        await expect(strip).toHaveCount(0);
        execFileSync(BINARY, ["tool", "windows"], { env: { ...process.env, LABDECK_WORKSPACE: join(lab.dir, "state/xpra/w", workspace.id) } });
        await strip.getByRole("button", { name: "멈춤" }).click();
        await expect(strip).toContainText("멈췄습니다", { timeout: 15_000 });
      },
      { PATH: `${bin}:${process.env.PATH}` },
    );
  });

  test("real xpra: a favourite goes to the prompt without Enter, and a closed terminal is opened again", async ({ page }, testInfo) => {
    await real(page, testInfo, 3, async (lab) => {
      const workspace = await make(lab, page);
      await page.getByRole("button", { name: "즐겨찾기" }).click();
      await page.getByRole("button", { name: "즐겨찾기 추가" }).click();
      const form = page.getByRole("dialog", { name: "즐겨찾기 추가" });
      await form.getByLabel("이름").fill("기다리기");
      await form.getByLabel("명령").fill("sleep 1000");
      await form.getByRole("button", { name: "저장" }).click();
      await page.getByRole("dialog", { name: "즐겨찾기" }).getByRole("button", { name: "기다리기 터미널에 넣기" }).click();
      await expect(page.getByRole("dialog")).toHaveCount(0);
      const screen = () => lab.screen(workspace.terminal!.pane);
      await expect.poll(screen).toContain("sleep 1000");
      expect(lab.tmux("display-message", "-p", "-t", workspace.terminal!.pane, "#{pane_current_command}")).not.toBe("sleep");
      await expect(terminal(page).locator(".term-capture")).toBeFocused();
      await page.keyboard.press("Enter");
      await expect.poll(() => lab.tmux("display-message", "-p", "-t", workspace.terminal!.pane, "#{pane_current_command}")).toBe("sleep");
      // The same one stands on the empty side; with a program at the prompt it says why it did nothing.
      await page.locator(".prog-viewer-stage").getByRole("button", { name: "기다리기 터미널에 넣기" }).click();
      await expect(page.locator(".prog-viewer-stage").getByRole("alert")).toContainText("명령을 넣지 않았습니다");

      lab.tmux("kill-session", "-t", workspace.terminal!.session);
      await expect(page.getByText("터미널이 닫혔습니다.")).toBeVisible({ timeout: 20_000 });
      await terminal(page).getByRole("button", { name: "새 터미널" }).click();
      await expect(terminal(page).locator(".term")).toBeVisible({ timeout: 20_000 });
      await page.getByRole("button", { name: "작업 공간 메뉴" }).click();
      await page.getByRole("button", { name: "이름 바꾸기" }).click();
      await page.getByRole("dialog").getByLabel("이름").fill("칩 v1.2: \"it's\"");
      await page.getByRole("dialog").getByRole("button", { name: "저장" }).click();
      await expect(page.getByRole("heading", { name: "칩 v1.2: \"it's\"" })).toBeVisible();
    });
  });

  test("real xpra: Hangul typed into a program arrives whole and in order", async ({ page, browserName }, testInfo) => {
    test.skip(browserName !== "chromium", "only Chromium lets a test compose");
    await real(page, testInfo, 4, async (lab) => {
      const workspace = await make(lab, page);
      const out = join(lab.home, "hangul.txt");
      sendLine(lab, workspace, `LC_ALL=C.UTF-8 /usr/bin/xterm -u8 -title e2e-hangul -e /bin/sh -c "cat > ${out}" &`);
      await expect(pills(page)).toHaveText(["e2e-hangul"], { timeout: 60_000 });
      await canvas(page).click();
      await page.waitForTimeout(500);
      const frame = await page.context().newCDPSession(screenFrame(page)!).catch(() => page.context().newCDPSession(page));
      const compose = async (steps: string[], done: string) => {
        for (const text of steps) await frame.send("Input.imeSetComposition", { text, selectionStart: text.length, selectionEnd: text.length });
        await frame.send("Input.insertText", { text: done });
      };
      await page.keyboard.type("a ");
      await compose(["ㅎ", "하", "한"], "한");
      await compose(["ㄱ", "그", "글"], "글");
      await page.keyboard.type(" b");
      await page.keyboard.press("Backspace");
      await page.keyboard.type("c\n");
      await expect.poll(() => said(out), { timeout: 30_000 }).toBe("a 한글 c");
    });
  });

  test("real xpra: a window its program took back at once is not left on the screen, and comes when it is shown", async ({ page }, testInfo) => {
    await real(page, testInfo, 6, async (lab) => {
      const workspace = await make(lab, page);
      const go = join(lab.dir, "show-it");
      sendLine(lab, workspace, `/usr/bin/python3 ${join(process.cwd(), "e2e/hidden-window.py")} ${go}`);
      const drawn = () => page.frameLocator("iframe[title='프로그램 화면']").locator("div.window");
      await expect(pills(page).filter({ hasText: "stays" })).toBeVisible({ timeout: 30_000 });
      // Longer than labdeck takes to see it.
      await page.waitForTimeout(2000);
      await expect(pills(page)).toHaveText(["again", "stays"]);
      await expect(drawn()).toHaveCount(2);
      writeFileSync(go, "");
      await expect(pills(page)).toHaveText(["again", "stays", "taken"]);
      await expect(drawn()).toHaveCount(3);
      await page.waitForTimeout(1000);
      await expect(drawn()).toHaveCount(3);
    });
  });

  test("real xpra: a drag begun beside a window, or on the bar, marks no words", async ({ page }, testInfo) => {
    await real(page, testInfo, 7, async (lab) => {
      const workspace = await make(lab, page);
      const typed = join(lab.home, "typed.txt");
      sendLine(lab, workspace, "/usr/bin/xterm -geometry 50x12+60+60 -title first-one -e /bin/sh &");
      await expect(pills(page)).toHaveText(["first-one"], { timeout: 60_000 });
      await expect(canvas(page)).toBeVisible();
      const ground = (await page.getByTitle("프로그램 화면").boundingBox())!;
      const win = (await canvas(page).boundingBox())!;
      const into = [win.x + win.width / 2, win.y + win.height / 2];
      for (const [x, y] of [[ground.x + 20, ground.y + 8], [ground.x + ground.width - 5, ground.y - 20]]) {
        await page.mouse.move(x, y);
        await page.mouse.down();
        await page.mouse.move(into[0], into[1], { steps: 8 });
        const marked = [await screenFrame(page)!.evaluate(() => String(getSelection())), await page.evaluate(() => String(getSelection()))];
        await page.mouse.up();
        // WebKit counts the end of a line between two boxes, of which nothing shows.
        expect(marked.map((words) => words.trim())).toEqual(["", ""]);
      }
      // The field that takes the keys is not part of it.
      await canvas(page).click();
      await page.waitForTimeout(500);
      await page.keyboard.type(`echo typed > ${typed}\n`, { delay: 20 });
      await expect.poll(() => said(typed), { timeout: 30_000 }).toBe("typed");
    });
  });

  test("real xpra: a program shows in a window of labdeck, and where the Mac has labdeck on another port", async ({ page }, testInfo) => {
    let proxy: net.Server | undefined;
    await real(page, testInfo, 5, async (lab) => {
      const own = lab.port;
      try {
        proxy = await otherPort(own);
        lab.port = (proxy.address() as net.AddressInfo).port;
        await page.context().addInitScript(() => window.top === window && localStorage.setItem("labdeck.layout", '"desktop"'));
        const response = await page.request.post(`${lab.url}/api/auth/login`, { data: { password: PASSWORD, remember: true } });
        await page.context().addInitScript((key) => window.top === window && localStorage.setItem("labdeck.device-key", JSON.stringify(key)), response.headers()["x-labdeck-key"]);
        await page.goto(`${lab.url}/programs`);
        await page.getByRole("button", { name: "새 작업 공간", exact: true }).click();
        await expect(page.getByTestId("workspace")).toBeVisible({ timeout: 30_000 });
        await expect.poll(async () => (await overview(lab, page)).workspaces[0]?.display.state, { timeout: 60_000 }).toBe("on");
        sendLine(lab, (await overview(lab, page)).workspaces[0], "/usr/bin/xterm -title seen-xterm &");
        // Its window may be too narrow for both sides: then the tab says that there is something new.
        const tab = page.getByRole("tab", { name: /툴 창/ });
        await expect(tab.or(pills(page)).first()).toBeVisible({ timeout: 60_000 });
        if (await tab.count()) {
          await expect(tab.getByLabel("새로운 내용 있음")).toBeVisible({ timeout: 60_000 });
          await tab.click();
        }
        await expect(pills(page)).toHaveText(["seen-xterm"], { timeout: 60_000 });
        await expect(canvas(page)).toBeVisible();
      } finally {
        lab.port = own;
        proxy?.close();
      }
    });
  });
});

test.describe("on a phone", () => {
  test.beforeEach(({}, testInfo) => test.skip(testInfo.project.name !== "phone" && testInfo.project.name !== "ipad", "narrow screens only"));

  test("real xpra: three tabs, a mark where something came, and a program under the finger", async ({ page }, testInfo) => {
    await real(page, testInfo, 0, async (lab) => {
      const opened: string[] = [];
      page.on("request", (request) => request.url().endsWith("/open") && opened.push(request.url()));
      const workspace = await make(lab, page);
      const tabs = page.getByRole("tab");
      await expect(tabs).toHaveText(["터미널", "툴 창", "에이전트"]);
      const typed = join(lab.home, "typed.txt");
      sendLine(lab, workspace, `/usr/bin/xterm -geometry 40x14+4+4 -title e2e-phone -e /bin/sh &`);
      // The window marks its tab and leaves the terminal in front; the display is not taken unseen.
      const tool = page.getByRole("tab", { name: /툴 창/ });
      await expect(tool.getByLabel("새로운 내용 있음")).toBeVisible({ timeout: 60_000 });
      await expect(terminal(page)).toBeVisible();
      expect(opened).toEqual([]);

      await tool.tap();
      await expect(tool.getByLabel("새로운 내용 있음")).toHaveCount(0);
      await expect(pills(page)).toHaveText(["e2e-phone"], { timeout: 60_000 });
      await mark(page);
      await canvas(page).tap();
      await page.getByRole("button", { name: "화면 키보드" }).tap();
      await page.waitForTimeout(500);
      await page.keyboard.type(`echo finger > ${typed}\n`, { delay: 30 });
      await expect.poll(() => said(typed), { timeout: 30_000 }).toBe("finger");

      // Through the other tabs and back it is the same page, still connected.
      await page.getByRole("tab", { name: /에이전트/ }).tap();
      await expect(page.getByTestId("agent-start")).toBeVisible();
      await page.getByRole("tab", { name: /터미널/ }).tap();
      await expect(terminal(page)).toBeVisible();
      await tool.tap();
      expect(await marked(page)).toBe(true);
      await expect(viewer(page)).toHaveAttribute("data-reach", "on");
      expect(opened).toHaveLength(1);
    });
  });
});
