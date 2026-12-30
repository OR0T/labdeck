// What a window that nothing shows stops doing, and what it keeps.
import type { Page, WebSocket as Socket } from "@playwright/test";
import { execFileSync } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";
import { append, expect, say, test, type Lab } from "./fixtures";
import { tinyPdf } from "./pdf";

test.skip(({ viewport }) => (viewport?.width ?? 0) < 900, "wide screens only");

const win = (page: Page, title: string) => page.locator(".win").filter({ has: page.locator(".win-title", { hasText: title }) });
const host = (page: Page) => page.locator(".term-host");
const shown = (page: Page) => host(page).evaluate((element) => (element as HTMLElement & { labdeckView(): { rows: string[] } }).labdeckView().rows.join("\n"));

async function desktop(lab: Lab, page: Page, path: string, renderer = "dom") {
  await page.addInitScript((renderer) => localStorage.setItem("labdeck.terminal-renderer", JSON.stringify(renderer)), renderer);
  await page.goto(`${lab.url}/api/desk`);
  await page.evaluate(() => localStorage.setItem("labdeck.layout", '"desktop"'));
  await page.goto(`${lab.url}${path}`);
}

/** Another window, over all there are: its application from the search. */
async function cover(page: Page) {
  await page.getByRole("button", { name: "검색", exact: true }).click();
  await page.keyboard.type("설정");
  await page.keyboard.press("Enter");
  await expect(page.getByTestId("window")).toHaveCount(2);
}

/** Runs a command in the terminal from outside the page, and waits for it on tmux's screen. */
async function print(lab: Lab, text: string) {
  lab.tmux("send-keys", "-t", "main:0.0", `echo ${text}-$((40+2))`, "Enter");
  await expect.poll(() => lab.screen("main:0.0")).toContain(`${text}-42`);
}

/** How many changes the terminal's screen takes in a second and a half of output. */
async function redrawn(lab: Lab, page: Page) {
  lab.tmux("send-keys", "-t", "main:0.0", "while true; do echo going on; sleep 0.05; done", "Enter");
  await page.waitForTimeout(500);
  const changes = await host(page).evaluate(async (element) => {
    let count = 0;
    const watch = new MutationObserver((list) => (count += list.length));
    watch.observe(element.querySelector(".xterm-screen")!, { subtree: true, childList: true, characterData: true });
    await new Promise((done) => setTimeout(done, 1500));
    watch.disconnect();
    return count;
  });
  lab.tmux("send-keys", "-t", "main:0.0", "C-c");
  // The prompt is back: what is typed before that is lost.
  await expect.poll(() => lab.screen("main:0.0").trimEnd().split("\n").at(-1)).not.toMatch(/going on$|\^C$/);
  return changes;
}

for (const renderer of ["dom", "webgl"]) {
  test(`a terminal wholly under another window is not drawn and takes its output in, ${renderer}`, async ({ lab, signedIn: page }) => {
    await desktop(lab, page, "/s/main?view=term", renderer);
    await expect(host(page)).toHaveAttribute("data-renderer", renderer);
    await print(lab, "before");
    await cover(page);
    await expect(win(page, "main")).toHaveAttribute("data-covered", "true");
    await expect.poll(() => host(page).evaluate((element) => element.checkVisibility())).toBe(false);
    expect(await redrawn(lab, page)).toBe(0);
    await print(lab, "unseen");
    await expect.poll(() => shown(page)).toContain("unseen-42");
    // All windows at once shows every one of them.
    await page.keyboard.press("Control+Alt+ArrowUp");
    await expect(win(page, "main")).not.toHaveAttribute("data-covered", "true");
    await page.keyboard.press("Control+Alt+ArrowUp");
    await expect(win(page, "main")).toHaveAttribute("data-covered", "true");
    // Seen again, it shows what came meanwhile in its first frame.
    await print(lab, "later");
    await expect.poll(() => shown(page)).toContain("later-42");
    await win(page, "main").evaluate((element) => {
      (window as unknown as { seenAfter: Promise<number> }).seenAfter = new Promise<number>((done) => {
        new MutationObserver((_, watch) => {
          if (element.hasAttribute("data-covered")) return;
          watch.disconnect();
          let count = 0;
          const look = () => {
            const drawn = element.querySelector(".xterm-rows");
            if (!drawn || drawn.textContent!.includes("later-42")) return done(count);
            count++;
            requestAnimationFrame(look);
          };
          requestAnimationFrame(look);
        }).observe(element, { attributes: true, attributeFilter: ["data-covered"] });
      });
    });
    await page.keyboard.press("Control+Alt+KeyW");
    await expect(win(page, "main")).not.toHaveAttribute("data-covered", "true");
    // WebGL leaves no text in the page to look for.
    if (renderer === "dom") expect(await page.evaluate(() => (window as unknown as { seenAfter: Promise<number> }).seenAfter)).toBe(0);
    expect(await shown(page)).toContain("later-42");
    await expect(host(page)).toBeVisible();
    // And it is typed in as before.
    await host(page).click();
    await page.keyboard.type("echo typed-$((40+2))\n");
    await expect.poll(() => lab.screen("main:0.0")).toContain("typed-42");
  });
}

test("a window covered while it has the keyboard stops being drawn once the keyboard leaves it", async ({ lab, signedIn: page }) => {
  await desktop(lab, page, "/s/main?view=term");
  await expect(host(page)).toHaveAttribute("data-renderer", "dom");
  await host(page).click();
  // A new window of the same application, by its key: the keyboard stays where it was.
  await page.keyboard.press("Control+Alt+KeyN");
  await expect(page.getByTestId("window")).toHaveCount(2);
  await page.getByTestId("window").nth(1).locator(".win-body").click({ position: { x: 20, y: 300 } });
  await expect(win(page, "main")).toHaveAttribute("data-covered", "true");
});

test("a terminal unseen for a while gives its GPU context back, and takes another when seen", async ({ lab, signedIn: page }) => {
  await desktop(lab, page, "/s/main?view=term", "webgl");
  await expect(host(page)).toHaveAttribute("data-renderer", "webgl");
  await page.keyboard.press("Control+Alt+KeyM");
  await expect(host(page)).toHaveAttribute("data-renderer", "dom", { timeout: 10_000 });
  await expect(host(page).locator(".xterm-screen canvas")).toHaveCount(0);
  // Nothing is drawn for what comes meanwhile.
  expect(await redrawn(lab, page)).toBe(0);
  await print(lab, "asleep");
  await expect.poll(() => shown(page)).toContain("asleep-42");
  await page.getByRole("button", { name: "검색", exact: true }).click();
  await page.keyboard.type("main");
  await page.keyboard.press("Enter");
  await expect(host(page)).toHaveAttribute("data-renderer", "webgl");
  expect(await shown(page)).toContain("asleep-42");
});

test("a screen that nothing shows asks nothing on its timer", async ({ lab, signedIn: page }) => {
  await desktop(lab, page, "/machine");
  await expect(page.getByTestId("meter-cpu")).toBeVisible();
  let asked = 0;
  page.on("request", (request) => {
    if (new URL(request.url()).pathname === "/api/machine") asked++;
  });
  const during = async (ms: number) => {
    asked = 0;
    await page.waitForTimeout(ms);
    return asked;
  };
  expect(await during(3500)).toBeGreaterThanOrEqual(3);
  await cover(page);
  await expect(win(page, "서버")).toHaveAttribute("data-covered", "true");
  // The menu bar's own reading, every ten seconds, may be one of them.
  expect(await during(3500)).toBeLessThanOrEqual(1);
  asked = 0;
  await page.keyboard.press("Control+Alt+KeyW");
  await expect.poll(() => asked, { timeout: 900 }).toBeGreaterThanOrEqual(1);
});

const minimise = (page: Page) => page.keyboard.press("Control+Alt+KeyM");

/** A new desktop, which is then the one shown. */
async function otherDesktop(page: Page) {
  await page.getByRole("button", { name: "창", exact: true }).click();
  await page.getByRole("menuitem", { name: "새 데스크톱" }).click();
}

/** Brings the terminal's window forward, from wherever it is. */
async function back(page: Page) {
  await page.getByRole("button", { name: "검색", exact: true }).click();
  await page.keyboard.type("main");
  await page.keyboard.press("Enter");
}

const away: [string, (page: Page) => Promise<unknown>, number][] = [
  ["put away", minimise, 1],
  ["on another desktop", otherDesktop, 1],
  ["wholly under another", cover, 1],
  [
    "wholly under another while it has the keyboard",
    async (page) => {
      await host(page).click();
      await page.keyboard.press("Control+Alt+KeyN");
      await expect(page.getByTestId("window")).toHaveCount(2);
    },
    1,
  ],
  ["in front", async () => undefined, 0],
];
for (const [where, leave, told] of away) {
  test(`an agent that starts waiting in a window ${where} raises ${told ? "a" : "no"} notice`, async ({ lab, signedIn: page }) => {
    const transcript = lab.claude("main:0.0");
    append(transcript, say.user("시작"));
    await desktop(lab, page, "/s/main?view=term");
    await expect(host(page)).toBeVisible();
    await leave(page);
    await page.waitForTimeout(600);
    append(transcript, say.question("q1", "계속할까요?", ["예", "아니오"]));
    await expect(page).toHaveTitle("(1) labdeck");
    await expect(page.getByTestId("notice")).toHaveCount(told);
  });
}

/** The terminal's sockets opened from now on, and how many of them the server sent a screen. */
function sockets(page: Page) {
  const seen = { open: [] as Socket[], drawn: 0 };
  page.on("websocket", (socket) => {
    if (!socket.url().includes("/ws/term")) return;
    seen.open.push(socket);
    socket.once("framereceived", () => seen.drawn++);
  });
  return seen;
}

test("a terminal put away while the server restarts is connected again before it is seen", async ({ lab, signedIn: page }) => {
  const terms = sockets(page);
  await desktop(lab, page, "/s/main?view=term");
  await expect.poll(() => terms.drawn).toBe(1);
  await minimise(page);
  await expect(host(page)).toBeHidden();
  lab.stopServer();
  await page.waitForTimeout(500);
  await lab.start();
  await expect.poll(() => terms.drawn, { timeout: 10_000 }).toBeGreaterThanOrEqual(2);
  expect(terms.open.map((socket) => socket.url()).filter((url) => url.includes("NaN"))).toEqual([]);
});

const size = (lab: Lab) => lab.tmux("display-message", "-p", "-t", "main:0", "#{window_width}x#{window_height}");
const zoomed = (lab: Lab) => lab.tmux("display-message", "-p", "-t", "main:0", "#{window_zoomed_flag}");
const told = async (page: Page) => `${await page.getByTestId("terminal").getAttribute("data-cols")}x${await page.getByTestId("terminal").getAttribute("data-rows")}`;

test("a terminal shown again takes its size back from a device that changed it meanwhile", async ({ lab, signedIn: page }) => {
  const terms = sockets(page);
  await desktop(lab, page, "/s/main?view=term");
  await expect.poll(() => terms.drawn).toBe(1);
  const first = size(lab);
  // Sized once by the page itself after it connected.
  await page.keyboard.press("Control+Alt+KeyF");
  await expect.poll(() => size(lab)).not.toBe(first);
  const mine = size(lab);
  await minimise(page);
  await expect(host(page)).toBeHidden();
  await page.waitForTimeout(500);
  const url = new URL(terms.open[0].url());
  url.searchParams.set("cols", "60");
  url.searchParams.set("rows", "15");
  await page.evaluate((url) => void ((window as unknown as { other: WebSocket }).other = new WebSocket(url)), url.toString());
  await expect.poll(() => size(lab)).toBe("60x15");
  await expect.poll(() => told(page)).toBe("60x15");
  await back(page);
  await expect.poll(() => size(lab)).toBe(mine);
  await expect.poll(() => told(page)).toBe(mine);

  // A different space to fit on return must still produce a new grid.
  await minimise(page);
  await expect(host(page)).toBeHidden();
  const { width, height } = page.viewportSize()!;
  await page.setViewportSize({ width: width - 160, height });
  await back(page);
  await expect.poll(() => parseInt(size(lab), 10)).toBeLessThan(parseInt(mine, 10));
  expect(parseInt(size(lab), 10)).toBeGreaterThan(60);
  await expect.poll(() => told(page)).toBe(size(lab));
});

for (const [where, leave] of [["put away", minimise], ["on another desktop", otherDesktop]] as const) {
  test(`a terminal ${where} for a while lets a tmux client elsewhere have its size and panes back`, async ({ lab, signedIn: page }) => {
    const tmux = process.env.LABDECK_TMUX ?? join(homedir(), ".local/bin/tmux");
    const outer = `${lab.socket}-outer`;
    const elsewhere = (...args: string[]) => execFileSync(tmux, ["-L", outer, "-f", "/dev/null", ...args], { env: { ...process.env, TMUX: "" } });
    lab.tmux("split-window", "-d", "-t", "main:0", "/bin/sh");
    elsewhere("new-session", "-d", "-x", "70", "-y", "20", `env -u TMUX TERM=xterm-256color ${tmux} -L ${lab.socket} attach -t main`);
    try {
      await expect.poll(() => size(lab)).toBe("70x19");
      await page.addInitScript(() => localStorage.setItem("labdeck.terminal-away-ms", "1500"));
      const terms = sockets(page);
      await desktop(lab, page, "/s/main?view=term&pane=%250");
      await expect.poll(() => zoomed(lab)).toBe("1");
      await expect.poll(() => size(lab)).not.toBe("70x19");
      const mine = size(lab);
      await leave(page);
      await expect.poll(() => size(lab), { timeout: 8000 }).toBe("70x19");
      await expect.poll(() => zoomed(lab)).toBe("0");
      await print(lab, "meanwhile");
      const before = terms.open.length;
      await back(page);
      await host(page).click();
      await page.keyboard.type("echo typed-$((40+2))\n");
      await expect.poll(() => lab.screen("main:0.0")).toContain("typed-42");
      await expect.poll(() => shown(page)).toContain("meanwhile-42");
      await expect.poll(() => size(lab)).toBe(mine);
      await expect.poll(() => told(page)).toBe(mine);
      expect(terms.open.length).toBe(before + 1);
    } finally {
      elsewhere("kill-server");
    }
  });
}

for (const renderer of ["dom", "webgl"]) {
  test(`mission control shows what came to a covered terminal, ${renderer}`, async ({ lab, signedIn: page }) => {
    await desktop(lab, page, "/s/main?view=term", renderer);
    await expect(host(page)).toHaveAttribute("data-renderer", renderer);
    await cover(page);
    await expect(win(page, "main")).toHaveAttribute("data-covered", "true");
    if (renderer === "webgl") await expect(host(page)).toHaveAttribute("data-renderer", "dom", { timeout: 10_000 });
    await print(lab, "meanwhile");
    await expect.poll(() => shown(page)).toContain("meanwhile-42");
    await page.keyboard.press("Control+Alt+ArrowUp");
    await expect(page.locator(".space-win-snap-host").first()).toBeAttached();
    await expect(page.locator(".space-win-snap-host .xterm-rows")).toContainText("meanwhile-42");
  });
}

test("Escape typed in a terminal is not taken by a quick look in a window put away", async ({ lab, signedIn: page }) => {
  lab.inHome("note.txt", "a note");
  await desktop(lab, page, "/s/main?view=term");
  await expect(host(page)).toBeVisible();
  await page.getByRole("button", { name: "검색", exact: true }).click();
  await page.keyboard.type("파일");
  await page.keyboard.press("Enter");
  await page.getByTestId("file-row").filter({ hasText: "note.txt" }).click();
  await page.keyboard.press("Space");
  const look = page.getByRole("dialog", { name: /빠른 보기/ });
  await expect(look).toBeVisible();
  await minimise(page);
  await expect(look).toBeHidden();
  lab.tmux("send-keys", "-t", "main:0.0", "cat -v", "Enter");
  await host(page).click();
  // Escape is what stops an agent; it goes to the terminal, not to what is put away.
  await page.keyboard.press("Escape");
  await page.keyboard.type("x\n");
  await expect.poll(() => lab.screen("main:0.0")).toContain("^[x");
});

function talk(count: number, from = 0): string[] {
  return Array.from({ length: count }, (_, i) => [say.user(`질문 ${from + i}`), say.assistant(`답변 ${from + i} 입니다.\n\n둘째 문단입니다.`)]).flat();
}

const list = (page: Page) => page.getByTestId("conversation-list");
const fromBottom = (page: Page) => list(page).evaluate((el) => el.scrollHeight - el.scrollTop - el.clientHeight);
/** The first message of the reader's own that is in view, and where. */
const onTop = (page: Page) =>
  list(page).evaluate((el) => {
    const top = el.getBoundingClientRect().top;
    const row = [...el.querySelectorAll(".chat-row")]
      .map((row) => ({ text: row.textContent ?? "", at: Math.round(row.getBoundingClientRect().top - top) }))
      .filter((row) => row.at >= 0)
      .sort((one, other) => one.at - other.at)[0];
    return `${row?.text} at ${row?.at}`;
  });

test("a chat scrolled up is not pulled back to its end", async ({ lab, signedIn: page }) => {
  test.slow(); // WebKit without a GPU needs nearly the 30 seconds.
  append(lab.claude("main:0.0"), ...talk(40));
  await desktop(lab, page, "/s/main");
  await expect(page.getByText("답변 39 입니다.")).toBeVisible();
  await expect.poll(() => fromBottom(page)).toBeLessThan(4);
  // Rows not seen before come into view and are measured before the scroll is told of.
  for (let time = 0; time < 12; time++) {
    await list(page).evaluate((el) => (el.scrollTop = el.scrollHeight * (0.3 + Math.random() * 0.4)));
    await page.waitForTimeout(120);
    expect(await fromBottom(page), `time ${time}`).toBeGreaterThan(200);
    await list(page).evaluate((el) => (el.scrollTop = el.scrollHeight));
    await expect.poll(() => fromBottom(page)).toBeLessThan(4);
  }
});

for (const [where, leave] of [["put away", minimise], ["covered", cover]] as const) {
  for (const reading of ["further up", "at the end"]) {
    test(`a chat ${where} keeps its place for a reader ${reading}`, async ({ lab, signedIn: page }) => {
      const transcript = lab.claude("main:0.0");
      // More than one page of it, so there is older talk to fetch.
      append(transcript, ...talk(40));
      await desktop(lab, page, "/s/main");
      await expect(page.getByText("답변 39 입니다.")).toBeVisible();
      await expect.poll(() => fromBottom(page)).toBeLessThan(4);
      if (reading === "further up") {
        await list(page).evaluate((el) => (el.scrollTop = el.scrollHeight / 2));
        await page.waitForTimeout(500);
      }
      const was = await onTop(page);
      await leave(page);
      await page.waitForTimeout(500);
      let older = 0;
      page.on("request", (request) => void (request.url().includes("conversation?before=") && older++));
      // Leave more than a page of new messages between the reader and the latest reply.
      const gap = where === "put away" && reading === "further up";
      append(transcript, ...talk(gap ? 30 : 5, 40));
      await page.waitForTimeout(1500);
      // Nothing older is fetched for a list nobody sees.
      expect(older).toBe(0);
      if (where === "put away") await back(page);
      else await page.keyboard.press("Control+Alt+KeyW");
      if (reading === "at the end") {
        await expect(page.getByText("답변 44 입니다.")).toBeInViewport();
        await expect.poll(() => fromBottom(page)).toBeLessThan(4);
      } else {
        if (gap) await expect.poll(() => older).toBe(1);
        await page.waitForTimeout(500);
        expect(await onTop(page)).toBe(was);
        if (gap) {
          await page.getByRole("button", { name: "최신으로" }).click();
          await expect(page.getByText("답변 69 입니다.")).toBeInViewport();
        }
      }
    });
  }
}

test("a chat put away can still show the latest reply when the look back fails", async ({ lab, signedIn: page }) => {
  const transcript = lab.claude("main:0.0");
  append(transcript, ...talk(40));
  await desktop(lab, page, "/s/main");
  await expect(page.getByText("답변 39 입니다.")).toBeInViewport();
  await expect.poll(() => fromBottom(page)).toBeLessThan(4);
  await list(page).evaluate((el) => (el.scrollTop = el.scrollHeight / 2));
  await expect(page.getByRole("button", { name: "최신으로" })).toBeVisible();
  await minimise(page);
  await expect(list(page)).toBeHidden();
  let attempts = 0;
  await page.route((url) => url.pathname.endsWith("/conversation") && url.searchParams.has("before"), (route) => {
    attempts++;
    return route.fulfill({ status: 500, json: { message: "earlier page unavailable" } });
  });
  append(transcript, ...talk(30, 40));
  await back(page);
  await expect.poll(() => attempts).toBe(1);
  await expect(page.getByText("답변 69 입니다.")).toBeInViewport();
  await expect.poll(() => fromBottom(page)).toBeLessThan(4);
  await page.getByLabel("메시지", { exact: true }).fill("계속");
  await expect(page.getByRole("button", { name: "보내기", exact: true })).toBeEnabled();
  expect(attempts).toBe(1);
});

test("a followed file is not read while its window is covered, and is read at once when seen", async ({ lab, signedIn: page }) => {
  lab.inHome("run.log", "first line\n");
  await desktop(lab, page, `/files/view?path=${encodeURIComponent(`${lab.home}/run.log`)}`);
  await expect(page.getByTestId("file-text")).toContainText("first line");
  await expect(page.getByRole("button", { name: "따라가기" })).toHaveAttribute("aria-pressed", "true");
  let asked = 0;
  page.on("request", (request) => void (new URL(request.url()).pathname.endsWith("/lines") && asked++));
  await expect.poll(() => asked, { timeout: 10_000 }).toBeGreaterThanOrEqual(1);
  await cover(page);
  await expect(page.locator(".win").filter({ has: page.getByTestId("file-text") })).toHaveAttribute("data-covered", "true");
  await page.waitForTimeout(500);
  asked = 0;
  lab.inHome("run.log", "first line\nsecond line\n");
  await page.waitForTimeout(4500);
  expect(asked).toBe(0);
  await page.keyboard.press("Control+Alt+KeyW");
  await expect.poll(() => asked, { timeout: 900, intervals: [50] }).toBeGreaterThanOrEqual(1);
  await expect(page.getByTestId("file-text")).toContainText("second line");
});

test("a drag begun at the foot of the screen, where the Dock comes out, marks no words and leaves the keyboard where it is", async ({ lab, signedIn: page }) => {
  await desktop(lab, page, "/s/main?view=term");
  await host(page).click();
  const { width, height } = page.viewportSize()!;
  await page.mouse.move(width - 4, height - 2);
  await page.mouse.down();
  await page.mouse.move(width - 200, height - 160, { steps: 8 });
  await page.mouse.up();
  expect(await page.evaluate(() => String(getSelection()))).toBe("");
  await expect(page.locator(".term-capture")).toBeFocused();
});

test("a terminal has the size of its window also when that changed while the connection was being made", async ({ lab, signedIn: page }) => {
  let making = 0;
  await page.routeWebSocket(/\/ws\/term/, async (socket) => {
    making += 1;
    await new Promise((done) => setTimeout(done, 1500));
    socket.connectToServer();
  });
  await desktop(lab, page, "/s/main?view=term");
  await expect.poll(() => making).toBeGreaterThan(0);
  await page.setViewportSize({ width: 1000, height: 600 });
  await expect(page.getByTestId("terminal")).toHaveAttribute("data-cols", /\d+/);
  await page.waitForTimeout(1000);
  const [{ cols, rows }, screen] = await Promise.all([
    host(page).evaluate((element) => ({ cols: element.clientWidth, rows: element.clientHeight })),
    page.locator(".xterm-screen").evaluate((element) => ({ w: element.clientWidth, h: element.clientHeight })),
  ]);
  // The screen ends within a cell or so of its place, and does not go past it.
  expect(screen.w).toBeLessThanOrEqual(cols);
  expect(screen.h).toBeLessThanOrEqual(rows);
});

test("a terminal follows its window that was another size for a moment while the connection was made again", async ({ lab, signedIn: page }) => {
  const large = page.viewportSize()!;
  const small = { width: 1000, height: 600 };
  let open = () => {};
  const held = new Promise<void>((done) => (open = done));
  let making = 0;
  await page.routeWebSocket(/\/ws\/term/, async (socket) => {
    making += 1;
    if (making > 1) await held;
    socket.connectToServer();
  });
  await desktop(lab, page, "/s/main?view=term");
  await expect(page.getByTestId("terminal")).toHaveAttribute("data-cols", /\d+/);
  await page.waitForTimeout(500);
  lab.stopServer();
  await lab.start();
  await expect.poll(() => making, { timeout: 10_000 }).toBe(2);
  for (const size of [small, large]) {
    await page.setViewportSize(size);
    await page.waitForTimeout(500);
  }
  open();
  await page.waitForTimeout(500);
  const fits = async () => {
    const place = await host(page).evaluate((element) => ({ w: element.clientWidth, h: element.clientHeight }));
    const screen = await page.locator(".xterm-screen").evaluate((element) => ({ w: element.clientWidth, h: element.clientHeight }));
    return screen.w <= place.w && screen.h <= place.h && place.w - screen.w < 40 && place.h - screen.h < 40;
  };
  await expect.poll(fits).toBe(true);
  await page.setViewportSize(small);
  await expect.poll(fits).toBe(true);
});

test("the pages of a PDF give their pictures back while the whole page is hidden, and are there again where they were", async ({ lab, signedIn: page }) => {
  await page.addInitScript(() => localStorage.setItem("labdeck.rest-ms", "1000"));
  mkdirSync(join(lab.home, "papers"), { recursive: true });
  const path = join(lab.home, "papers", "long.pdf");
  writeFileSync(path, tinyPdf(12));
  await desktop(lab, page, `/papers/view?path=${encodeURIComponent(path)}`);
  const pages = page.locator(".pdf-pages");
  const pixels = () => pages.evaluate((all) => [...all.querySelectorAll("canvas")].reduce((sum, canvas) => sum + canvas.width * canvas.height, 0));
  const drawn = page.locator('[data-testid="page"] canvas[data-drawn]');
  const hide = (on: boolean) =>
    page.evaluate((on) => {
      Object.defineProperty(document, "hidden", { get: () => on, configurable: true });
      document.dispatchEvent(new Event("visibilitychange"));
    }, on);
  await expect(drawn.first()).toBeAttached();
  await pages.evaluate((all) => (all.scrollTop = 1500));
  await page.waitForTimeout(500);
  const at = await pages.evaluate((all) => all.scrollTop);
  expect(await pixels()).toBeGreaterThan(500_000);
  // Hidden for a moment only, they stay.
  await hide(true);
  await hide(false);
  await page.waitForTimeout(1300);
  expect(await pixels()).toBeGreaterThan(500_000);
  await hide(true);
  await expect.poll(pixels).toBe(0);
  await hide(false);
  await expect(drawn.first()).toBeAttached();
  expect(await pages.evaluate((all) => all.scrollTop)).toBe(at);
});
