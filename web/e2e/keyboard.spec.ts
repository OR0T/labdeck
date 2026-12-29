// Which terminal takes what is typed when the reader goes from one place to another.
import type { Page } from "@playwright/test";
import { expect, keyHeader, test, type Lab } from "./fixtures";

test.skip(({ viewport }) => (viewport?.width ?? 0) < 900, "wide screens only");

const win = (page: Page, id: number) => page.locator(`.win[data-win-id="${id}"]`);
const field = (page: Page, id: number) => win(page, id).getByLabel("터미널에 바로 입력");
const cursor = (page: Page, id: number) => win(page, id).locator(".term-host").evaluate((host) => (host.classList.contains("current") ? "solid" : "outline"));

interface Place {
  path: string;
  x?: number;
  space?: number;
}

/** The desktop as someone with a mouse has it, with these windows, the last one in front. */
async function desktop(lab: Lab, page: Page, places: Place[], spaces = [""], space = 0) {
  for (const name of ["build", "third"]) lab.tmux("new-session", "-d", "-s", name, "-x", "100", "-y", "30", "/bin/sh");
  await page.addInitScript(() => {
    localStorage.setItem("labdeck.layout", '"desktop"');
    const real = window.matchMedia.bind(window);
    window.matchMedia = (query) => (query === "(pointer: fine)" ? Object.assign(real("all")) : real(query));
  });
  await page.goto(`${lab.url}/api/desk`);
  const windows = places.map((place, n) => ({ id: n + 1, path: place.path, x: place.x ?? 20 + 40 * n, y: 20 + 40 * n, w: 560, h: 420, min: false, full: false, space: place.space ?? 0 }));
  await page.request.put(`${lab.url}/api/desk`, { headers: await keyHeader(page), data: { desk: { windows, next: places.length + 1, spaces, space } } });
  await page.goto(lab.url);
}

/** Types without a click, and tells which of the sessions it came to. */
async function typed(lab: Lab, page: Page, word: string): Promise<string[]> {
  await page.keyboard.type(word);
  const got = () => ["main", "build", "third"].filter((name) => lab.screen(`${name}:0.0`).includes(word));
  await expect.poll(got).not.toEqual([]).catch(() => undefined);
  return got();
}

/** The tabs are a thin edge under the window's bar until the pointer comes to it. */
async function openTabs(page: Page) {
  // Measured once the window has stopped arriving.
  await expect.poll(() => win(page, 1).evaluate((element) => element.getAnimations().length)).toBe(0);
  const edge = (await win(page, 1).locator(".session-tabs").boundingBox())!;
  await page.mouse.move(edge.x + 200, edge.y + 200);
  await page.mouse.move(edge.x + 200, edge.y + 2, { steps: 5 });
  // Down before the pointer goes to one of them: until then the way there leaves the edge.
  await expect.poll(() => page.evaluate(([x, y]) => document.elementFromPoint(x, y)?.closest(".session-tabs") !== null, [edge.x + 200, edge.y + edge.height - 4])).toBe(true);
}

const term = (session: string) => `/s/${session}?view=term`;

test("the window that comes to the front has the keyboard, by its bar, the window menu or as the one over it closes", async ({ lab, signedIn: page }) => {
  await desktop(lab, page, [{ path: term("main"), x: 20 }, { path: term("build"), x: 600 }]);
  await expect(field(page, 2)).toBeFocused();
  expect(await typed(lab, page, "one")).toEqual(["build"]);
  expect(await cursor(page, 2)).toBe("solid");
  expect(await cursor(page, 1)).toBe("outline");

  await win(page, 1).locator(".win-title").click();
  await expect(field(page, 1)).toBeFocused();
  expect(await typed(lab, page, "two")).toEqual(["main"]);
  await expect.poll(() => cursor(page, 1)).toBe("solid");
  await expect.poll(() => cursor(page, 2)).toBe("outline");

  await win(page, 1).getByRole("button", { name: "창 닫기" }).click();
  await expect(win(page, 1)).toHaveCount(0);
  expect(await typed(lab, page, "three")).toEqual(["build"]);
});

test("another desktop's terminal has the keyboard as it is shown, and the one left behind hears nothing", async ({ lab, signedIn: page }) => {
  await desktop(lab, page, [{ path: term("main") }, { path: term("build"), space: 1 }, { path: "/settings", space: 2 }], ["", "", ""], 0);
  await expect(field(page, 1)).toBeFocused();
  await page.keyboard.press("Control+Alt+2");
  await expect(field(page, 2)).toBeFocused();
  expect(await typed(lab, page, "there")).toEqual(["build"]);
  await page.keyboard.press("Control+Alt+1");
  await expect(field(page, 1)).toBeFocused();
  expect(await typed(lab, page, "back")).toEqual(["main"]);
  // A desktop with no terminal: nothing typed there goes to one that cannot be seen.
  await page.keyboard.press("Control+Alt+3");
  await expect(win(page, 3)).toBeVisible();
  await page.keyboard.type("lost");
  await page.getByRole("banner", { name: "메뉴 막대" }).getByRole("group", { name: "데스크톱" }).getByRole("button").nth(1).click();
  expect(await typed(lab, page, "bar")).toEqual(["build"]);
  expect(["main", "build"].filter((name) => lab.screen(`${name}:0.0`).includes("lost"))).toEqual([]);
});

test("the first key after a desktop click reaches the terminal before the next timer", async ({ lab, signedIn: page }) => {
  await page.clock.install();
  await desktop(lab, page, [{ path: term("main") }, { path: "/settings", space: 1 }], ["", ""]);
  await expect(field(page, 1)).toBeFocused();
  await page.keyboard.press("Control+Alt+2");
  await expect(win(page, 2)).toBeVisible();
  const first = page.getByRole("group", { name: "데스크톱" }).getByRole("button").first();
  const box = (await first.boundingBox())!;
  // Hold the deferred focus check until the user has already started typing.
  await page.clock.pauseAt(await page.evaluate(() => Date.now() + 1000));
  await page.mouse.click(box.x + box.width / 2, box.y + box.height / 2);
  await page.keyboard.type("quick");
  await page.clock.resume();
  await expect.poll(() => lab.screen("main:0.0")).toContain("quick");
});

test("another session's tab, and a press beside the terminal, leave the keyboard with the terminal", async ({ lab, signedIn: page }) => {
  await desktop(lab, page, [{ path: term("main") }]);
  await expect(field(page, 1)).toBeFocused();
  await openTabs(page);
  await win(page, 1).getByRole("tab", { name: "build" }).click();
  // The terminal of the tab left behind is seen until the other is there.
  const pane = lab.tmux("display-message", "-p", "-t", "build:0.0", "#{pane_id}").trim();
  await expect(win(page, 1).locator(`[data-testid="terminal"][data-pane="${pane}"]`)).toBeVisible();
  await expect(field(page, 1)).toBeFocused();
  expect(await typed(lab, page, "tab")).toEqual(["build"]);
  await win(page, 1).locator(".win-title").click();
  expect(await typed(lab, page, "title")).toEqual(["build"]);
  await page.locator(".desk-area").click({ position: { x: 900, y: 600 } });
  expect(await typed(lab, page, "wall")).toEqual(["build"]);
});

test("a field, a menu or a dialog keeps the keyboard, and it comes back when they close", async ({ lab, signedIn: page }) => {
  await desktop(lab, page, [{ path: term("main") }]);
  await expect(field(page, 1)).toBeFocused();
  await openTabs(page);
  await win(page, 1).getByRole("button", { name: "새 세션" }).click();
  const name = page.getByRole("dialog", { name: "새 세션" }).getByLabel("이름");
  await expect(name).toBeFocused();
  await page.keyboard.type("named");
  await expect(name).toHaveValue("named");
  await page.keyboard.press("Escape");
  await expect(name).toHaveCount(0);
  expect(await typed(lab, page, "after")).toEqual(["main"]);
  expect(lab.screen("main:0.0")).not.toContain("named");

  const search = page.getByRole("button", { name: "검색", exact: true });
  await search.click();
  await page.keyboard.type("설정");
  await expect(page.getByRole("dialog", { name: "검색" }).getByRole("combobox")).toHaveValue("설정");
  await page.keyboard.press("Escape");
  expect(await typed(lab, page, "again")).toEqual(["main"]);
});

test("the pane tmux has active takes the keyboard of a split window as it comes to the front", async ({ lab, signedIn: page }) => {
  lab.tmux("split-window", "-h", "-t", "main:0", "/bin/sh");
  await desktop(lab, page, [{ path: "/s/main?view=whole", x: 20 }, { path: term("build"), x: 600 }]);
  await expect(field(page, 2)).toBeFocused();
  await win(page, 1).locator(".win-title").click();
  await page.keyboard.type("split");
  await expect.poll(() => lab.screen("main:0.1")).toContain("split");
  expect(lab.screen("main:0.0")).not.toContain("split");
});
