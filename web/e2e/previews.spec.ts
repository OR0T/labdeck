// The read-only previews of archives, arrays, notebooks and check results.

import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { expect, test, type Lab } from "./fixtures";
import { zip } from "./office-files";

type Page = import("@playwright/test").Page;

const view = (lab: Lab, path: string) => `${lab.url}/files/view?path=${encodeURIComponent(path)}`;

function file(lab: Lab, name: string, content: string | Buffer): string {
  const root = join(lab.dir, "work");
  mkdirSync(root, { recursive: true });
  writeFileSync(join(root, name), content);
  return join(root, name);
}

/** The page itself never scrolls sideways; and pictures for a person, when PREVIEW_SHOTS names a
 *  folder: on the phone as it is, and as a desktop window from the tablet's run. */
async function look(page: Page, name: string) {
  expect(await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth)).toBeLessThanOrEqual(0);
  const folder = process.env.PREVIEW_SHOTS;
  if (!folder) return;
  const phone = test.info().project.name === "phone";
  const before = page.viewportSize()!;
  if (!phone) await page.setViewportSize({ width: 1440, height: 900 });
  const at = phone ? "phone" : "desktop";
  await page.screenshot({ path: join(folder, `${name}-${at}.png`) });
  await page.evaluate(() => (document.documentElement.dataset.theme = "night"));
  await page.screenshot({ path: join(folder, `${name}-${at}-dark.png`) });
  await page.evaluate(() => delete document.documentElement.dataset.theme);
  if (!phone) await page.setViewportSize(before);
}

test("a zip is listed as folders that open and close", async ({ lab, signedIn: page }) => {
  const path = file(
    lab,
    "made-up.zip",
    zip({ "project/readme.txt": "hello", "project/src/a_rather_long_name_of_a_source_file_that_has_to_wrap_on_a_phone.py": "x".repeat(5000), "../outside": "no" }),
  );
  await page.goto(view(lab, path));
  await expect(page.getByText("항목 3개 · 풀었을 때 4.9 KB")).toBeVisible();
  const list = page.getByLabel("압축 파일 목록");
  await expect(list).toContainText("readme.txt");
  await expect(list).toContainText("../");
  await look(page, "archive");
  const folder = list.getByRole("button", { name: "src/" });
  await folder.focus();
  await page.keyboard.press("Enter");
  await expect(folder).toHaveAttribute("aria-expanded", "false");
  await expect(list).not.toContainText("a_rather_long_name");
  await folder.click();
  await expect(list).toContainText("a_rather_long_name");
});

test("a broken archive says so", async ({ lab, signedIn: page }) => {
  await page.goto(view(lab, file(lab, "broken.zip", "PK\x03\x04 and no more")));
  await expect(page.getByRole("alert")).toHaveText("파일이 손상되었거나 형식이 맞지 않습니다.");
});

/** A .npy of the given type and shape. */
function npy(descr: string, shape: string, values: Buffer): Buffer {
  const header = Buffer.from(`{'descr': '${descr}', 'fortran_order': False, 'shape': ${shape}, }\n`);
  return Buffer.concat([Buffer.from([0x93, 0x4e, 0x55, 0x4d, 0x50, 0x59, 1, 0, header.length & 255, header.length >> 8]), header, values]);
}

test("the arrays of a .npz are chosen and shown as a table that scrolls in its box", async ({ lab, signedIn: page }) => {
  const values = Buffer.alloc(3 * 200 * 80 * 8);
  for (let i = 0; i < 3 * 200 * 80; i++) values.writeDoubleLE(i / 7, i * 8);
  const path = file(lab, "made-up.npz", zip({ "weights.npy": npy("<f8", "(3, 200, 80)", values), "who.npy": npy("|O", "(2,)", Buffer.from("pickle")) }));
  await page.goto(view(lab, path));
  await expect(page.getByText("첫 2차원 조각 [0, :, :] · 200행 × 80열 가운데 처음 100행 × 50열")).toBeVisible();
  await expect(page.getByRole("cell", { name: "0.14285714285714285" })).toBeVisible();
  const box = page.getByLabel("배열 값");
  expect(await box.evaluate((el) => el.scrollWidth > el.clientWidth)).toBe(true);
  await look(page, "npz");
  await page.getByRole("combobox", { name: "배열 고르기" }).selectOption({ index: 1 });
  await expect(page.getByText("객체(object) 배열은 값을 보여 줄 수 없습니다")).toBeVisible();
});

const PIXEL = "iVBORw0KGgoAAAANSUhEUgAAABAAAAAKCAIAAAAy3EnLAAAAFElEQVR4nGPQK91GEmIY1TA0NQAAFRzXodhisdIAAAAASUVORK5CYII=";

test("a notebook shows its cells and outputs without running or inlining anything", async ({ lab, signedIn: page }) => {
  const notebook = {
    nbformat: 4,
    metadata: { language_info: { file_extension: ".py" } },
    cells: [
      { cell_type: "markdown", source: ["# Made-up study\n", "<img src=x onerror=\"document.title='ran'\">"] },
      {
        cell_type: "code",
        execution_count: 7,
        source: "import made_up\nprint('a very long line ' * 20)",
        outputs: [
          { output_type: "stream", name: "stdout", text: ["\u001b[32mgreen\u001b[0m words\n"] },
          { output_type: "display_data", data: { "image/png": PIXEL } },
          { output_type: "display_data", data: { "text/html": "<b id='inside'>framed</b><script>parent.document.title='ran'</script>" } },
          { output_type: "error", ename: "ValueError", evalue: "no", traceback: ["\u001b[31mValueError\u001b[0m: no"] },
        ],
      },
    ],
  };
  await page.goto(view(lab, file(lab, "study.ipynb", JSON.stringify(notebook))));
  await expect(page.getByRole("heading", { name: "Made-up study" })).toBeVisible();
  await expect(page.getByText("[7]")).toBeVisible();
  await expect(page.getByText("green words")).toBeVisible();
  await expect(page.locator(".nb-picture")).toHaveJSProperty("naturalWidth", 16);
  await expect(page.frameLocator(".nb-frame").locator("#inside")).toHaveText("framed");
  await expect(page.locator("#inside")).toHaveCount(0);
  await expect(page.getByText("ValueError: no")).toBeVisible();
  await expect(page).not.toHaveTitle("ran");
  await look(page, "notebook");
  await page.getByRole("button", { name: "원문" }).click();
  await expect(page.locator(".nb-cells")).toHaveCount(0);
  await page.getByRole("button", { name: "노트북 보기" }).click();
  await expect(page.locator(".nb-cells")).toBeVisible();
});

test("a broken notebook opens in the text viewer", async ({ lab, signedIn: page }) => {
  await page.goto(view(lab, file(lab, "broken.ipynb", '{"nbformat": 4, "cells": [')));
  await expect(page.locator(".nb-cells")).toHaveCount(0);
  await expect(page.locator("body")).toContainText('"nbformat": 4');
});

/** A made-up DRC summary with `clean` rules that found nothing before those that did. */
function drc(rules: [string, number][], total: number): string {
  return [
    "=================================================================================",
    "=== CALIBRE::DRC-H SUMMARY REPORT",
    "===",
    "--------------------------------------------------------------------------------",
    "--- RULECHECK RESULTS STATISTICS",
    "---",
    ...rules.map(([name, n]) => `RULECHECK ${name} ........ TOTAL Result Count = ${n} (${n})`),
    "--------------------------------------------------------------------------------",
    "--- SUMMARY",
    "---",
    `TOTAL DRC RuleChecks Executed:   ${rules.length}`,
    `TOTAL DRC Results Generated:     ${total} (${total})`,
    "",
  ].join("\n");
}

test("a DRC summary says it failed, lists the rules and leads to their lines", async ({ lab, signedIn: page }) => {
  const clean: [string, number][] = Array.from({ length: 300 }, (_, i) => [`CLEAN.${i}`, 0]);
  const path = file(lab, "made-up.drc.summary", drc([...clean, ["M1.W.1", 2], ["VIA1.ENCLOSURE.WITH.A.VERY.LONG.RULE.NAME.THAT.WRAPS.ON.A.PHONE.1", 40]], 42));
  await page.goto(view(lab, path));
  await expect(page.getByRole("status").filter({ hasText: "실패" })).toContainText("위반 42건");
  const items = page.locator(".rep-item");
  await expect(items).toHaveCount(2);
  await expect(items.nth(0)).toContainText("VIA1");
  await look(page, "drc");
  await items.filter({ hasText: "M1.W.1" }).focus();
  await page.keyboard.press("Enter");
  await expect(page.locator(".tx-hit")).toContainText("RULECHECK M1.W.1");
  await page.getByRole("button", { name: "요약 보기" }).click();
  await expect(items).toHaveCount(2);
  await page.getByRole("button", { name: "원문", exact: true }).click();
  await expect(page.getByTestId("file-text")).toContainText("TOTAL DRC Results Generated");
});

test("a clean DRC summary passes and a Netgen result without its final line is unknown", async ({ lab, signedIn: page }) => {
  await page.goto(view(lab, file(lab, "clean.sum", drc([["M1.W.1", 0]], 0))));
  await expect(page.getByRole("status")).toContainText("통과");
  await look(page, "drc-pass");
  const netgen = "Subcircuit summary:\nCircuit 1: inv |Circuit 2: inv\nNetlists match uniquely.\n";
  await page.goto(view(lab, file(lab, "comp.out", netgen)));
  await expect(page.getByRole("status")).toContainText("통과 여부를 알 수 없음");
});

test("an LVS report and a lyrdb show their failures", async ({ lab, signedIn: page }) => {
  const stars = "*".repeat(74);
  const lvs = [
    "##          C A L I B R E    S Y S T E M        ##",
    "##             L V S   R E P O R T              ##",
    "", stars, "                      OVERALL COMPARISON RESULTS", stars,
    "                                #     INCORRECT     #",
    stars, "                         INCORRECT NETS", "DISC#  LAYOUT NAME          SOURCE NAME", stars,
    "  1    Net 5 (1.200,3.400)                              a_long_made_up_net_name_of_the_source_netlist",
    "",
  ].join("\n");
  await page.goto(view(lab, file(lab, "made_up.lvs.rep", lvs)));
  await expect(page.getByRole("status")).toContainText("실패INCORRECT");
  await expect(page.locator(".rep-item")).toContainText("INCORRECT NETS #1");
  await look(page, "lvs");
  const lyrdb = "<?xml version=\"1.0\"?><report-database><categories><category><name>M1.W</name><description>width below 0.1</description></category></categories><items><item><category>'M1.W'</category></item></items></report-database>";
  await page.goto(view(lab, file(lab, "made-up.lyrdb", lyrdb)));
  await expect(page.getByRole("status")).toContainText("위반 1건");
  await expect(page.locator(".rep-item")).toContainText("width below 0.1");
  await look(page, "lyrdb");
});

test("Quick Look shows a preview", async ({ lab, signedIn: page }, info) => {
  file(lab, "made-up.zip", zip({ "inside.txt": "hello" }));
  await page.goto(`${lab.url}/files?path=${encodeURIComponent(join(lab.dir, "work"))}`);
  const row = page.getByText("made-up.zip").first();
  // A tap opens on a phone, so the row is chosen with the keys.
  if (info.project.name === "phone") return test.skip();
  await row.click();
  await page.keyboard.press("Space");
  const look = page.getByRole("dialog");
  await expect(look.getByLabel("압축 파일 목록")).toContainText("inside.txt");
});
