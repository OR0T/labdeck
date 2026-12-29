// Going to a screen and leaving it, over and over, must leave nothing behind: labdeck stays open
// for weeks. What is counted is what the browser says it holds after it has cleared up.
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { Page } from "@playwright/test";
import { append, expect, say, test, type Lab } from "./fixtures";
import { tinyPdf } from "./pdf";

test.skip(({ browserName, isMobile }) => browserName !== "chromium" || Boolean(isMobile), "the browser that can be asked, once");

/** The first rounds fill what is kept on purpose. */
const WARM = 4;
const ROUNDS = 12;

/** Goes to a screen as a link in the page would. */
const go = (page: Page, path: string) =>
  page.evaluate((path) => {
    history.pushState(null, "", path);
    dispatchEvent(new PopStateEvent("popstate"));
  }, path);

/** Each with what opens it from the search on the desktop, if it has a window of its own there. */
const screens: Record<string, (lab: Lab) => { path: string; search?: string; there: (page: Page) => Promise<void> }> = {
  terminal: (lab) => {
    lab.tmux("send-keys", "-t", "main:0.0", "seq 3000", "Enter");
    return { path: "/s/main?view=term", search: "main", there: (page) => expect(page.locator(".term-host[data-renderer]")).toBeVisible() };
  },
  conversation: (lab) => {
    const transcript = lab.claude("main:0.0", { status: "idle" });
    for (let i = 0; i < 40; i++) append(transcript, say.user(`질문 ${i}`), say.assistant(`답변 ${i} \`src/a.ts\`\n\n\`\`\`js\nlet a = ${i};\n\`\`\``));
    return { path: "/s/main?view=chat", there: (page) => expect(page.getByText("답변 39")).toBeVisible() };
  },
  PDF: (lab) => {
    mkdirSync(join(lab.home, "papers"), { recursive: true });
    const path = join(lab.home, "papers", "long.pdf");
    writeFileSync(path, tinyPdf(8));
    return { path: `/papers/view?path=${encodeURIComponent(path)}`, there: (page) => expect(page.locator('[data-testid="page"] canvas[data-drawn]').first()).toBeVisible() };
  },
  files: (lab) => {
    for (let i = 0; i < 60; i++) writeFileSync(join(lab.home, `file-${i}.txt`), "x");
    return { path: `/files?path=${encodeURIComponent(lab.home)}`, search: "파일", there: (page) => expect(page.getByText("file-1.txt")).toBeVisible() };
  },
  machine: () => ({ path: "/machine", search: "서버", there: (page) => expect(page.getByText("CPU").first()).toBeVisible() }),
};

for (const layout of ["classic", "desktop"])
  for (const [name, make] of Object.entries(screens)) {
    if (layout === "desktop" && !["terminal", "files", "machine"].includes(name)) continue;
    test(`${name}, ${layout}: opened and closed many times, nothing is left behind`, async ({ lab, signedIn: page }) => {
      const { path, search, there } = make(lab);
      await page.goto(`${lab.url}/api/desk`);
      await page.evaluate((layout) => localStorage.setItem("labdeck.layout", JSON.stringify(layout)), layout);
      await page.goto(`${lab.url}/settings`);
      const settings = page.getByRole("heading", { name: "설정" }).first();
      await expect(settings).toBeVisible();
      const enter = async () => {
        if (layout === "classic") return go(page, path);
        await page.getByRole("button", { name: "검색", exact: true }).click();
        await page.keyboard.type(search!);
        await page.keyboard.press("Enter");
        await expect(page.getByTestId("window")).toHaveCount(2);
      };
      const leave = async () => {
        if (layout === "classic") return go(page, "/settings");
        await page.locator('.win[data-front="true"]').getByRole("button", { name: "창 닫기" }).click();
        await expect(page.getByTestId("window")).toHaveCount(1);
      };
      const browser = await page.context().newCDPSession(page);
      const held = async () => {
        for (let i = 0; i < 3; i++) {
          await browser.send("HeapProfiler.collectGarbage");
          await page.waitForTimeout(150);
        }
        const { nodes, jsEventListeners } = await browser.send("Memory.getDOMCounters");
        const { usedSize } = await browser.send("Runtime.getHeapUsage");
        return { nodes, listeners: jsEventListeners, heap: usedSize };
      };
      let before = await held();
      for (let round = 0; round < WARM + ROUNDS; round++) {
        if (round === WARM) before = await held();
        await enter();
        await there(page);
        await leave();
        await expect(settings).toBeVisible();
      }
      // Less than one of anything a round; the heap also holds what the test itself asked. What
      // was closed last is let go a second or two after, so it is counted until it is.
      await expect(async () => {
        const after = await held();
        expect(after.nodes - before.nodes).toBeLessThan(ROUNDS);
        expect(after.listeners - before.listeners).toBeLessThan(ROUNDS);
        expect(after.heap - before.heap).toBeLessThan(ROUNDS * 200_000);
      }).toPass({ timeout: 10_000 });
    });
  }
