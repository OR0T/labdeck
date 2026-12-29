import type { Locator, Page } from "@playwright/test";
import { execFileSync } from "node:child_process";
import { mkdirSync, symlinkSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { expect, test, type Lab } from "./fixtures";

const terminal = (page: Page) => page.getByTestId("terminal");
const line = (page: Page) => page.getByLabel("명령 입력");

type Scope = Page | Locator;
type View = { rows: string[]; fontSize: number; selection: string };
/** What the terminal in `scope` shows, whichever renderer draws it: WebGL leaves no text in the page. */
const view = (scope: Scope) => scope.locator(".term-host").first().evaluate((host) => (host as HTMLElement & { labdeckView(): View }).labdeckView());
const rowsOf = async (scope: Scope) => (await view(scope)).rows;
const shown = async (scope: Scope) => (await rowsOf(scope)).join("\n");
const fontSize = async (scope: Scope) => (await view(scope)).fontSize;

/** Take both readings from one frame after "seq 1 300" and the shell prompt.
 * A redraw between two reads can leave an empty first row, which Number turns into zero. */
async function sequenceWindow(scope: Scope) {
  let lines: string[] = [];
  await expect.poll(async () => {
    lines = await rowsOf(scope);
    const last = lines.length - 2;
    return last > 0 && lines[last].trim() === "300" && lines[0].trim() === String(300 - last);
  }, { message: "the visible sequence ends at 300 above the prompt" }).toBe(true);
  const first = async () => Number((await rowsOf(scope))[0]?.trim() || NaN);
  return { before: Number(lines[0].trim()), rows: lines.length, first };
}

/** Where on the page the last row that shows `text` is. */
async function rowBox(scope: Scope, text: string) {
  const rows = await rowsOf(scope);
  const index = rows.map((row) => row.includes(text)).lastIndexOf(true);
  expect(index, `a row showing ${text}`).toBeGreaterThanOrEqual(0);
  const screen = (await scope.locator(".xterm-screen").first().boundingBox())!;
  const height = screen.height / rows.length;
  return { x: screen.x, y: screen.y + index * height, width: screen.width, height };
}

/** The pixels in `clip` of the page that are mostly green, as a placeholder of colour 42 is drawn. */
async function greenPixels(page: Page, clip: { x: number; y: number; width: number; height: number }) {
  const shot = (await page.screenshot({ clip })).toString("base64");
  return page.evaluate(async (shot) => {
    const img = new Image();
    img.src = `data:image/png;base64,${shot}`;
    await img.decode();
    const canvas = document.createElement("canvas");
    [canvas.width, canvas.height] = [img.width, img.height];
    const context = canvas.getContext("2d")!;
    context.drawImage(img, 0, 0);
    const data = context.getImageData(0, 0, img.width, img.height).data;
    let green = 0;
    for (let i = 0; i < data.length; i += 4) if (data[i + 1] > data[i] + 60 && data[i + 1] > data[i + 2] + 20) green++;
    return green;
  }, shot);
}

/** The colour the page shows at the middle of `clip`, as drawn: a canvas included. */
async function colourAt(page: Page, clip: { x: number; y: number; width: number; height: number }) {
  const shot = (await page.screenshot({ clip: { x: clip.x + clip.width / 2, y: clip.y + clip.height / 2, width: 1, height: 1 } })).toString("base64");
  return page.evaluate(async (shot) => {
    const img = new Image();
    img.src = `data:image/png;base64,${shot}`;
    await img.decode();
    const canvas = document.createElement("canvas");
    [canvas.width, canvas.height] = [1, 1];
    const context = canvas.getContext("2d")!;
    context.drawImage(img, 0, 0);
    const [r, g, b] = context.getImageData(0, 0, 1, 1).data;
    return `rgb(${r}, ${g}, ${b})`;
  }, shot);
}

/** A part of the terminal's screen where nothing is written: its lower right corner. */
async function blank(page: Page) {
  const screen = (await page.locator(".xterm-screen").first().boundingBox())!;
  return { x: screen.x + screen.width - 40, y: screen.y + screen.height - 30, width: 30, height: 20 };
}

/** The renderer the tests of this file are run with, each in turn. */
let renderer: "dom" | "webgl" = "dom";

async function open(lab: Lab, page: Page) {
  await page.goto(`${lab.url}/s/main`);
  await expect(terminal(page)).toHaveAttribute("data-cols", /\d+/);
  await expect(page.locator(".term-host").first()).toHaveAttribute("data-renderer", renderer);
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

for (const each of ["dom", "webgl"] as const) {
  test.describe(`${each} renderer`, () => {
    test.beforeEach(async ({ page }) => {
      renderer = each;
      await page.addInitScript((each) => localStorage.setItem("labdeck.terminal-renderer", JSON.stringify(each)), each);
    });

    test("shows what is already on the screen", async ({ lab, signedIn: page }) => {
      lab.tmux("send-keys", "-t", "main:0.0", "echo MARK-$((40+2))", "Enter");
      await open(lab, page);
      await expect.poll(() => shown(page)).toContain("MARK-42");
    });

    test("typing in the input line runs a command", async ({ lab, signedIn: page }) => {
      await open(lab, page);
      await run(page, "echo ok-한글-$((1+1))");
      await expect.poll(() => shown(page)).toContain("ok-한글-2");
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
      await expect.poll(() => shown(page)).toContain("조합-5중");
      await expect(line(page)).toHaveValue("");
    });

    test("Enter that a browser reports as an input-method key still sends", async ({ lab, signedIn: page }) => {
      await open(lab, page);
      await line(page).fill("echo 끝-$((4+4))");
      // Safari finishes the syllable first and then reports Enter with the input method's key code.
      await line(page).dispatchEvent("keydown", { key: "Enter", isComposing: false, keyCode: 229 });
      await expect.poll(() => shown(page)).toContain("끝-8");
    });

    test("one-key mode keeps an unfinished Hangul syllable where the keyboard reports no composition", async ({ lab, signedIn: page }) => {
      await open(lab, page);
      await run(page, "cat");
      await page.getByRole("button", { name: "바로 보내기" }).click();
      // The iOS Korean keyboard rewrites the text in place and never says it is composing.
      for (const text of ["ㅎ", "하", "한", "한ㄱ"]) await line(page).fill(text);
      await expect(line(page)).toHaveValue("ㄱ");
      await expect.poll(() => shown(page)).toContain("한");
      await expect.poll(() => shown(page)).not.toContain("ㅎ");
      for (const text of ["그", "글", "글 "]) await line(page).fill(text);
      await expect(line(page)).toHaveValue("");
      await expect.poll(() => shown(page)).toContain("한글");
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
      await expect.poll(() => shown(page)).toContain("back-7");
    });

    test("arrow and escape buttons send their keys", async ({ lab, signedIn: page }) => {
      await open(lab, page);
      // cat leaves the terminal echoing control characters as ^[ sequences.
      await run(page, "cat");
      for (const name of ["위", "아래", "오른쪽", "왼쪽"]) await page.getByRole("button", { name, exact: true }).click();
      await expect.poll(() => shown(page)).toContain("^[[A^[[B^[[C^[[D");
      await page.getByRole("button", { name: "Esc" }).click();
      await page.getByRole("button", { name: "위", exact: true }).click();
      await expect.poll(() => shown(page)).toContain("^[[D^[^[[A");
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
      await expect.poll(() => shown(page)).toContain("saved-10");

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
      await expect.poll(() => shown(page)).toContain("native-12");
      expect(lab.tmux("display-message", "-p", "-t", "main:0", "#{window_width}")).toBe("200");
    });

    test("reconnects and redraws after the connection drops", async ({ lab, signedIn: page }) => {
      await open(lab, page);
      await run(page, "echo before-$((7+1))");
      await expect.poll(() => shown(page)).toContain("before-8");
      lab.stopServer();
      lab.tmux("send-keys", "-t", "main:0.0", "echo while-away-$((8+1))", "Enter");
      await lab.start();
      await expect.poll(() => shown(page), { timeout: 4000 }).toContain("while-away-9");
      await run(page, "echo after-$((9+1))");
      await expect.poll(() => shown(page)).toContain("after-10");
    });

    test("the font size setting applies", async ({ lab, signedIn: page }) => {
      await open(lab, page);
      await expect.poll(() => fontSize(page)).toBe(14);
      const narrow = Number(await terminal(page).getAttribute("data-cols"));
      await page.goto(`${lab.url}/settings`);
      await page.getByRole("button", { name: "글자 크게" }).click();
      await page.getByRole("button", { name: "글자 크게" }).click();
      await open(lab, page);
      await expect.poll(() => fontSize(page)).toBe(16);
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
      await expect.poll(() => shown(page)).toContain("still-5");
    });

    test("keys typed on a hardware keyboard go straight to the terminal", async ({ lab, signedIn: page }) => {
      await open(lab, page);
      await page.locator(".xterm-screen").click();
      await page.keyboard.type("echo direct-$((4+4))");
      await page.keyboard.press("Enter");
      await expect.poll(() => shown(page)).toContain("direct-8");
    });

    test("direct mode sends each key as it is typed, without Enter", async ({ lab, signedIn: page }) => {
      await open(lab, page);
      // A program that waits for one key, like a pager or a menu.
      await run(page, "bash -c 'read -n1 k; echo; echo got-$k-$((3+4))'");
      const direct = page.getByRole("button", { name: "바로 보내기" });
      await direct.click();
      await expect(direct).toHaveAttribute("aria-pressed", "true");
      await line(page).pressSequentially("q");
      await expect.poll(() => shown(page)).toContain("got-q-7");
      await expect(line(page)).toHaveValue("");
      // Enter and Backspace go through as keys too.
      await line(page).pressSequentially("echo dirx");
      await line(page).press("Backspace");
      await line(page).pressSequentially("-$((2+3))");
      await line(page).press("Enter");
      await expect.poll(() => shown(page)).toContain("dir-5");
      await direct.click();
      await run(page, "echo line-$((1+5))");
      await expect.poll(() => shown(page)).toContain("line-6");
    });

    test("the theme settings change the app and the terminal", async ({ lab, signedIn: page }) => {
      await page.emulateMedia({ colorScheme: "light" });
      await open(lab, page);
      const root = page.locator("html");
      await expect(root).toHaveAttribute("data-theme", "light");
      await expect(root).toHaveAttribute("data-term", "light");
      await expect(terminal(page)).toHaveCSS("background-color", "rgb(255, 255, 255)");
      // What the renderer draws, not only the page around it.
      await expect.poll(async () => colourAt(page, await blank(page))).toBe("rgb(255, 255, 255)");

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
      await expect.poll(async () => colourAt(page, await blank(page))).toBe("rgb(17, 22, 27)");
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
      await expect.poll(() => shown(page)).toContain("한글");
      await expect.poll(() => shown(page)).not.toContain("ㅎ");
      expect(lab.screen("main:0.0")).not.toContain("ㄱ");
    });

    test("a split window is shown as tmux lays it out", async ({ lab, signedIn: page }) => {
      lab.tmux("split-window", "-h", "-d", "-t", "main:0", "/bin/sh");
      const [left, right] = lab.tmux("list-panes", "-t", "main:0", "-F", "#{pane_id}").split("\n");
      lab.tmux("send-keys", "-t", left, "echo LEFT-$((1+1))", "Enter");
      lab.tmux("send-keys", "-t", right, "echo RIGHT-$((2+2))", "Enter");
      await page.goto(`${lab.url}/s/main?view=whole`);
      const tile = (pane: string) => page.locator(`[data-testid="tile"][data-pane="${pane}"]`);
      await expect.poll(() => shown(tile(left))).toContain("LEFT-2");
      await expect.poll(() => shown(tile(right))).toContain("RIGHT-4");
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
      await expect.poll(() => shown(tile(right))).toContain("typed-6");
      expect(await shown(tile(left))).not.toContain("typed-6");
      await line(page).fill("echo lined-$((4+4))");
      await line(page).press("Enter");
      await expect.poll(() => shown(tile(right))).toContain("lined-8");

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

    test("the night theme colours the app and its terminal navy, including raw design", async ({ lab, signedIn: page }) => {
      await page.emulateMedia({ colorScheme: "light" });
      await page.goto(`${lab.url}/settings`);
      await page.getByLabel("화면 테마").selectOption({ label: "밤" });
      const root = page.locator("html");
      await expect(root).toHaveAttribute("data-theme", "night");
      await expect(root).toHaveAttribute("data-term", "night");
      await expect(page.locator("body")).toHaveCSS("background-color", "rgb(19, 28, 53)");
      await expect(page.locator('meta[name="theme-color"]')).toHaveAttribute("content", "#131c35");

      await open(lab, page);
      await expect(root).toHaveAttribute("data-theme", "night");
      await expect(terminal(page)).toHaveCSS("background-color", "rgb(16, 25, 48)");
      await expect.poll(async () => colourAt(page, await blank(page))).toBe("rgb(16, 25, 48)");

      // Raw design has its own navy block too.
      await page.goto(`${lab.url}/settings`);
      await page.getByLabel("디자인").selectOption({ label: "Mac 그대로" });
      await expect(root).toHaveAttribute("data-design", "raw");
      await expect(page.locator("body")).toHaveCSS("background-color", "rgb(21, 30, 52)");
      await expect(page.locator('meta[name="theme-color"]')).toHaveAttribute("content", "#151e34");
      await open(lab, page);
      await expect(terminal(page)).toHaveCSS("background-color", "rgb(13, 21, 40)");

      // Terminal theme can be chosen independently of the app theme.
      await page.goto(`${lab.url}/settings`);
      await page.getByLabel("디자인").selectOption({ label: "labdeck" });
      await page.getByLabel("화면 테마").selectOption({ label: "밝게" });
      await page.getByLabel("터미널 테마").selectOption({ label: "밤" });
      await expect(root).toHaveAttribute("data-theme", "light");
      await expect(root).toHaveAttribute("data-term", "night");
      await open(lab, page);
      await expect(terminal(page)).toHaveCSS("background-color", "rgb(16, 25, 48)");
    });

    test("the owl themes colour the app and its terminal, one dark and one light", async ({ lab, signedIn: page }) => {
      const root = page.locator("html");
      for (const [name, id, app, ground] of [
        ["올빼미 밤", "owl", "rgb(1, 22, 39)", "rgb(1, 22, 39)"],
        ["올빼미 낮", "owl-light", "rgb(243, 239, 231)", "rgb(250, 246, 237)"],
      ]) {
        await page.goto(`${lab.url}/settings`);
        await page.getByLabel("화면 테마").selectOption({ label: name });
        await expect(root).toHaveAttribute("data-theme", id);
        await expect(page.locator("body")).toHaveCSS("background-color", app);
        await open(lab, page);
        await expect(root).toHaveAttribute("data-term", id);
        await expect(terminal(page)).toHaveCSS("background-color", ground);
        await expect.poll(async () => colourAt(page, await blank(page))).toBe(ground);
      }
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
      const { before, rows, first } = await sequenceWindow(term);
      await expect(term).toHaveAttribute("data-rows", String(rows));
      const cell = (await term.locator(".xterm-screen").boundingBox())!.height / rows;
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

    test("the rows a closed menu of Claude Code leaves blank are not kept under its prompt", async ({ lab, signedIn: page }) => {
      const [menu, close] = [join(lab.dir, "menu"), join(lab.dir, "close")];
      // As Claude Code's standard renderer does it: a menu under the prompt scrolls the screen up,
      // and closing it draws the screen again from its top, without the menu.
      writeFileSync(menu, `printf '\\033[A\\r\\033[J> /\\n'; for n in 1 2 3 4 5 6 7 8; do echo "menu $n"; done; printf '\\033[8A\\033[A\\033[3G'\n`);
      writeFileSync(close, `rows=$(stty size | cut -d' ' -f1); printf '\\033[H\\033[2J'; seq $((301 - rows + 9 + 1)) 300; printf '> \\n'; printf '\\033[A\\033[3G'\n`);
      const play = (file: string) => lab.tmux("send-keys", "-t", "main:0.0", `. ${file}`, "Enter");
      await page.goto(`${lab.url}/s/main?view=term`);
      const term = page.getByTestId("terminal");
      await expect(term).toHaveAttribute("data-cols", /\d+/);
      const target = "main:0.0";
      lab.tmux("send-keys", "-t", target, "stty -echo; PS1=; clear; seq 1 300; echo '> '", "Enter");
      await expect.poll(() => shown(term)).toMatch(/^300\n>/m);
      const under = async () => {
        const rows = await rowsOf(term);
        return rows.length - 1 - rows.map((row) => row.startsWith(">")).lastIndexOf(true);
      };
      const first = async () => Number((await rowsOf(term))[0].trim());

      // In a shell the blank rows stay: only Claude Code's are taken away.
      play(menu);
      await expect.poll(() => shown(term)).toContain("menu 8");
      play(close);
      await expect.poll(() => shown(term)).not.toContain("menu");
      await expect.poll(under).toBeGreaterThan(5);
      await page.waitForTimeout(300);
      expect(await under()).toBeGreaterThan(5);

      lab.claude(target);
      await expect(page.getByRole("tab", { name: "대화" }).or(page.getByRole("button", { name: "대화" })).first()).toBeVisible();
      // The head of a conversation takes a row or so: what comes next is written once the pane has its size.
      await page.waitForTimeout(300);
      await expect.poll(() => term.getAttribute("data-rows")).toBe(lab.tmux("display-message", "-p", "-t", target, "#{pane_height}"));
      lab.tmux("send-keys", "-t", target, "clear; seq 1 300; echo '> '", "Enter");
      await expect.poll(under).toBeLessThanOrEqual(1);
      play(menu);
      await expect.poll(() => shown(term)).toContain("menu 8");
      play(close);
      await expect.poll(() => shown(term)).not.toContain("menu");
      await expect.poll(under).toBeLessThanOrEqual(1);
      // What had scrolled away is above, without a gap.
      const numbers = (await rowsOf(term)).filter((row) => /^\d+$/.test(row.trim())).map(Number);
      expect(numbers).toEqual(numbers.map((_, at) => numbers[0] + at));
      expect(numbers.at(-1)).toBe(300);

      // The wheel goes back from there, and output meanwhile does not pull the view down.
      const before = await first();
      const cell = (await term.locator(".xterm-screen").boundingBox())!.height / (await rowsOf(term)).length;
      const wheel = (lines: number) => term.locator(".xterm-screen").evaluate((screen, by) => void screen.dispatchEvent(new WheelEvent("wheel", { deltaY: by, bubbles: true, cancelable: true })), lines * cell);
      await wheel(-10);
      await expect.poll(first).toBe(before - 10);
      play(close);
      await page.waitForTimeout(300);
      expect(await first()).toBe(before - 10);
      // And down again it stops where the prompt is at the bottom.
      await wheel(40);
      await expect.poll(under).toBeLessThanOrEqual(1);

      // A menu that closes slowly, with nothing written after it, is folded whole.
      play(menu);
      await expect.poll(() => shown(term)).toContain("menu 8");
      writeFileSync(close, `printf '\\033[7B\\033[2K'; sleep 0.07; printf '\\033[7A\\033[J\\033[A\\033[3G'\n`);
      play(close);
      await expect.poll(under).toBeLessThanOrEqual(1);
      // Once the lines above are cleared, folded or with the user up there, the view follows what is written.
      const again = "printf '\\033[H\\033[2J\\033[3J'; sleep 0.3; seq 1 200; echo '> '";
      lab.tmux("send-keys", "-t", target, again, "Enter");
      await expect.poll(() => shown(term)).toMatch(/^200\n>/m);
      await wheel(-10);
      lab.tmux("send-keys", "-t", target, "printf '\\033[H\\033[2J\\033[3J'; echo gone", "Enter");
      await expect.poll(() => shown(term)).toMatch(/^gone/);
      await wheel(40);
      lab.tmux("send-keys", "-t", target, "seq 1 200; echo '> '", "Enter");
      await expect.poll(() => shown(term)).toMatch(/^200\n>/m);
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
        const { before, rows, first } = await sequenceWindow(tile);
        const box = (await tile.locator(".xterm-screen").boundingBox())!;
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
      await expect.poll(() => shown(page)).toContain("COPY-ME-23");
      await expect(page.locator(".xterm.enable-mouse-events")).toBeVisible();
      await page.evaluate(() => navigator.clipboard.writeText("before"));
      const row = await rowBox(page, "COPY-ME-23");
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

    test("a drag over the screen selects its text", async ({ lab, signedIn: page }) => {
      lab.tmux("send-keys", "-t", "main:0.0", "clear; echo SELECT-ME-$((20+3)) and more", "Enter");
      await open(lab, page);
      await expect.poll(() => shown(page)).toContain("SELECT-ME-23 and more");
      const row = await rowBox(page, "SELECT-ME-23 and more");
      const cell = row.width / Number(await terminal(page).getAttribute("data-cols"));
      await page.mouse.move(row.x + cell / 4, row.y + row.height / 2);
      await page.mouse.down();
      await page.mouse.move(row.x + cell * 12 - 1, row.y + row.height / 2, { steps: 6 });
      await page.mouse.up();
      await expect.poll(async () => (await view(page)).selection).toBe("SELECT-ME-23");
    });

    test("a paste on the terminal goes to the pane", async ({ lab, signedIn: page }, info) => {
      test.skip(info.project.name !== "tablet", "a wide screen types into the terminal itself");
      await open(lab, page);
      await page.locator(".xterm-screen").click();
      await page.locator(".term-capture").evaluate((field) => {
        const data = new DataTransfer();
        data.setData("text/plain", "echo PASTED-$((1+1))\n");
        field.dispatchEvent(new ClipboardEvent("paste", { clipboardData: data, bubbles: true, cancelable: true }));
      });
      await expect.poll(() => lab.screen("main:0.0")).toContain("PASTED-2");
      await expect.poll(() => shown(page)).toContain("PASTED-2");
    });

    test("the Tab button completes the line that is being written", async ({ lab, signedIn: page }) => {
      lab.tmux("send-keys", "-t", "main:0.0", "mkdir -p /tmp/labdeck-tab-e2e/github && cd /tmp/labdeck-tab-e2e && exec bash --norc", "Enter");
      await open(lab, page);
      await line(page).fill("cd git");
      await page.getByRole("button", { name: "Tab", exact: true }).click();
      await expect.poll(() => shown(page)).toContain("cd github/");
      await expect(line(page)).toHaveValue("");
    });

    test("a finger drawn down the terminal goes back through what scrolled away, and up comes back", async ({ lab, signedIn: page }) => {
      await page.goto(`${lab.url}/s/main?view=term`);
      const term = page.getByTestId("terminal");
      await expect(term).toHaveAttribute("data-cols", /\d+/);
      await term.locator(".xterm-screen").click();
      await page.keyboard.type("seq 1 300");
      await page.keyboard.press("Enter");
      const first = async () => Number((await rowsOf(term))[0].trim());
      // The command line has a 300 in it too: the last number stands alone in its line.
      await expect.poll(() => shown(term)).toMatch(/^300\s*$/m);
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

    test("a picture Claude Code draws is shown over its placeholder cells", async ({ lab, signedIn: page }) => {
      // As Claude Code sends it from inside tmux: the PNG in a kitty graphics command wrapped for
      // passthrough, then 4 × 2 placeholder cells whose colour (42) is the picture's id.
      const png = "iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAIAAAD91JpzAAAAEklEQVR4nGP4z8DAAMIg4j8DAB7wA/1vQZA5AAAAAElFTkSuQmCC";
      const marks = ["\u0305", "\u030D", "\u030E", "\u0310"];
      let cells = "";
      for (let row = 0; row < 2; row++) {
        cells += "\x1b[38;5;42m" + marks.map((col) => `\u{10EEEE}${marks[row]}${col}`).join("") + "\x1b[39m\r\n";
      }
      const file = join(lab.dir, "picture");
      writeFileSync(file, `\x1bPtmux;\x1b\x1b_Ga=T,U=1,q=2,f=100,i=42,c=4,r=2;${png}\x1b\x1b\\\x1b\\${cells}PICTURE-END\r\n`);
      await open(lab, page);
      await run(page, `cat ${file}`);
      await expect.poll(() => shown(page)).toContain("PICTURE-END");
      const picture = page.locator("img.term-picture");
      await expect(picture).toBeVisible();
      // One URL for the picture's bytes, decoded once, however often it is drawn.
      expect(await picture.getAttribute("src")).toMatch(/^blob:/);
      // The page's Content-Security-Policy lets it load.
      await expect.poll(() => picture.evaluate((img: HTMLImageElement) => img.naturalWidth)).toBe(2);
      // It covers the 4 × 2 cells of the placeholders, just above the line printed after them.
      const box = (await picture.boundingBox())!;
      const end = await rowBox(page, "PICTURE-END");
      expect(Math.abs(box.x - end.x)).toBeLessThan(2);
      expect(Math.abs(box.y + box.height - end.y)).toBeLessThan(2);
      expect(box.height / 2).toBeCloseTo(end.height, 0);
      // The placeholder characters, which no font has, are not drawn beside it (they would stick out
      // to the right, in the picture's colour 42).
      await page.waitForTimeout(300);
      expect(await greenPixels(page, { x: box.x + box.width, y: box.y, width: box.width, height: box.height })).toBe(0);
      // Nor under it: with the picture taken away, its cells show nothing.
      await page.locator(".term-pictures").evaluate((layer) => (layer.style.visibility = "hidden"));
      await page.waitForTimeout(100);
      expect(await greenPixels(page, { x: box.x, y: box.y, width: box.width * 2, height: box.height })).toBe(0);
    });

    test("a lone placeholder cell shows its picture in that cell only, whatever size the picture claims", async ({ lab, signedIn: page }) => {
      const png = "iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAIAAAD91JpzAAAAEklEQVR4nGP4z8DAAMIg4j8DAB7wA/1vQZA5AAAAAElFTkSuQmCC";
      // A picture said to cover 40 × 20 cells, and one cell claiming to be its top-left corner.
      const file = join(lab.dir, "lone");
      writeFileSync(file, `\x1b_Ga=T,U=1,q=2,f=100,i=7,c=40,r=20;${png}\x1b\\\x1b[38;5;7m\u{10EEEE}̅̅\x1b[39mLONE-END\r\n`);
      await open(lab, page);
      await run(page, `cat ${file}`);
      await expect.poll(() => shown(page)).toContain("LONE-END");
      const area = page.locator(".term-picture-area");
      await expect(area).toHaveCount(1);
      const box = (await area.boundingBox())!;
      const line = await rowBox(page, "LONE-END");
      // One cell: as tall as a line, and much narrower than the text after it.
      expect(Math.abs(box.height - line.height)).toBeLessThan(2);
      expect(box.width).toBeLessThan(line.width / 4);
      expect(Math.abs(box.y - line.y)).toBeLessThan(2);
    });

    test("a picture drawn while no page looked is there when the page opens", async ({ lab, signedIn: page }) => {
      const png = "iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAIAAAD91JpzAAAAEklEQVR4nGP4z8DAAMIg4j8DAB7wA/1vQZA5AAAAAElFTkSuQmCC";
      const marks = ["\u0305", "\u030D"];
      const cells = "\x1b[38;5;42m" + marks.map((col) => `\u{10EEEE}${marks[0]}${col}`).join("") + "\x1b[39m\r\n";
      const file = join(lab.dir, "unseen");
      writeFileSync(file, `\x1b_Ga=T,U=1,q=2,f=100,i=42,c=2,r=1;${png}\x1b\\${cells}UNSEEN-END\r\n`);
      // Wait for labdeck's background session reader to attach, with no page open.
      await expect.poll(() => lab.tmux("list-clients", "-F", "#{client_control_mode}")).toContain("1");
      lab.tmux("send-keys", "-t", "main:0.0", `cat ${file}`, "Enter");
      await expect.poll(() => lab.tmux("capture-pane", "-p", "-t", "main:0.0")).toContain("UNSEEN-END");
      await open(lab, page);
      await expect.poll(() => shown(page)).toContain("UNSEEN-END");
      const picture = page.locator("img.term-picture");
      await expect(picture).toBeVisible();
      await expect.poll(() => picture.evaluate((img: HTMLImageElement) => img.naturalWidth)).toBe(2);
      await expect(page.locator(".term-picture-missing")).toHaveCount(0);
    });

    test("the cells of a picture labdeck could not get are framed, with a word on how to get it", async ({ lab, signedIn: page }) => {
      // Placeholder cells for a picture whose bytes never came (drawn before labdeck read the pane).
      const png = "iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAIAAAD91JpzAAAAEklEQVR4nGP4z8DAAMIg4j8DAB7wA/1vQZA5AAAAAElFTkSuQmCC";
      const marks = ["\u0305", "\u030D", "\u030E", "\u0310"];
      let cells = "";
      for (let row = 0; row < 2; row++) cells += "\x1b[38;5;99m" + marks.map((col) => `\u{10EEEE}${marks[row]}${col}`).join("") + "\x1b[39m\r\n";
      const file = join(lab.dir, "missing");
      writeFileSync(file, `${cells}MISSING-END\r\n`);
      await open(lab, page);
      await run(page, `cat ${file}`);
      await expect.poll(() => shown(page)).toContain("MISSING-END");
      const frame = page.locator(".term-picture-missing");
      // Not at once: the picture may still be on its way.
      await expect(frame).toHaveCount(0);
      await expect(frame).toHaveCount(1, { timeout: 6000 });
      await expect(frame).toHaveText("그림을 다시 그리면 보입니다");
      const box = (await frame.boundingBox())!;
      const end = await rowBox(page, "MISSING-END");
      // Over the 4 × 2 cells, just above the line printed after them.
      expect(Math.abs(box.x - end.x)).toBeLessThan(2);
      expect(Math.abs(box.y + box.height - end.y)).toBeLessThan(2);
      expect(box.height / 2).toBeCloseTo(end.height, 0);
      await expect(page.locator("img.term-picture")).toHaveCount(0);
      // Once the picture's bytes arrive on a redraw, the frame gives way to the picture.
      const redraw = join(lab.dir, "missing-redraw");
      writeFileSync(redraw, `\x1b_Ga=T,U=1,q=2,f=100,i=99,c=4,r=2;${png}\x1b\\REDRAWN-END\r\n`);
      await run(page, `cat ${redraw}`);
      await expect.poll(() => shown(page)).toContain("REDRAWN-END");
      await expect(frame).toHaveCount(0);
      const picture = page.locator("img.term-picture");
      await expect(picture).toBeVisible();
      await expect.poll(() => picture.evaluate((img: HTMLImageElement) => img.naturalWidth)).toBe(2);
    });

    test("a Claude Code picture drawn before labdeck ran is redrawn on open", async ({ lab, signedIn: page }) => {
      const png = "iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAIAAAD91JpzAAAAEklEQVR4nGP4z8DAAMIg4j8DAB7wA/1vQZA5AAAAAElFTkSuQmCC";
      // Draw while labdeck is not running, from a process tmux names `claude`.
      lab.stopServer();
      const python = execFileSync("sh", ["-c", 'readlink -f "$(command -v python3)"'], { encoding: "utf8" }).trim();
      const bin = join(lab.dir, "bin");
      mkdirSync(bin, { recursive: true });
      const claude = join(bin, "claude");
      symlinkSync(python, claude);
      const script = join(lab.dir, "fake-claude.py");
      writeFileSync(
        script,
        [
          "import os, sys, tty",
          `pic = b"\\x1b_Ga=T,U=1,q=2,f=100,i=77,c=2,r=1;${png}\\x1b\\\\"`,
          'cells = "\\x1b[38;5;77m\\U0010EEEE\\u0305\\u0305\\U0010EEEE\\u0305\\u030d\\x1b[39m".encode()',
          'def draw(tag): os.write(1, pic + b"\\x1b[H\\x1b[2J" + cells + b"\\r\\n" + tag + b"\\r\\n")',
          "tty.setraw(0)",
          'draw(b"CLAUDE-BEFORE")',
          "while True:",
          "    data = os.read(0, 1024)",
          "    if not data: break",
          '    if b"\\x0c" in data: draw(b"CLAUDE-AFTER")',
        ].join("\n"),
      );
      lab.tmux("respawn-pane", "-k", "-t", "main:0.0", `${claude} -I ${script}`);
      await expect.poll(() => lab.tmux("capture-pane", "-p", "-t", "main:0.0")).toContain("CLAUDE-BEFORE");
      // Start labdeck after the picture was already drawn, then open the page.
      await lab.start();
      await open(lab, page);
      await expect.poll(() => shown(page), { timeout: 6000 }).toContain("CLAUDE-AFTER");
      const picture = page.locator("img.term-picture");
      await expect(picture).toBeVisible();
      await expect.poll(() => picture.evaluate((img: HTMLImageElement) => img.naturalWidth)).toBe(2);
      await expect(page.locator(".term-picture-missing")).toHaveCount(0);
    });

    test("chunked single-passthrough pictures side by side are kept while unseen and drawn on open", async ({ lab, signedIn: page }) => {
      const png = "iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAIAAAD91JpzAAAAEklEQVR4nGP4z8DAAMIg4j8DAB7wA/1vQZA5AAAAAElFTkSuQmCC";
      const [a, b] = [png.slice(0, 48), png.slice(48)];
      const marks = ["\u0305", "\u030D"];
      const singleWrap = (id: number) =>
        `\x1bPtmux;\x1b\x1b_Ga=T,U=1,q=2,f=100,i=${id},c=2,r=1,p=1,m=1;${a}\x1b\x1b\\\x1b\x1b_Gm=0,q=2;${b}\x1b\x1b\\\x1b\x1b_Ga=p,U=1,q=2,i=${id},c=2,r=1,p=1\x1b\x1b\\\x1b\\`;
      const row =
        "\x1b[38;5;100m" +
        marks.map((col) => `\u{10EEEE}${marks[0]}${col}`).join("") +
        "\x1b[38;5;240m││\x1b[38;5;176m" +
        marks.map((col) => `\u{10EEEE}${marks[0]}${col}`).join("") +
        "\x1b[39m\r\n";
      const file = join(lab.dir, "chunked-side");
      writeFileSync(file, `${singleWrap(100)}${singleWrap(176)}${row}SIDE-END\r\n`);
      lab.tmux("set-option", "-g", "allow-passthrough", "on");
      await expect.poll(() => lab.tmux("list-clients", "-F", "#{client_control_mode}")).toContain("1");
      lab.tmux("send-keys", "-t", "main:0.0", `cat ${file}`, "Enter");
      await expect.poll(() => lab.tmux("capture-pane", "-p", "-t", "main:0.0")).toContain("SIDE-END");
      await open(lab, page);
      await expect.poll(() => shown(page)).toContain("SIDE-END");
      const pictures = page.locator("img.term-picture");
      await expect(pictures).toHaveCount(2);
      const widths = await pictures.evaluateAll((els) => els.map((img) => (img as HTMLImageElement).naturalWidth));
      expect(widths).toEqual([2, 2]);
      await expect(page.locator(".term-picture-missing")).toHaveCount(0);
    });

    test("clicking the missing frame asks Claude Code to redraw at once", async ({ lab, signedIn: page }) => {
      const png = "iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAIAAAD91JpzAAAAEklEQVR4nGP4z8DAAMIg4j8DAB7wA/1vQZA5AAAAAElFTkSuQmCC";
      const python = execFileSync("sh", ["-c", 'readlink -f "$(command -v python3)"'], { encoding: "utf8" }).trim();
      const bin = join(lab.dir, "bin");
      mkdirSync(bin, { recursive: true });
      const claude = join(bin, "claude");
      symlinkSync(python, claude);
      const script = join(lab.dir, "click-claude.py");
      writeFileSync(
        script,
        [
          "import os, sys, tty",
          `pic = b"\\x1b_Ga=T,U=1,q=2,f=100,i=88,c=4,r=2;${png}\\x1b\\\\"`,
          'marks = ["\\u0305", "\\u030d", "\\u030e", "\\u0310"]',
          'cells = "".join("\\x1b[38;5;88m" + "".join("\\U0010EEEE" + marks[r] + c for c in marks) + "\\x1b[39m\\r\\n" for r in range(2)).encode()',
          "tty.setraw(0)",
          'os.write(1, b"\\x1b[H\\x1b[2JCLICK-READY\\r\\n")',
          "while True:",
          "    data = os.read(0, 1024)",
          "    if not data: break",
          '    if b"s" in data: os.write(1, b"\\x1b[H\\x1b[2J" + cells + b"MISSING-SHOWN\\r\\n")',
          '    if b"\\x0c" in data: os.write(1, pic + b"\\x1b[H\\x1b[2J" + cells + b"CLICK-REDRAWN\\r\\n")',
        ].join("\n"),
      );
      lab.tmux("respawn-pane", "-k", "-t", "main:0.0", `${claude} -I ${script}`);
      await expect.poll(() => lab.tmux("capture-pane", "-p", "-t", "main:0.0")).toContain("CLICK-READY");
      await open(lab, page);
      await expect.poll(() => shown(page)).toContain("CLICK-READY");
      // Trigger placeholders without image bytes (simulating a missing picture) so no auto-open redraw ran.
      lab.tmux("send-keys", "-t", "main:0.0", "s");
      await expect.poll(() => shown(page)).toContain("MISSING-SHOWN");
      const frame = page.locator("button.term-picture-missing");
      await expect(frame).toHaveCount(1, { timeout: 6000 });
      await frame.click();
      await expect.poll(() => shown(page), { timeout: 4000 }).toContain("CLICK-REDRAWN");
      await expect(frame).toHaveCount(0);
      const picture = page.locator("img.term-picture");
      await expect(picture).toBeVisible();
      await expect.poll(() => picture.evaluate((img: HTMLImageElement) => img.naturalWidth)).toBe(2);
    });
  });
}
