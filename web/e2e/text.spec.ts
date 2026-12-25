// The viewers of the text files a chip designer's tools make.

import { appendFileSync, mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { gzipSync } from "node:zlib";
import { expect, test, type Lab } from "./fixtures";

function file(lab: Lab, name: string, content: string | Buffer): string {
  const root = join(lab.dir, "work");
  mkdirSync(root, { recursive: true });
  writeFileSync(join(root, name), content);
  return join(root, name);
}

const view = (lab: Lab, path: string) => `${lab.url}/files/view?path=${encodeURIComponent(path)}`;

function innovus(): string {
  const lines = ["@(#)CDS: Innovus v21.10 (64bit)", "<CMD> init_design"];
  for (let n = 0; n < 4000; n++) {
    if (n % 1000 === 500) lines.push(`**ERROR: (IMPSP-${n}):\tSite 'core' is not in the floorplan`);
    else if (n % 400 === 7) lines.push(`**WARN: (IMPEXT-${n}):\tProcess node is not set.`);
    else lines.push(`Placing cell ${n}: \x1b[32mok\x1b[0m, 0 errors so far in this long enough line to need wrapping on a phone screen`);
  }
  lines.push("*** Message Summary: 10 warning(s), 4 error(s)", "Total errors = 0");
  return lines.join("\n") + "\n";
}

test("a log is counted, walked from error to error, filtered, searched and followed", async ({ lab, signedIn: page }) => {
  const path = file(lab, "run.out", innovus());
  await page.goto(view(lab, path));
  const text = page.getByTestId("file-text");
  await expect(text).toContainText("Total errors = 0");
  await expect(page.getByRole("button", { name: "Error 4" })).toBeVisible();
  await expect(page.getByRole("button", { name: "Warning 10" })).toBeVisible();
  expect(await text.innerText()).not.toContain("\x1b");
  expect(await text.innerText()).not.toContain("[32m");

  await page.getByRole("button", { name: "Error 4" }).click();
  await page.getByRole("button", { name: "이전", exact: true }).click();
  await expect(page.locator(".tx-hit")).toContainText("IMPSP-3500");
  await page.getByRole("button", { name: "이전", exact: true }).click();
  await expect(page.locator(".tx-hit")).toContainText("IMPSP-2500");
  await page.getByRole("button", { name: "다음", exact: true }).click();
  await expect(page.locator(".tx-hit")).toContainText("IMPSP-3500");

  await page.getByRole("button", { name: "해당 줄만" }).click();
  await expect(text.locator(".tx-row")).toHaveCount(4);
  // Another choice changes which lines are kept.
  await page.getByRole("button", { name: "Warning 10" }).click();
  await expect(text.locator(".tx-row")).toHaveCount(10);
  await page.getByRole("button", { name: "Warning 10" }).click();
  await expect(text.locator(".tx-row")).toHaveCount(14);
  await page.getByRole("button", { name: "Error 4" }).click();
  await expect(text.locator(".tx-row")).toHaveCount(4);
  await page.getByRole("button", { name: "해당 줄만" }).click();
  await expect(text).toContainText("Total errors = 0");

  await page.getByRole("searchbox", { name: "찾기" }).fill("impsp-1500");
  await page.getByRole("searchbox", { name: "찾기" }).press("Enter");
  await expect(page.locator(".tx-hit")).toContainText("IMPSP-1500");
  await expect(page.getByText("1건")).toBeVisible();

  await page.getByRole("textbox", { name: "줄 번호" }).fill("10");
  await page.getByRole("button", { name: "이동" }).click();
  await expect(page.locator(".tx-hit .tx-no")).toHaveAttribute("data-n", "10");

  // Looking elsewhere stopped the following.
  await expect(page.getByRole("button", { name: "따라가기" })).toHaveAttribute("aria-pressed", "false");
  await page.getByRole("button", { name: "따라가기" }).click();
  await expect(text).toContainText("Total errors = 0");
  appendFileSync(path, "**ERROR: (LATE-1):\tone more\n");
  await expect(text).toContainText("LATE-1");
  await expect(page.getByRole("button", { name: /^Error 5/ })).toBeVisible();

  // Written anew: shown from the new end, and said so.
  writeFileSync(path, "Innovus restarted\nsecond line\n");
  await expect(text).toContainText("Innovus restarted");
  await expect(text).not.toContainText("LATE-1");
  await expect(page.getByRole("status")).toContainText("새로 쓰여");
  await page.screenshot({ path: test.info().outputPath("rotated.png") });
});

test("a netlist lists its subcircuits and jumps to one", async ({ lab, signedIn: page }, testInfo) => {
  let text = "* library of cells\n";
  for (let n = 0; n < 700; n++) text += `.SUBCKT CELL_${n} A Y VDD VSS $ pins\n+ W=1.5u L=60n\nM1 Y A VSS VSS nch\n.ENDS\n`;
  await page.goto(view(lab, file(lab, "cells.cdl.gz", gzipSync(text))));
  if (testInfo.project.name === "phone") await page.getByRole("button", { name: "목록" }).click();
  const list = page.getByRole("complementary", { name: "목록" });
  await list.getByRole("searchbox").fill("CELL_654");
  await list.getByRole("button", { name: /CELL_654/ }).click();
  await expect(page.locator(".tx-hit")).toContainText(".SUBCKT CELL_654");
  await expect(page.locator(".tx-hit .tok-kw")).toContainText(".SUBCKT");
});

test("a table of numbers is a table and a plot", async ({ lab, signedIn: page }) => {
  let text = "# Id-Vg sweep\n# vg id ig\n";
  for (let n = 0; n <= 2000; n++) text += `${(n / 1000).toFixed(3)}D0  ${(1e-12 * 10 ** (n / 300)).toExponential(4)}  ${(2e-15 + n * 1e-18).toExponential(4)}\n`;
  await page.goto(view(lab, file(lab, "idvg.dat", text)));
  const rows = page.getByTestId("file-text");
  await expect(rows).toContainText("0.001D0");
  await expect(page.locator(".tx-head")).toContainText("vg");
  await page.screenshot({ path: test.info().outputPath("table.png") });
  await page.getByRole("button", { name: "그래프" }).click();
  await page.getByRole("button", { name: "세로 로그" }).click();
  await expect(page.getByRole("status")).toContainText("2,001줄");
  const canvas = page.getByRole("img", { name: "id 그래프" });
  await expect(canvas).toBeVisible();
  // Something was drawn.
  await expect
    .poll(() => canvas.evaluate((el: HTMLCanvasElement) => el.getContext("2d")!.getImageData(0, 0, el.width, el.height).data.filter((v, i) => i % 4 === 3 && v > 0).length))
    .toBeGreaterThan(1000);
  await page.screenshot({ path: test.info().outputPath("plot.png") });
});

test("JSON folds and is searched, JSON Lines opens a record", async ({ lab, signedIn: page }) => {
  const value = { design: "top", cells: Array.from({ length: 500 }, (_, i) => ({ name: `U${i}`, area: i * 0.5 })) };
  await page.goto(view(lab, file(lab, "report.json", JSON.stringify(value, null, 1))));
  await expect(page.getByRole("treeitem", { name: /design/ })).toContainText('"top"');
  await page.getByRole("searchbox", { name: "찾기" }).fill("U437");
  await page.getByRole("searchbox", { name: "찾기" }).press("Enter");
  await expect(page.locator(".tx-node.tx-hit")).toContainText("U437");
  await page.screenshot({ path: test.info().outputPath("json.png") });

  const records = Array.from({ length: 50 }, (_, i) => JSON.stringify({ step: i, note: "x".repeat(6000) })).join("\n") + "\n";
  await page.goto(view(lab, file(lab, "events.jsonl", records)));
  await page.getByTestId("file-text").locator(".tx-row").nth(2).click();
  await expect(page.getByRole("region", { name: "3번째 줄" }).getByRole("treeitem", { name: /step/ })).toContainText("2");
  await page.screenshot({ path: test.info().outputPath("jsonl.png") });

  // And from the keyboard.
  const row = page.getByTestId("file-text").locator(".tx-row").nth(4);
  await expect(row).toHaveAttribute("tabindex", "0");
  await row.focus();
  await page.keyboard.press("Enter");
  await expect(page.getByRole("region", { name: "5번째 줄" })).toBeVisible();
});

test("a small source file still opens in the editor's pane", async ({ lab, signedIn: page }) => {
  await page.goto(view(lab, file(lab, "flow.py", "def run():\n    raise ValueError('x')\n")));
  await expect(page.getByTestId("file-text")).toContainText("def run():");
  await expect(page.getByRole("button", { name: "편집" })).toBeEnabled();
});

test("a small log can be edited and goes back to its lines", async ({ lab, signedIn: page }) => {
  await page.goto(view(lab, file(lab, "a.log", "one\ntwo\n")));
  await page.getByRole("button", { name: "편집" }).click();
  await expect(page.getByRole("textbox", { name: "편집 중" })).toHaveValue("one\ntwo\n");
  await page.getByRole("button", { name: "변경 취소" }).click();
  await expect(page.getByRole("button", { name: "따라가기" })).toBeVisible();
});

test("reading from the middle of a long log stays there", async ({ lab, signedIn: page }) => {
  const text = Array.from({ length: 30_000 }, (_, n) => `row ${n + 1}`).join("\n") + "\n";
  await page.goto(view(lab, file(lab, "long.log", text)));
  const lines = page.getByTestId("file-text");
  await expect(lines).toContainText("row 30000");
  await page.getByRole("textbox", { name: "줄 번호" }).fill("5000");
  await page.getByRole("button", { name: "이동" }).click();
  await expect(page.locator(".tx-hit")).toContainText("row 5000");
  // Flicked to the bottom of what is held: more comes, and the view does not run to the file's end.
  await lines.evaluate((el) => (el.scrollTop = el.scrollHeight));
  await page.waitForTimeout(800);
  const top = await lines.evaluate((el) => {
    const edge = el.getBoundingClientRect().top;
    const row = [...el.querySelectorAll<HTMLElement>(".tx-row")].find((r) => r.getBoundingClientRect().bottom > edge)!;
    return Number(row.querySelector<HTMLElement>(".tx-no")!.dataset.n);
  });
  expect(top).toBeGreaterThan(5000);
  expect(top).toBeLessThan(9000);
});

test("quick look shows the same viewer", async ({ lab, signedIn: page }, testInfo) => {
  test.skip(testInfo.project.name === "phone", "quick look is opened by the keyboard");
  const path = file(lab, "q.log", "**ERROR: (A-1): x\n");
  await page.goto(`${lab.url}/files?path=${encodeURIComponent(join(path, ".."))}`);
  await page.getByTestId("file-row").first().click();
  await page.keyboard.press(" ");
  const dialog = page.getByRole("dialog");
  await expect(dialog.getByTestId("file-text")).toContainText("A-1");
  await expect(dialog.getByRole("button", { name: "Error 1" })).toBeVisible();
});

test("the position slider stands at the end when the end of the file shows", async ({ lab, signedIn: page }) => {
  const text = Array.from({ length: 300 }, (_, n) => `row ${n + 1}`).join("\n") + "\n";
  await page.goto(view(lab, file(lab, "tail.log", text)));
  const lines = page.getByTestId("file-text");
  const slider = page.getByRole("slider", { name: "파일 안의 위치" });
  await expect(lines).toContainText("row 300");
  await expect(slider).toHaveValue("1000");
  await page.getByRole("button", { name: "맨 위" }).click();
  await expect(slider).toHaveValue("0");
  await page.getByRole("button", { name: "맨 아래" }).click();
  await expect(slider).toHaveValue("1000");
  // Scrolled up a little, it is the place of the first line in view again.
  await lines.evaluate((el) => (el.scrollTop -= el.clientHeight));
  await expect(slider).not.toHaveValue("1000");
  // Dragged to its end, it shows the end and stays there.
  await page.getByRole("button", { name: "맨 위" }).click();
  await expect(slider).toHaveValue("0");
  await slider.fill("1000");
  await expect(lines).toContainText("row 300");
  await expect(slider).toHaveValue("1000");
});
