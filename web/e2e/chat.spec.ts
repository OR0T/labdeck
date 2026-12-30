import { copyFileSync, mkdirSync, symlinkSync, unlinkSync, utimesSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { Page, Route } from "@playwright/test";
import { age, append, expect, say, test, type Lab } from "./fixtures";

const list = (page: Page) => page.getByTestId("conversation-list");
const box = (page: Page) => page.getByLabel("메시지");
const send = (page: Page) => page.getByRole("button", { name: "보내기" });
const sending = (page: Page) => page.locator(".item-user.sending");
const bubbles = (page: Page) => page.locator(".item-user");
const sign = (page: Page) => page.getByRole("status").filter({ hasText: "Claude가 작업 중" });
const fromBottom = (page: Page) => list(page).evaluate((el) => el.scrollHeight - el.scrollTop - el.clientHeight);

/** A talk whose turn is over, in a pane that takes what is pasted into it. */
function idle(lab: Lab, turns = 1): string {
  const transcript = lab.claude("main:0.0", { status: "idle" });
  for (let i = 0; i < turns; i++) append(transcript, say.user(`질문 ${i}`), say.assistant(`답변 ${i} 입니다.\n\n둘째 문단입니다.`));
  age(transcript, 60);
  lab.tmux("send-keys", "-t", "main:0.0", "cat", "Enter");
  return transcript;
}

async function open(lab: Lab, page: Page) {
  await page.goto(`${lab.url}/s/main`);
  await expect(page.getByText("답변 0 입니다.").or(page.getByText(/^답변 \d+ 입니다\./).first()).first()).toBeVisible();
}

async function say_(page: Page, text: string) {
  await box(page).fill(text);
  await send(page).click();
}

/** Holds each message back until the test lets it go or refuses it. */
async function hold(page: Page): Promise<Route[]> {
  const held: Route[] = [];
  await page.route("**/message", (route) => void held.push(route));
  return held;
}

const refuse = (route: Route) =>
  route.fulfill({ status: 409, json: { error: "needs_terminal", message: "Claude가 선택을 기다리고 있습니다. 터미널에서 답해 주세요." } });

test("what is sent is at the end of the talk at once, and the transcript's own takes its place", async ({ lab, signedIn: page }) => {
  const transcript = idle(lab, 30);
  await open(lab, page);
  const held = await hold(page);
  await list(page).evaluate((el) => (el.scrollTop -= 900));
  await expect(page.getByRole("button", { name: "최신으로" })).toBeVisible();
  await say_(page, "첫 줄\n둘째 줄  ");
  await expect(sending(page)).toContainText("둘째 줄");
  await expect(sending(page)).toContainText("보내는 중");
  await expect(box(page)).toHaveValue("");
  await expect.poll(() => fromBottom(page)).toBeLessThan(4);
  await expect.poll(() => held.length).toBe(1);
  await held[0].continue();
  await expect.poll(() => lab.screen("main:0.0")).toContain("둘째 줄");
  const row = page.getByTestId("item").last();
  const before = await row.boundingBox();
  const element = await row.elementHandle();
  append(transcript, say.user("첫 줄\n둘째 줄"));
  await expect(sending(page)).toHaveCount(0);
  await expect(bubbles(page).filter({ hasText: "둘째 줄" })).toHaveCount(1);
  // The same row, as tall as it was: nothing jumps.
  expect(await element!.evaluate((el) => el.isConnected)).toBe(true);
  expect((await row.boundingBox())!.height).toBe(before!.height);
  await expect.poll(() => fromBottom(page)).toBeLessThan(4);
});

test("two equal messages are two, sent in order, and a queued one keeps its mark until written", async ({ lab, signedIn: page }) => {
  const transcript = idle(lab);
  await open(lab, page);
  await say_(page, "계속");
  await say_(page, "계속");
  await say_(page, "마지막");
  await expect(sending(page)).toHaveCount(3);
  await expect.poll(() => lab.screen("main:0.0").split("\n").filter((l) => l === "계속").length).toBeGreaterThanOrEqual(2);
  await expect.poll(() => lab.screen("main:0.0")).toContain("마지막");
  expect(lab.screen("main:0.0").indexOf("마지막")).toBeGreaterThan(lab.screen("main:0.0").lastIndexOf("계속"));
  append(transcript, say.user("계속"));
  await expect(sending(page)).toHaveCount(2);
  await expect(bubbles(page).filter({ hasText: "계속" })).toHaveCount(2);
  // What was sent while Claude worked is kept as an attachment of the turn it joined.
  append(
    transcript,
    JSON.stringify({ type: "attachment", uuid: "q1", timestamp: new Date().toISOString(), attachment: { type: "queued_command", commandMode: "prompt", prompt: "계속", origin: { kind: "human" } } }),
    say.user('\n\n<pasted_content id="ab12">\n마지막\n</pasted_content id="ab12">\n'),
  );
  await expect(sending(page)).toHaveCount(0);
  await expect(bubbles(page).filter({ hasText: "계속" })).toHaveCount(2);
  await expect(bubbles(page).filter({ hasText: "마지막" })).toHaveText("마지막");
});

test("a refused message leaves the list and goes back in front of what was typed since", async ({ lab, signedIn: page }) => {
  idle(lab);
  await open(lab, page);
  const held = await hold(page);
  await say_(page, "첫째");
  await say_(page, "둘째");
  await box(page).fill("쓰는 중");
  await expect.poll(() => held.length).toBe(1);
  await refuse(held[0]);
  await expect(box(page)).toHaveValue("첫째\n둘째\n쓰는 중");
  await expect(page.getByRole("alert")).toContainText("선택을 기다리고");
  await expect(sending(page)).toHaveCount(0);
  await expect(sign(page)).toHaveCount(0);
});

test("a message on its way is kept through a reload", async ({ lab, signedIn: page }) => {
  const transcript = idle(lab);
  await open(lab, page);
  await hold(page);
  await say_(page, "가는 중인 글");
  await expect(sending(page)).toContainText("가는 중인 글");
  await page.reload();
  await expect(sending(page)).toContainText("가는 중인 글");
  append(transcript, say.user("가는 중인 글"));
  await expect(sending(page)).toHaveCount(0);
  await expect(bubbles(page).filter({ hasText: "가는 중인 글" })).toHaveCount(1);
});

test("a new tab cannot recover a POST that its opener is still sending", async ({ lab, signedIn: page }) => {
  idle(lab);
  await open(lab, page);
  const held = await hold(page);
  await say_(page, "첫 탭에서 보내는 글");
  await expect.poll(() => held.length).toBe(1);
  const opened = page.waitForEvent("popup");
  await page.evaluate(() => { window.open(location.href, "_blank"); });
  const second = await opened;
  await expect(second.getByText("답변 0 입니다.")).toBeVisible();
  await expect(sending(second)).toHaveCount(0);
  await expect(box(second)).toHaveValue("");
  await second.close();
  await expect(sending(page)).toHaveText("첫 탭에서 보내는 글 보내는 중");
  await refuse(held[0]);
  await expect(box(page)).toHaveValue("첫 탭에서 보내는 글");
  expect(held).toHaveLength(1);
});

test("what writes nothing does not stay for ever", async ({ lab, signedIn: page }) => {
  await page.clock.install();
  idle(lab);
  await open(lab, page);
  await say_(page, "/status");
  await expect.poll(() => lab.screen("main:0.0")).toContain("/status");
  await expect(sending(page)).toHaveCount(1);
  await expect(sign(page)).toHaveCount(0);
  await page.clock.fastForward(20_000);
  await expect(sending(page)).toHaveCount(1);
  // A jump of the clock may drop the live connection, and the wait starts over once it is back.
  await expect(async () => {
    await page.clock.fastForward(31_000);
    await expect(sending(page)).toHaveCount(0, { timeout: 1000 });
  }).toPass();
  await expect(box(page)).toHaveValue("");
});

test("the sign shows from the send, and does not stay when nothing starts", async ({ lab, signedIn: page }) => {
  await page.clock.install();
  idle(lab);
  await open(lab, page);
  await expect(sign(page)).toHaveCount(0);
  await say_(page, "시작해 줘");
  await expect(sign(page)).toBeVisible();
  await page.clock.fastForward(16_000);
  await expect(sign(page)).toHaveCount(0);
});

test("the sign shows while Claude works, leaves a reader where they are, and can be still", async ({ lab, signedIn: page }) => {
  const transcript = idle(lab, 30);
  await open(lab, page);
  await list(page).evaluate((el) => (el.scrollTop -= 900));
  await expect(page.getByRole("button", { name: "최신으로" })).toBeVisible();
  // Measuring newly mounted rows above the reader can adjust scrollTop without
  // moving the text. Let that layout settle before starting the next turn.
  await list(page).evaluate(async (el) => {
    await document.fonts.ready;
    let still = 0;
    while (still < 2) {
      const { scrollHeight, scrollTop } = el;
      await new Promise(requestAnimationFrame);
      still = el.scrollHeight === scrollHeight && el.scrollTop === scrollTop ? still + 1 : 0;
    }
  });
  const position = () => list(page).evaluate((el) => {
    const top = el.getBoundingClientRect().top;
    const first = Array.from(el.querySelectorAll('[data-testid="item"]')).find((row) => row.getBoundingClientRect().bottom > top);
    if (!first) throw new Error("No message in view");
    return { scroll: el.scrollTop, text: first.textContent, y: first.getBoundingClientRect().top };
  });
  const at = await position();
  lab.claude("main:0.0", { status: "busy" });
  append(transcript, say.user("다음 일"));
  await expect(sign(page)).toHaveCount(1, { timeout: 15_000 });
  const after = await position();
  expect(after.text).toBe(at.text);
  expect(Math.abs(after.y - at.y)).toBeLessThan(2);
  expect(Math.abs(after.scroll - at.scroll)).toBeLessThan(2);
  await page.getByRole("button", { name: "최신으로" }).click();
  await expect.poll(() => fromBottom(page)).toBeLessThan(4);
  const dot = sign(page).locator("i").first();
  expect(await dot.evaluate((el) => getComputedStyle(el).animationName)).toBe("chat-working");
  await page.emulateMedia({ reducedMotion: "reduce" });
  expect(await dot.evaluate((el) => getComputedStyle(el).animationName)).toBe("none");
});

test("commands left running after an answer are told in words, without the sign", async ({ lab, signedIn: page }) => {
  idle(lab, 30);
  await open(lab, page);
  lab.shells(4242, ["make -j8", 'sh "/home/me/.claude/plugins/cache/tool/monitors/review.sh"']);
  lab.claude("main:0.0", { status: "shell" });
  await expect(page.getByText("백그라운드 작업 1개 실행 중")).toBeVisible({ timeout: 15_000 });
  await expect.poll(() => fromBottom(page)).toBeLessThan(4);
  await expect(sign(page)).toHaveCount(0);
  await expect(page.getByRole("button", { name: "중단" })).toHaveCount(0);
  lab.shells(4242, []);
  lab.claude("main:0.0", { status: "idle" });
  await expect(page.getByText("백그라운드 작업")).toHaveCount(0, { timeout: 15_000 });
});

for (const taken of [true, false]) {
  test(`a message written far back while the page was away is found, ${taken ? "taken by the server" : "its request unanswered"}`, async ({ lab, signedIn: page }) => {
    const transcript = idle(lab, 30);
    await open(lab, page);
    if (!taken) await hold(page);
    await say_(page, "자리를 비운 사이의 글");
    if (taken) await expect.poll(() => lab.screen("main:0.0")).toContain("자리를 비운 사이의 글");
    await page.goto("about:blank");
    append(transcript, say.user("자리를 비운 사이의 글"));
    for (let i = 100; i < 160; i++) append(transcript, say.user(`질문 ${i}`), say.assistant(`답변 ${i} 입니다.`));
    await page.goto(`${lab.url}/s/main`);
    await expect(page.getByText("답변 159 입니다.")).toBeVisible();
    await expect(sending(page)).toHaveCount(0);
    await expect(box(page)).toHaveValue("");
    await expect.poll(() => fromBottom(page)).toBeLessThan(4);
  });
}

test("a jump to the end still holds when an earlier page arrives", async ({ lab, signedIn: page }) => {
  idle(lab, 80);
  await open(lab, page);
  const last = page.getByText("답변 79 입니다.");
  await expect(last).toBeInViewport();

  const held: Route[] = [];
  await page.route("**/conversation?before=*", (route) => void held.push(route), { times: 1 });
  const size = await list(page).evaluate((el) => {
    el.scrollTop = 0;
    return el.scrollHeight;
  });
  await expect.poll(() => held.length).toBe(1);
  const jump = page.getByRole("button", { name: "최신으로" });
  await jump.click();
  await held[0].continue();

  // Wait for the page of 50 rows to land before checking where we ended up.
  await expect.poll(() => list(page).evaluate((el) => el.scrollHeight)).toBeGreaterThan(size + 1000);
  await expect(last).toBeInViewport();
  await expect.poll(() => fromBottom(page)).toBeLessThan(4);
  await expect(jump).toBeHidden();
});

/** What can be scrolled around the list: the page, or anything between it and the list. */
const scrollsAround = (page: Page) =>
  list(page).evaluate((el) => {
    const around: string[] = [];
    for (let up = el.parentElement; up; up = up.parentElement) {
      const over = up.scrollHeight - up.clientHeight;
      if (over > 1 && (up === document.documentElement || getComputedStyle(up).overflowY !== "visible")) around.push(`${up.className || up.tagName}: ${over}`);
    }
    return around;
  });

test("only the talk scrolls while Claude works, not the box under it", async ({ lab, signedIn: page }) => {
  const transcript = idle(lab, 30);
  await open(lab, page);
  lab.claude("main:0.0", { status: "busy" });
  append(transcript, say.user("다음 일"));
  await expect(sign(page)).toHaveCount(1, { timeout: 15_000 });
  await list(page).evaluate((el) => (el.scrollTop -= 900));
  await expect(page.getByRole("button", { name: "최신으로" })).toBeVisible();
  expect(await scrollsAround(page)).toEqual([]);
});

/** Whether the page lets a finger that goes up from `target` move something. */
const moves = (page: Page, target: string) =>
  page.locator(target).first().evaluate((el) => {
    const send = (type: string, clientY: number) => {
      const touch = new Touch({ identifier: 1, target: el, clientX: 100, clientY });
      return el.dispatchEvent(new TouchEvent(type, { touches: [touch], bubbles: true, cancelable: true }));
    };
    send("touchstart", 100);
    return send("touchmove", 60);
  });

test("with the keyboard up a finger on the box or the head does not slide the page", async ({ lab, signedIn: page, browserName }) => {
  test.skip(browserName === "webkit", "Playwright's WebKit makes no touches");
  idle(lab, 30);
  await open(lab, page);
  expect(await moves(page, ".composer-bar")).toBe(true);
  // iOS keeps the page its full height under the keyboard, and only the visible part gets shorter.
  const keyboard = (height: number, scale = 1) =>
    page.evaluate(
      ([height, scale]) => {
        Object.defineProperty(window.visualViewport!, "height", { configurable: true, value: height });
        Object.defineProperty(window.visualViewport!, "scale", { configurable: true, value: scale });
        window.visualViewport!.dispatchEvent(new Event("resize"));
      },
      [height, scale],
    );
  await keyboard(450);
  expect(await moves(page, ".composer-bar")).toBe(false);
  expect(await moves(page, ".composer textarea")).toBe(false);
  expect(await moves(page, "h1, [role=tablist]")).toBe(false);
  expect(await moves(page, ".chat-row")).toBe(true);
  await box(page).fill("줄\n".repeat(40));
  expect(await moves(page, ".composer textarea")).toBe(true);
  // A page enlarged with two fingers still has to be moved about.
  await keyboard(450, 1.5);
  expect(await moves(page, ".composer-bar")).toBe(true);
});

/** A small picture in the account's files, and Claude's handing it over in the talk. */
function handOver(lab: Lab): string {
  const path = join(lab.home, "그림 하나.png");
  writeFileSync(path, Buffer.from("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGP4z8DwHwAFAAH/q842iQAAAABJRU5ErkJggg==", "base64"));
  append(idle(lab), say.tool("toolu_handed", "SendUserFile", { files: [path], caption: "그림을 드립니다" }), say.result("toolu_handed", "1 file delivered to user."));
  return path;
}

test("a file handed over is shown in the talk, downloaded, and looked at over it", async ({ lab, signedIn: page, browserName }) => {
  handOver(lab);
  await open(lab, page);
  await expect(page.getByText("그림을 드립니다")).toBeVisible();
  await expect.poll(() => page.locator(".handed-picture img").evaluate((img: HTMLImageElement) => img.naturalWidth)).toBe(1);
  // The WebKit made for tests shows what Safari saves.
  if (browserName !== "webkit") {
    const coming = page.waitForEvent("download");
    await page.getByRole("button", { name: "내려받기" }).click();
    expect((await coming).suggestedFilename().normalize("NFC")).toBe("그림 하나.png");
  }
  const at = page.url();
  await page.getByRole("button", { name: "그림 하나.png" }).click();
  const look = page.getByRole("dialog", { name: /그림 하나\.png/ });
  await expect(look.locator("img")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(look).toHaveCount(0);
  expect(page.url()).toBe(at);
  await expect(page.getByText("그림을 드립니다")).toBeVisible();
});

test("the line of a file handed over shows the file over the terminal, which goes on", async ({ lab, signedIn: page }) => {
  const path = handOver(lab);
  lab.tmux("send-keys", "-t", "main:0.0", "C-c", "");
  // A short name for the line to fit a phone's width.
  const short = `/tmp/${process.pid}.png`;
  symlinkSync(path, short);
  try {
    lab.tmux("send-keys", "-t", "main:0.0", `clear; printf '› [image] ${short} (1.6MB)\\n'`, "Enter");
    await page.goto(`${lab.url}/s/main?view=term`);
    const host = page.locator(".term-host[data-renderer]");
    await expect(host).toBeVisible();
    const rows = () => host.evaluate((element) => (element as HTMLElement & { labdeckView(): { rows: string[] } }).labdeckView().rows);
    await expect.poll(async () => (await rows()).some((row) => row.startsWith("› [image]"))).toBe(true);
    const at = (await rows()).findIndex((row) => row.startsWith("› [image]"));
    const screen = (await host.locator(".xterm-screen").boundingBox())!;
    const cols = Number(await page.locator("[data-cols]").first().getAttribute("data-cols"));
    const [x, y] = [screen.x + (screen.width * 14.5) / cols, screen.y + (screen.height * (at + 0.5)) / (await rows()).length];
    await page.mouse.move(x, y - 40);
    await page.mouse.move(x, y);
    const url = page.url();
    await page.mouse.click(x, y);
    const look = page.getByRole("dialog", { name: new RegExp(`${process.pid}\\.png`) });
    await expect(look.locator("img")).toBeVisible();
    await expect(look.getByRole("button", { name: "내려받기" })).toBeVisible();
    // What is typed meanwhile is not for the terminal behind it.
    await page.keyboard.type("behind");
    await look.getByRole("button", { name: "빠른 보기 닫기" }).click();
    await expect(look).toHaveCount(0);
    expect(page.url()).toBe(url);
    await expect(host).toBeVisible();
    if (await page.evaluate(() => matchMedia("(pointer: fine)").matches)) {
      await page.keyboard.type("echo again");
      await expect.poll(() => lab.screen("main:0.0")).toContain("echo again");
    }
    expect(lab.screen("main:0.0")).not.toContain("behind");
  } finally {
    unlinkSync(short);
  }
});

/** Where the letter `column` of the terminal's row that starts so stands on the page. */
async function letterAt(page: Page, start: string, column: number) {
  const host = page.locator(".term-host[data-renderer]");
  const rows = () => host.evaluate((element) => (element as HTMLElement & { labdeckView(): { rows: string[] } }).labdeckView().rows);
  await expect.poll(async () => (await rows()).some((row) => row.startsWith(start))).toBe(true);
  const screen = (await host.locator(".xterm-screen").boundingBox())!;
  const cols = Number(await page.locator("[data-cols]").first().getAttribute("data-cols"));
  const all = await rows();
  return { x: screen.x + (screen.width * (column + 0.5)) / cols, y: screen.y + (screen.height * (all.findIndex((row) => row.startsWith(start)) + 0.5)) / all.length };
}

test("a file named in the terminal is looked at over it, by a click or a tap, and other words are not links", async ({ lab, signedIn: page, isMobile, hasTouch }) => {
  lab.tmux("send-keys", "-t", "main:0.0", "C-c", "");
  const folder = lab.tmux("display-message", "-p", "-t", "main:0.0", "#{pane_current_path}").trim();
  const name = `named-${process.pid}.txt`;
  writeFileSync(join(folder, name), "what the file says");
  try {
    lab.tmux("send-keys", "-t", "main:0.0", `clear; echo; printf 'at none.txt ./${name}:3:1\\n'`, "Enter");
    await page.goto(`${lab.url}/s/main?view=term`);
    const press = async (column: number) => {
      const { x, y } = await letterAt(page, "at none.txt", column);
      if (isMobile || hasTouch) return page.touchscreen.tap(x, y);
      await page.mouse.move(x, y + 60);
      await page.mouse.move(x, y);
      await page.waitForTimeout(300);
      await expect(page.locator(".term-host .xterm-cursor-pointer")).toHaveCount(column > 11 ? 1 : 0);
      await page.mouse.click(x, y);
    };
    const look = page.getByRole("dialog", { name: new RegExp(name) });
    await press(5);
    await page.waitForTimeout(500);
    await expect(page.getByRole("dialog")).toHaveCount(0);
    await press(16);
    await expect(look).toContainText("what the file says");
    await page.keyboard.press("Escape");
    await expect(look).toHaveCount(0);
    expect(page.url()).toContain("/s/main");
  } finally {
    unlinkSync(join(folder, name));
  }
});

test("a picture handed over comes up small in the terminal, once, and the keyboard stays there", async ({ lab, signedIn: page }) => {
  const path = handOver(lab);
  lab.tmux("send-keys", "-t", "main:0.0", "C-c", "");
  const short = `/tmp/${process.pid}-a.png`;
  symlinkSync(path, short);
  const say = (after = "") => lab.tmux("send-keys", "-t", "main:0.0", `clear; printf '› [image] ${short} (1.6MB)\\n'${after}`, "Enter");
  try {
    await page.goto(`${lab.url}/s/main?view=term`);
    await expect(page.locator(".term-host[data-renderer]")).toBeVisible();
    // What was on the screen when it was opened is not news.
    await page.waitForTimeout(2000);
    const card = page.locator(".term-arrived");
    say();
    await expect(card.locator("img")).toBeVisible();
    await card.getByRole("button", { name: "받은 그림 닫기" }).click();
    await expect(card).toHaveCount(0);
    lab.tmux("send-keys", "-t", "main:0.0", "clear", "Enter");
    await page.waitForTimeout(800);
    say("; echo drawn again");
    await expect.poll(() => lab.screen("main:0.0")).toContain("drawn again");
    await page.waitForTimeout(1000);
    await expect(card).toHaveCount(0);
    // Another picture under the same name is news.
    utimesSync(path, new Date(), new Date(Date.now() + 5000));
    lab.tmux("send-keys", "-t", "main:0.0", "clear", "Enter");
    await page.waitForTimeout(800);
    say();
    await card.getByRole("button", { name: /크게 보기/ }).click();
    const look = page.getByRole("dialog", { name: new RegExp(`${process.pid}-a\\.png`) });
    await expect(look.locator("img")).toBeVisible();
    await expect(card).toHaveCount(0);
    await page.keyboard.press("Escape");
    await expect(look).toHaveCount(0);
  } finally {
    unlinkSync(short);
  }
});

test("a picture handed over is known also when its long name is broken over rows", async ({ lab, signedIn: page }) => {
  const folder = join(lab.home, "a folder with a name long enough to be broken", "on a telephone and on anything else that is narrow");
  mkdirSync(folder, { recursive: true });
  const path = join(folder, `plot-${process.pid}.png`);
  copyFileSync(handOver(lab), path);
  lab.tmux("send-keys", "-t", "main:0.0", "C-c", "");
  const line = join(lab.dir, "line.txt");
  // As the program breaks it itself, and with the rest of its rows set in.
  writeFileSync(line, `  › [image] ${path} (1.6MB)`.replace(/(.{38})(?=.)/g, "$1\n     ") + "\n");
  await page.goto(`${lab.url}/s/main?view=term`);
  const host = page.locator(".term-host[data-renderer]");
  await expect(host).toBeVisible();
  await page.waitForTimeout(2000);
  lab.tmux("send-keys", "-t", "main:0.0", `clear; cat ${line}`, "Enter");
  const card = page.locator(".term-arrived");
  await expect(card.locator("img")).toBeVisible();
  await card.getByRole("button", { name: /크게 보기/ }).click();
  await expect(page.getByRole("dialog", { name: new RegExp(`plot-${process.pid}`) }).locator("img")).toBeVisible();
});

test("a file named in an answer is looked at over the talk", async ({ lab, signedIn: page }) => {
  const folder = lab.tmux("display-message", "-p", "-t", "main:0.0", "#{pane_current_path}").trim();
  const name = `said-${process.pid}.txt`;
  writeFileSync(join(folder, name), "what the file says");
  try {
    append(idle(lab), say.assistant(`고친 파일은 \`${name}:3\` 이고 \`none.txt\` 는 없습니다.`));
    await open(lab, page);
    const at = page.url();
    await page.getByRole("button", { name: `${name}:3` }).click();
    const look = page.getByRole("dialog", { name: new RegExp(name) });
    await expect(look).toContainText("what the file says");
    await page.keyboard.press("Escape");
    await expect(look).toHaveCount(0);
    await expect(page.getByRole("button", { name: "none.txt" })).toHaveCount(0);
    expect(page.url()).toBe(at);
  } finally {
    unlinkSync(join(folder, name));
  }
});
