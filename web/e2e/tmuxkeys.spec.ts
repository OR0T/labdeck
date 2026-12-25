import type { Page } from "@playwright/test";
import { expect, test, type Lab } from "./fixtures";

const tiles = (page: Page) => page.getByTestId("tile");
const tile = (page: Page, pane: string) => page.locator(`[data-testid="tile"][data-pane="${pane}"]`);
const panes = (lab: Lab) => lab.tmux("list-panes", "-t", "main:0", "-F", "#{pane_id}").split("\n");
const activePane = (lab: Lab) => lab.tmux("display-message", "-p", "-t", "main:0", "#{pane_id}");
const mark = (page: Page) => page.getByTestId("tmux-mark");

/** A window of two panes side by side, shown whole, with the keyboard in the left one. */
async function split(lab: Lab, page: Page) {
  lab.tmux("split-window", "-h", "-d", "-t", "main:0", "/bin/sh");
  const [left, right] = panes(lab);
  await page.goto(`${lab.url}/s/main?view=whole`);
  await expect(tiles(page)).toHaveCount(2);
  await tile(page, left).locator(".xterm-screen").click();
  await expect(tile(page, left)).toHaveAttribute("data-active", "true");
  return { left, right };
}

test("tmux's own keys split the window, and the new pane has the keyboard", async ({ lab, signedIn: page }) => {
  const { left, right } = await split(lab, page);
  await page.keyboard.press("Control+b");
  await expect(mark(page)).toContainText("tmux");
  await page.keyboard.press('"');
  await expect(tiles(page)).toHaveCount(3);
  await expect(mark(page)).toHaveCount(0);
  // Nothing of the two keys was typed into the pane.
  expect(lab.screen(left)).not.toContain('"');

  const made = panes(lab).find((id) => id !== left && id !== right)!;
  await expect(tile(page, made)).toHaveAttribute("data-active", "true");
  await page.keyboard.type("echo new-$((5+5))");
  await page.keyboard.press("Enter");
  await expect(tile(page, made)).toContainText("new-10");

  // Escape calls the prefix off, and the next key is typed as usual.
  await page.keyboard.press("Control+b");
  await page.keyboard.press("Escape");
  await expect(mark(page)).toHaveCount(0);
  await page.keyboard.type("echo x-$((6+6))");
  await page.keyboard.press("Enter");
  await expect(tile(page, made)).toContainText("x-12");
  await expect(tiles(page)).toHaveCount(3);
});

test("the prefix and q put a number on every pane, and a digit or a tap picks one", async ({ lab, signedIn: page }) => {
  const { left, right } = await split(lab, page);
  const numbers = page.getByTestId("pane-number");
  await page.keyboard.press("Control+b");
  await page.keyboard.press("q");
  await expect(numbers).toHaveCount(2);
  await expect(tile(page, right).getByTestId("pane-number")).toHaveText("1");
  await page.keyboard.press("1");
  await expect(numbers).toHaveCount(0);
  await expect(tile(page, right)).toHaveAttribute("data-active", "true");
  await expect.poll(() => activePane(lab)).toBe(right);
  // The digit picked a pane and was not typed.
  await page.keyboard.type("echo in-right-$((1+2))");
  await page.keyboard.press("Enter");
  await expect(tile(page, right)).toContainText("in-right-3");
  expect(lab.screen(right)).not.toContain("1echo");

  await page.keyboard.press("Control+b");
  await page.keyboard.press("q");
  await tile(page, left).getByTestId("pane-number").click();
  await expect(tile(page, left)).toHaveAttribute("data-active", "true");
  await expect.poll(() => activePane(lab)).toBe(left);

  // Left alone, the numbers go away by themselves.
  await page.keyboard.press("Control+b");
  await page.keyboard.press("q");
  await expect(numbers).toHaveCount(2);
  await expect(numbers).toHaveCount(0, { timeout: 6000 });
});

test("closing a pane asks first, and the session list is tmux's detach", async ({ lab, signedIn: page }) => {
  const { left, right } = await split(lab, page);
  await page.keyboard.press("Control+b");
  await page.keyboard.press("x");
  const dialog = page.getByRole("dialog");
  await expect(dialog).toContainText("kill-pane");
  expect(panes(lab)).toHaveLength(2);
  await dialog.getByRole("button", { name: "실행" }).click();
  await expect.poll(() => panes(lab)).toEqual([right]);
  expect(left).not.toBe(right);

  await page.goto(`${lab.url}/s/main?view=term`);
  await expect(page.getByTestId("terminal")).toHaveAttribute("data-cols", /\d+/);
  await page.locator(".xterm-screen").click();
  // What needs a screen of tmux's own says so and changes nothing.
  await page.keyboard.press("Control+b");
  await page.keyboard.press("[");
  await expect(mark(page)).toContainText("copy-mode");
  expect(lab.tmux("display-message", "-p", "-t", "main:0", "#{pane_in_mode}")).toBe("0");
  await page.keyboard.press("Control+b");
  await page.keyboard.press("d");
  await expect(page).toHaveURL(/\/sessions$/);
});

test("from one pane, a split shows the whole window, and a new window is followed", async ({ lab, signedIn: page }) => {
  await page.goto(`${lab.url}/s/main?view=term`);
  await expect(page.getByTestId("terminal")).toHaveAttribute("data-cols", /\d+/);
  // Without a hardware keyboard: the button, then the character from the line below.
  await page.getByRole("button", { name: "tmux 단축키" }).click();
  await expect(mark(page)).toContainText("tmux");
  await page.getByLabel("명령 입력").pressSequentially("%");
  await expect(tiles(page)).toHaveCount(2);
  await expect(page.getByLabel("명령 입력")).toHaveValue("");

  await tiles(page).first().locator(".xterm-screen").click();
  await page.keyboard.press("Control+b");
  await page.keyboard.press("c");
  await expect(page.getByTestId("terminal")).toBeVisible();
  await expect.poll(() => lab.tmux("list-windows", "-t", "main", "-F", "#{window_active}")).toBe("0\n1");
  const made = lab.tmux("display-message", "-p", "-t", "main", "#{pane_id}");
  await expect(page.getByTestId("terminal")).toHaveAttribute("data-pane", made);
});

/** The cursor of a pane as its terminal has it: "block", "none" (a block blinked off) or "outline". */
const cursorOf = (page: Page, pane: string) =>
  tile(page, pane).locator(".term-host").evaluate((host) => (host as HTMLElement & { labdeckView(): { cursor: string } }).labdeckView().cursor);

/**
 * Whether a pane's cursor blinks. The DOM renderer's blinks by CSS; WebGL draws the cursor itself,
 * and it is seen going off and on again within a blink and a half.
 */
async function blinks(page: Page, pane: string): Promise<boolean> {
  const host = tile(page, pane).locator(".term-host");
  if ((await host.getAttribute("data-renderer")) === "dom") {
    // Found and read in one go: a cursor drawn anew in between leaves one that is off the page.
    let name: string | null = null;
    await expect.poll(async () => (name = await host.evaluate((host) => { const cursor = host.querySelector(".xterm-cursor"); return cursor && getComputedStyle(cursor).animationName; }))).toBeTruthy();
    return name !== "none";
  }
  const seen = new Set<string>();
  for (let n = 0; n < 14; n++) {
    seen.add(await cursorOf(page, pane));
    await page.waitForTimeout(100);
  }
  return seen.has("block") && seen.has("none");
}

/** "block" for the solid cursor of the pane with the keys, whether lit or blinked off. */
const shape = async (page: Page, pane: string) => ((await cursorOf(page, pane)) === "outline" ? "outline" : "block");

for (const each of ["dom", "webgl"] as const) {
  test.describe(`${each} renderer`, () => {
    test.beforeEach(async ({ page }) => {
      await page.addInitScript((each) => localStorage.setItem("labdeck.terminal-renderer", each), each);
    });

    test("the cursor blinks in the pane the keys go to, and only there", async ({ lab, signedIn: page }) => {
      const { left, right } = await split(lab, page);
      await expect(tile(page, left).locator(".term-host")).toHaveAttribute("data-renderer", each);
      await expect.poll(() => blinks(page, left)).toBe(true);
      expect(await shape(page, left)).toBe("block");
      await expect.poll(() => blinks(page, right)).toBe(false);
      expect(await shape(page, right)).toBe("outline");

      // Picked with tmux's own keys, the blinking goes along.
      await page.keyboard.press("Control+b");
      await page.keyboard.press("q");
      await expect(page.getByTestId("pane-number")).toHaveCount(2);
      await page.keyboard.press("1");
      await expect.poll(() => blinks(page, right)).toBe(true);
      expect(await shape(page, left)).toBe("outline");
      await expect.poll(() => blinks(page, left)).toBe(false);

      // Typing in the line below does not take the pane's place away.
      await page.getByLabel("명령 입력").click();
      await expect.poll(() => blinks(page, right)).toBe(true);

      // A pane shown alone is the one the keys go to.
      await page.goto(`${lab.url}/s/main?view=term`);
      await expect(page.getByTestId("terminal")).toHaveAttribute("data-cols", /\d+/);
      const host = page.locator(".term-host");
      if (each === "dom") {
        await expect.poll(() => host.locator(".xterm-cursor").evaluate((element) => getComputedStyle(element).animationName !== "none")).toBe(true);
      } else {
        const seen = new Set<string>();
        for (let n = 0; n < 14; n++) {
          seen.add(await host.evaluate((host) => (host as HTMLElement & { labdeckView(): { cursor: string } }).labdeckView().cursor));
          await page.waitForTimeout(100);
        }
        expect([...seen].sort()).toEqual(["block", "none"]);
      }
    });

    test("the cursor stays still for someone who asked for less motion", async ({ lab, signedIn: page }) => {
      await page.emulateMedia({ reducedMotion: "reduce" });
      const { left } = await split(lab, page);
      await expect(tile(page, left).locator(".term-host")).toHaveAttribute("data-renderer", each);
      expect(await shape(page, left)).toBe("block");
      // The cursor is drawn anew now and then; it is read once it is there.
      expect(await blinks(page, left)).toBe(false);
    });
  });
}

test("the line between two panes is dragged, and tmux gives the panes those sizes", async ({ lab, signedIn: page }) => {
  const { left, right } = await split(lab, page);
  const width = (pane: string) => Number(lab.tmux("display-message", "-p", "-t", pane, "#{pane_width}"));
  const line = page.getByRole("separator", { name: "칸 크기 바꾸기" });
  await expect(line).toHaveCount(1);
  await expect(line).toHaveAttribute("aria-orientation", "vertical");
  const cell = await page.locator(".tiles-space").evaluate((space) => parseFloat(getComputedStyle(space).getPropertyValue("--cell-w")));
  expect(cell).toBeGreaterThan(0);
  // tmux settles on the window's size a moment after the screen is up.
  await expect.poll(async () => width(left) + width(right) + 1 - Number(await page.getByTestId("tiles").getAttribute("data-cols"))).toBe(0);
  await expect(line).toHaveCount(1);
  const [before, beside] = [width(left), width(right)];
  const grip = (await line.boundingBox())!;
  const [x, y] = [grip.x + grip.width / 2, grip.y + grip.height / 2];
  await page.mouse.move(x, y);
  await page.mouse.down();
  await page.mouse.move(x - 10 * cell, y, { steps: 4 });
  await page.mouse.up();
  await expect.poll(() => width(left)).toBe(before - 10);
  expect(width(right)).toBe(beside + 10);
  // The tile beside it starts where tmux now has it.
  await expect.poll(async () => Math.round(((await tile(page, right).boundingBox())!.x - (await tile(page, left).boundingBox())!.x) / cell)).toBe(before - 10 + 1);
});
