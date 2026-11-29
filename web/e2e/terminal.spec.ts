import type { Locator, Page } from "@playwright/test";
import { expect, test, type Lab } from "./fixtures";

const screen = (page: Page) => page.locator(".xterm-rows");
const terminal = (page: Page) => page.getByTestId("terminal");
const line = (page: Page) => page.getByLabel("명령 입력");

async function open(lab: Lab, page: Page) {
  await page.goto(`${lab.url}/s/main`);
  await expect(terminal(page)).toHaveAttribute("data-cols", /\d+/);
}

async function run(page: Page, command: string) {
  await line(page).fill(command);
  await line(page).press("Enter");
}

async function longPress(page: Page, target: Locator) {
  const box = (await target.boundingBox())!;
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  await page.mouse.down();
  await page.waitForTimeout(700);
  await page.mouse.up();
}

test("shows what is already on the screen", async ({ lab, signedIn: page }) => {
  lab.tmux("send-keys", "-t", "main:0.0", "echo MARK-$((40+2))", "Enter");
  await open(lab, page);
  await expect(screen(page)).toContainText("MARK-42");
});

test("typing in the input line runs a command", async ({ lab, signedIn: page }) => {
  await open(lab, page);
  await run(page, "echo ok-한글-$((1+1))");
  await expect(screen(page)).toContainText("ok-한글-2");
  await expect(line(page)).toHaveValue("");
  expect(lab.screen("main:0.0")).toContain("ok-한글-2");
});

test("Enter during Hangul composition sends once the syllable is finished", async ({ lab, signedIn: page }) => {
  await open(lab, page);
  await line(page).dispatchEvent("compositionstart");
  await line(page).fill("echo 조합-$((2+3))중");
  await line(page).dispatchEvent("keydown", { key: "Enter", isComposing: true, keyCode: 229 });
  await page.waitForTimeout(300);
  await expect(line(page)).toHaveValue("echo 조합-$((2+3))중");
  expect(lab.screen("main:0.0")).not.toContain("조합-5중");
  await line(page).dispatchEvent("compositionend");
  await expect(screen(page)).toContainText("조합-5중");
  await expect(line(page)).toHaveValue("");
});

test("Enter that a browser reports as an input-method key still sends", async ({ lab, signedIn: page }) => {
  await open(lab, page);
  await line(page).fill("echo 끝-$((4+4))");
  // Safari finishes the syllable first and then reports Enter with the input method's key code.
  await line(page).dispatchEvent("keydown", { key: "Enter", isComposing: false, keyCode: 229 });
  await expect(screen(page)).toContainText("끝-8");
});

test("one-key mode keeps an unfinished Hangul syllable where the keyboard reports no composition", async ({ lab, signedIn: page }) => {
  await open(lab, page);
  await run(page, "cat");
  await page.getByRole("button", { name: "바로 보내기" }).click();
  // The iOS Korean keyboard rewrites the text in place and never says it is composing.
  for (const text of ["ㅎ", "하", "한", "한ㄱ"]) await line(page).fill(text);
  await expect(line(page)).toHaveValue("ㄱ");
  await expect(screen(page)).toContainText("한");
  await expect(screen(page)).not.toContainText("ㅎ");
  for (const text of ["그", "글", "글 "]) await line(page).fill(text);
  await expect(line(page)).toHaveValue("");
  await expect(screen(page)).toContainText("한글");
});

test("the Ctrl toggle sends a control character", async ({ lab, signedIn: page }) => {
  await open(lab, page);
  await run(page, "sleep 100");
  const ctrl = page.getByRole("button", { name: "Ctrl" });
  await ctrl.click();
  await expect(ctrl).toHaveAttribute("aria-pressed", "true");
  await line(page).press("c");
  await expect(ctrl).toHaveAttribute("aria-pressed", "false");
  await expect(line(page)).toHaveValue("");
  await run(page, "echo back-$((3+4))");
  await expect(screen(page)).toContainText("back-7");
});

test("arrow and escape buttons send their keys", async ({ lab, signedIn: page }) => {
  await open(lab, page);
  // cat leaves the terminal echoing control characters as ^[ sequences.
  await run(page, "cat");
  for (const name of ["위", "아래", "오른쪽", "왼쪽"]) await page.getByRole("button", { name, exact: true }).click();
  await expect(screen(page)).toContainText("^[[A^[[B^[[C^[[D");
  await page.getByRole("button", { name: "Esc" }).click();
  await page.getByRole("button", { name: "위", exact: true }).click();
  await expect(screen(page)).toContainText("^[[D^[^[[A");
  await page.getByRole("button", { name: "Tab" }).click();
  await run(page, "x");
  await expect.poll(() => lab.screen("main:0.0")).toMatch(/\^\[\[A\s+x/);
});

test("a saved command runs on tap and is removed after a long press", async ({ lab, signedIn: page }) => {
  await open(lab, page);
  await line(page).fill("echo saved-$((5+5))");
  await page.getByRole("button", { name: "명령 저장" }).click();
  const dialog = page.getByRole("dialog");
  await expect(dialog.getByLabel("명령", { exact: true })).toHaveValue("echo saved-$((5+5))");
  await dialog.getByRole("button", { name: "저장" }).click();
  const chip = page.getByRole("button", { name: "echo saved-$((5+5))" });
  await chip.click();
  await expect(screen(page)).toContainText("saved-10");

  await longPress(page, chip);
  await page.getByRole("button", { name: "지우기" }).click();
  await expect(chip).toHaveCount(0);
  await page.reload();
  await expect(terminal(page)).toHaveAttribute("data-cols", /\d+/);
  await expect(chip).toHaveCount(0);
});

test("fit mode makes the tmux window as wide as the screen", async ({ lab, signedIn: page }) => {
  await open(lab, page);
  await expect(terminal(page)).toHaveAttribute("data-mode", "fit");
  await expect
    .poll(async () => {
      const cols = await terminal(page).getAttribute("data-cols");
      return cols === lab.tmux("display-message", "-p", "-t", "main:0", "#{window_width}") && cols !== "100";
    })
    .toBe(true);
  const box = (await page.locator(".xterm-screen").boundingBox())!;
  const outer = (await terminal(page).boundingBox())!;
  expect(box.width).toBeLessThanOrEqual(outer.width);
  expect(outer.width - box.width).toBeLessThan(24);
});

test("native mode keeps the size and scrolls sideways", async ({ lab, signedIn: page }) => {
  lab.tmux("resize-window", "-t", "main:0", "-x", "200", "-y", "30");
  await open(lab, page);
  await page.getByRole("button", { name: "원본 크기" }).click();
  await expect(terminal(page)).toHaveAttribute("data-mode", "native");
  await expect(terminal(page)).toHaveAttribute("data-cols", "200");
  expect(lab.tmux("display-message", "-p", "-t", "main:0", "#{window_width}")).toBe("200");
  const scroller = page.getByTestId("terminal-scroll");
  expect(await scroller.evaluate((el) => el.scrollWidth > el.clientWidth)).toBe(true);
  await run(page, "echo native-$((6+6))");
  await expect(screen(page)).toContainText("native-12");
  expect(lab.tmux("display-message", "-p", "-t", "main:0", "#{window_width}")).toBe("200");
});

test("reconnects and redraws after the connection drops", async ({ lab, signedIn: page }) => {
  await open(lab, page);
  await run(page, "echo before-$((7+1))");
  await expect(screen(page)).toContainText("before-8");
  lab.stopServer();
  lab.tmux("send-keys", "-t", "main:0.0", "echo while-away-$((8+1))", "Enter");
  await lab.start();
  await expect(screen(page)).toContainText("while-away-9", { timeout: 4000 });
  await run(page, "echo after-$((9+1))");
  await expect(screen(page)).toContainText("after-10");
});

test("the font size setting applies", async ({ lab, signedIn: page }) => {
  await open(lab, page);
  await expect(screen(page)).toHaveCSS("font-size", "14px");
  const narrow = Number(await terminal(page).getAttribute("data-cols"));
  await page.goto(`${lab.url}/settings`);
  await page.getByRole("button", { name: "글자 크게" }).click();
  await page.getByRole("button", { name: "글자 크게" }).click();
  await open(lab, page);
  await expect(screen(page)).toHaveCSS("font-size", "16px");
  await expect.poll(async () => Number(await terminal(page).getAttribute("data-cols"))).toBeLessThan(narrow);
});

test("a pane that is closed says so", async ({ lab, signedIn: page }) => {
  lab.tmux("new-window", "-d", "-t", "main", "-n", "temp", "/bin/sh");
  await page.goto(`${lab.url}/s/main`);
  await page.getByRole("tab", { name: /temp/ }).click();
  await expect(terminal(page)).toHaveAttribute("data-cols", /\d+/);
  await run(page, "exit");
  // The window disappears with its only pane, and the view falls back to what is left.
  await expect(page.getByRole("tablist", { name: "window" })).toHaveCount(0);
  await run(page, "echo still-$((2+3))");
  await expect(screen(page)).toContainText("still-5");
});

test("keys typed on a hardware keyboard go straight to the terminal", async ({ lab, signedIn: page }) => {
  await open(lab, page);
  await page.locator(".xterm-screen").click();
  await page.keyboard.type("echo direct-$((4+4))");
  await page.keyboard.press("Enter");
  await expect(screen(page)).toContainText("direct-8");
});

test("direct mode sends each key as it is typed, without Enter", async ({ lab, signedIn: page }) => {
  await open(lab, page);
  // A program that waits for one key, like a pager or a menu.
  await run(page, "bash -c 'read -n1 k; echo; echo got-$k-$((3+4))'");
  const direct = page.getByRole("button", { name: "바로 보내기" });
  await direct.click();
  await expect(direct).toHaveAttribute("aria-pressed", "true");
  await line(page).pressSequentially("q");
  await expect(screen(page)).toContainText("got-q-7");
  await expect(line(page)).toHaveValue("");
  // Enter and Backspace go through as keys too.
  await line(page).pressSequentially("echo dirx");
  await line(page).press("Backspace");
  await line(page).pressSequentially("-$((2+3))");
  await line(page).press("Enter");
  await expect(screen(page)).toContainText("dir-5");
  await direct.click();
  await run(page, "echo line-$((1+5))");
  await expect(screen(page)).toContainText("line-6");
});

test("the theme settings change the app and the terminal", async ({ lab, signedIn: page }) => {
  await page.emulateMedia({ colorScheme: "light" });
  await open(lab, page);
  const root = page.locator("html");
  await expect(root).toHaveAttribute("data-theme", "light");
  await expect(root).toHaveAttribute("data-term", "light");
  await expect(terminal(page)).toHaveCSS("background-color", "rgb(255, 255, 255)");

  await page.goto(`${lab.url}/settings`);
  await page.getByLabel("화면 테마").selectOption({ label: "어둡게" });
  await expect(root).toHaveAttribute("data-theme", "dark");
  await expect(page.locator("body")).toHaveCSS("background-color", "rgb(15, 20, 24)");
  await page.getByLabel("터미널 테마").selectOption({ label: "밝게" });
  await expect(root).toHaveAttribute("data-term", "light");

  await open(lab, page);
  await expect(root).toHaveAttribute("data-theme", "dark");
  await expect(terminal(page)).toHaveCSS("background-color", "rgb(255, 255, 255)");
  await page.goto(`${lab.url}/settings`);
  await page.getByLabel("터미널 테마").selectOption({ label: "화면과 같게" });
  await open(lab, page);
  await expect(terminal(page)).toHaveCSS("background-color", "rgb(17, 22, 27)");
});

test("without a choice the theme follows the device", async ({ lab, signedIn: page }) => {
  await page.emulateMedia({ colorScheme: "dark" });
  await open(lab, page);
  await expect(page.locator("html")).toHaveAttribute("data-theme", "dark");
  await expect(terminal(page)).toHaveCSS("background-color", "rgb(17, 22, 27)");
});

test("Hangul typed on the terminal itself arrives as whole syllables", async ({ lab, signedIn: page }) => {
  await open(lab, page);
  await run(page, "cat");
  await page.locator(".xterm-screen").click();
  const capture = page.getByLabel("터미널에 바로 입력");
  await expect(capture).toBeFocused();
  // An input method that says it is composing, as a hardware keyboard's does.
  const step = (value: string) =>
    capture.evaluate((field: HTMLTextAreaElement, text) => {
      field.value = text;
      field.dispatchEvent(new InputEvent("input", { isComposing: true, bubbles: true }));
    }, value);
  for (const syllable of [["ㅎ", "하", "한"], ["ㄱ", "그", "글"]]) {
    await capture.dispatchEvent("compositionstart");
    for (const text of syllable) await step(text);
    // The unfinished syllable is shown at the cursor and has not been sent.
    await expect(capture).toHaveClass(/filled/);
    await expect(capture).toHaveValue(syllable[2]);
    await capture.dispatchEvent("compositionend");
    await expect(capture).toHaveValue("");
  }
  await expect(screen(page)).toContainText("한글");
  await expect(screen(page)).not.toContainText("ㅎ");
  expect(lab.screen("main:0.0")).not.toContain("ㄱ");
});

test("a split window is shown as tmux lays it out", async ({ lab, signedIn: page }) => {
  lab.tmux("split-window", "-h", "-d", "-t", "main:0", "/bin/sh");
  const [left, right] = lab.tmux("list-panes", "-t", "main:0", "-F", "#{pane_id}").split("\n");
  lab.tmux("send-keys", "-t", left, "echo LEFT-$((1+1))", "Enter");
  lab.tmux("send-keys", "-t", right, "echo RIGHT-$((2+2))", "Enter");
  await page.goto(`${lab.url}/s/main?view=whole`);
  const tile = (pane: string) => page.locator(`[data-testid="tile"][data-pane="${pane}"]`);
  await expect(tile(left)).toContainText("LEFT-2");
  await expect(tile(right)).toContainText("RIGHT-4");
  await expect(page.getByRole("tab", { name: "전체" })).toHaveAttribute("aria-selected", "true");
  // No pane is zoomed, and the panes sit side by side as in tmux.
  expect(lab.tmux("display-message", "-p", "-t", "main:0", "#{window_zoomed_flag}")).toBe("0");
  await expect.poll(async () => ((await tile(right).boundingBox())?.x ?? 0) > ((await tile(left).boundingBox())?.x ?? 0) + 50).toBe(true);
  await expect
    .poll(async () => {
      const [a, b] = [(await tile(left).boundingBox())!, (await tile(right).boundingBox())!];
      return Math.abs(a.y - b.y) < 2 && b.x >= a.x + a.width;
    })
    .toBe(true);

  // The keys go to the pane that was touched last.
  await tile(right).locator(".xterm-screen").click();
  await expect(tile(right)).toHaveAttribute("data-active", "true");
  await page.keyboard.type("echo typed-$((3+3))");
  await page.keyboard.press("Enter");
  await expect(tile(right)).toContainText("typed-6");
  await expect(tile(left)).not.toContainText("typed-6");
  await line(page).fill("echo lined-$((4+4))");
  await line(page).press("Enter");
  await expect(tile(right)).toContainText("lined-8");

  // One pane alone is tmux's own zoom, and going back to the whole undoes it.
  await page.getByRole("tablist", { name: "pane" }).getByRole("tab").nth(1).click();
  await expect(terminal(page)).toHaveAttribute("data-pane", left);
  await expect.poll(() => lab.tmux("display-message", "-p", "-t", "main:0", "#{window_zoomed_flag}")).toBe("1");
  await page.getByRole("tab", { name: "전체" }).click();
  await expect(page.getByTestId("tile")).toHaveCount(2);
  await expect.poll(() => lab.tmux("display-message", "-p", "-t", "main:0", "#{window_zoomed_flag}")).toBe("0");
});

test("the warm theme colours the app and its terminal", async ({ lab, signedIn: page }) => {
  await page.emulateMedia({ colorScheme: "dark" });
  await page.goto(`${lab.url}/settings`);
  await page.getByLabel("화면 테마").selectOption({ label: "따뜻하게" });
  const root = page.locator("html");
  await expect(root).toHaveAttribute("data-theme", "warm");
  await expect(root).toHaveAttribute("data-term", "warm");
  await expect(page.locator("body")).toHaveCSS("background-color", "rgb(244, 238, 227)");
  // The browser's own bars take the page's colour.
  await expect(page.locator('meta[name="theme-color"]')).toHaveAttribute("content", "#f4eee3");
  await open(lab, page);
  await expect(root).toHaveAttribute("data-theme", "warm");
  await expect(terminal(page)).toHaveCSS("background-color", "rgb(251, 245, 230)");
  // The terminal can stay dark under a warm app.
  await page.goto(`${lab.url}/settings`);
  await page.getByLabel("터미널 테마").selectOption({ label: "어둡게" });
  await expect(root).toHaveAttribute("data-term", "dark");
});

test("the raw design looks like the Mac's own tools and is remembered", async ({ lab, signedIn: page }) => {
  await page.emulateMedia({ colorScheme: "dark" });
  await page.goto(`${lab.url}/settings`);
  const root = page.locator("html");
  await expect(root).toHaveAttribute("data-design", "labdeck");
  const button = page.getByRole("button", { name: "비밀번호 바꾸기" });
  const rounded = await button.evaluate((element) => getComputedStyle(element).borderTopLeftRadius);
  await page.getByLabel("디자인").selectOption({ label: "Mac 그대로" });
  await expect(root).toHaveAttribute("data-design", "raw");
  await expect(page.locator("body")).toHaveCSS("font-family", /^-apple-system/);
  await expect(page.locator("body")).toHaveCSS("background-color", "rgb(30, 30, 30)");
  expect(await button.evaluate((element) => getComputedStyle(element).borderTopLeftRadius)).toBe("6px");
  expect(rounded).not.toBe("6px");

  await open(lab, page);
  await expect(root).toHaveAttribute("data-design", "raw");
  // Black, in the system's own fixed-width face, like a terminal window on the Mac.
  await expect(terminal(page)).toHaveCSS("background-color", "rgb(0, 0, 0)");
  expect(await page.evaluate(() => getComputedStyle(document.documentElement).getPropertyValue("--font-term"))).toMatch(/^\s*"SF Mono"/);
  await page.goto(`${lab.url}/settings`);
  await page.getByLabel("디자인").selectOption({ label: "labdeck" });
  await expect(root).toHaveAttribute("data-design", "labdeck");
  await expect(page.locator("body")).toHaveCSS("background-color", "rgb(15, 20, 24)");
});

test("the mouse wheel goes back through what scrolled away, as far as it was turned", async ({ lab, signedIn: page }) => {
  await page.goto(`${lab.url}/s/main?view=term`);
  const term = page.getByTestId("terminal");
  await expect(term).toHaveAttribute("data-cols", /\d+/);
  await term.locator(".xterm-screen").click();
  await page.keyboard.type("seq 1 300");
  await page.keyboard.press("Enter");
  await expect(term.locator(".xterm-rows")).toContainText("300");
  const first = async () => Number((await term.locator(".xterm-rows > div").first().innerText()).trim());
  const rows = Number(await term.getAttribute("data-rows"));
  const cell = (await term.locator(".xterm-screen").boundingBox())!.height / rows;
  const before = await first();
  // The browser scales what a real wheel tells by the screen's density, so the turn is told here as the page hears it.
  const wheel = (deltaY: number) => term.locator(".xterm-screen").evaluate((screen, by) => void screen.dispatchEvent(new WheelEvent("wheel", { deltaY: by, bubbles: true, cancelable: true })), deltaY);
  // One turn of ten lines' height is ten lines.
  await wheel(-10 * cell);
  await expect.poll(first).toBe(before - 10);
  await wheel(4 * cell);
  await expect.poll(first).toBe(before - 6);
  // Typing comes back to where the prompt is.
  await page.keyboard.type("x");
  await expect.poll(first).toBeGreaterThanOrEqual(before);
});

test("the wheel goes back in every pane of a split window, not only the first", async ({ lab, signedIn: page }, info) => {
  test.skip(info.project.name !== "tablet", "panes are side by side on a wide screen");
  lab.tmux("split-window", "-h", "-d", "-t", "main:0", "/bin/sh");
  await page.goto(`${lab.url}/s/main?view=whole`);
  await expect(page.getByTestId("tile")).toHaveCount(2);
  const panes = lab.tmux("list-panes", "-t", "main:0", "-F", "#{pane_id}").trim().split("\n");
  for (const pane of panes) {
    const tile = page.locator(`[data-testid="tile"][data-pane="${pane}"]`);
    await tile.locator(".xterm-screen").click();
    await page.keyboard.type("seq 1 300");
    await page.keyboard.press("Enter");
    await expect(tile.locator(".xterm-rows")).toContainText("300");
    const first = async () => Number((await tile.locator(".xterm-rows > div").first().innerText()).trim());
    const before = await first();
    const box = (await tile.locator(".xterm-screen").boundingBox())!;
    const rows = await tile.locator(".xterm-rows > div").count();
    await tile.locator(".xterm-screen").evaluate((screen, by) => void screen.dispatchEvent(new WheelEvent("wheel", { deltaY: by, bubbles: true, cancelable: true })), (-10 * box.height) / rows);
    await expect.poll(first, { message: `pane ${pane}` }).toBe(before - 10);
    // A real wheel over the pane, wherever the keyboard is: it reaches this pane too.
    const other = page.locator(`[data-testid="tile"][data-pane="${panes.find((id) => id !== pane)}"]`);
    await other.locator(".xterm-screen").click();
    await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
    await page.mouse.wheel(0, -200);
    await expect.poll(first, { message: `real wheel over pane ${pane}` }).toBeLessThan(before - 10);
  }
});

test("a program that already had the whole screen and the mouse gets the wheel", async ({ lab, signedIn: page }) => {
  // Started before the page was opened: what it asked of the terminal is not in what tmux
  // shows of the screen, so it has to be told along with it.
  lab.tmux("send-keys", "-t", "main:0", "printf '\\033[?1049h\\033[?1000h\\033[?1006h'; cat -v", "Enter");
  await expect.poll(() => lab.tmux("display-message", "-p", "-t", "main:0", "#{alternate_on}#{mouse_any_flag}")).toBe("11");
  await page.goto(`${lab.url}/s/main?view=term`);
  const term = page.getByTestId("terminal");
  await expect(term).toHaveAttribute("data-cols", /\d+/);
  const box = (await term.locator(".xterm-screen").boundingBox())!;
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  await page.mouse.wheel(0, -300);
  // The wheel as a terminal tells it to a program: button 64, in the SGR form.
  await expect.poll(() => lab.screen("main:0")).toContain("^[[<64;");
});

test("what a program copies into tmux's buffer after a drag is in the device's clipboard too", async ({ lab, signedIn: page, context, browserName }) => {
  test.skip(browserName !== "chromium", "the clipboard is read back through Chromium's permission");
  await context.grantPermissions(["clipboard-read", "clipboard-write"]);
  // A program that reads the mouse, as Claude Code does: it takes the drag for itself.
  lab.tmux("send-keys", "-t", "main:0.0", "clear; printf '\\033[?1002h\\033[?1006h'; echo COPY-ME-$((20+3))", "Enter");
  await open(lab, page);
  await expect(screen(page)).toContainText("COPY-ME-23");
  await expect(page.locator(".xterm.enable-mouse-events")).toBeVisible();
  await page.evaluate(() => navigator.clipboard.writeText("before"));
  const row = (await page.locator(".xterm-rows > div", { hasText: "COPY-ME-23" }).last().boundingBox())!;
  await page.mouse.move(row.x + 2, row.y + row.height / 2);
  await page.mouse.down();
  await page.mouse.move(row.x + 120, row.y + row.height / 2, { steps: 5 });
  await page.mouse.up();
  // Such a program puts what was selected into tmux's buffer, where the device's paste does not look.
  lab.tmux("set-buffer", "COPY-ME-23");
  await expect.poll(() => page.evaluate(() => navigator.clipboard.readText())).toBe("COPY-ME-23");

  // A click that selects nothing leaves the clipboard alone.
  await page.evaluate(() => navigator.clipboard.writeText("kept"));
  await page.mouse.click(row.x + 30, row.y + row.height / 2);
  await page.waitForTimeout(1200);
  expect(await page.evaluate(() => navigator.clipboard.readText())).toBe("kept");
});

test("the Tab button completes the line that is being written", async ({ lab, signedIn: page }) => {
  lab.tmux("send-keys", "-t", "main:0.0", "mkdir -p /tmp/labdeck-tab-e2e/github && cd /tmp/labdeck-tab-e2e && exec bash --norc", "Enter");
  await open(lab, page);
  await line(page).fill("cd git");
  await page.getByRole("button", { name: "Tab", exact: true }).click();
  await expect(screen(page)).toContainText("cd github/");
  await expect(line(page)).toHaveValue("");
});

test("a finger drawn down the terminal goes back through what scrolled away, and up comes back", async ({ lab, signedIn: page }) => {
  await page.goto(`${lab.url}/s/main?view=term`);
  const term = page.getByTestId("terminal");
  await expect(term).toHaveAttribute("data-cols", /\d+/);
  await term.locator(".xterm-screen").click();
  await page.keyboard.type("seq 1 300");
  await page.keyboard.press("Enter");
  await expect(term.locator(".xterm-rows")).toContainText("300");
  const first = async () => Number((await term.locator(".xterm-rows > div").first().innerText()).trim());
  const before = await first();
  const box = (await term.locator(".xterm-screen").boundingBox())!;
  const cdp = await page.context().newCDPSession(page);
  /** A finger put down, drawn `by` pixels down (negative: up) in small steps, and lifted. */
  const swipe = async (by: number) => {
    const x = box.x + box.width / 2;
    const y = box.y + box.height / 2 - by / 2;
    await cdp.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x, y }] });
    for (let n = 1; n <= 10; n++) await cdp.send("Input.dispatchTouchEvent", { type: "touchMove", touchPoints: [{ x, y: y + (by * n) / 10 }] });
    await cdp.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
  };
  await swipe(box.height / 2);
  await expect.poll(first).toBeLessThan(before - 3);
  const back = await first();
  await swipe(-box.height / 4);
  await expect.poll(first).toBeGreaterThan(back);
});
