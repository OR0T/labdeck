import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { expect, test, type Lab } from "./fixtures";
import { docx, emfDocx, hwpx, pptx, wideXlsx, xlsx } from "./office-files";

const view = (lab: Lab, path: string) => `${lab.url}/files/view?path=${encodeURIComponent(path)}`;

function files(lab: Lab): string {
  const root = join(lab.dir, "office");
  mkdirSync(root, { recursive: true });
  return root;
}

/** Pictures for a person to look at, when OFFICE_SHOTS names a folder. */
async function look(page: import("@playwright/test").Page, name: string) {
  const folder = process.env.OFFICE_SHOTS;
  if (!folder) return;
  const project = test.info().project.name;
  await page.screenshot({ path: join(folder, `${name}-${project}.png`) });
  await page.evaluate(() => (document.documentElement.dataset.theme = "night"));
  await page.screenshot({ path: join(folder, `${name}-${project}-night.png`) });
  await page.evaluate(() => delete document.documentElement.dataset.theme);
}

test("a Word document reads with its headings, table, note and pages", async ({ lab, signedIn: page }) => {
  const path = join(files(lab), "report.docx");
  writeFileSync(path, docx());
  const asked: string[] = [];
  page.on("request", (request) => asked.push(request.url()));
  await page.goto(view(lab, path));
  await expect(page.getByRole("heading", { name: "분기 보고서" })).toBeVisible();
  await expect(page.locator(".office-page")).toHaveCount(2);
  await expect(page.getByRole("cell", { name: "merged across two" })).toHaveAttribute("colspan", "2");
  await expect(page.getByText("Measured on the post-layout netlist.")).toBeAttached();
  await expect(page.locator(".office-picture")).toHaveJSProperty("naturalWidth", 16);
  await expect(page.getByRole("link", { name: "link" })).toHaveAttribute("rel", "noopener noreferrer");
  await expect(page.locator(".office-mark")).toContainText("표시하지 않음");
  expect(asked.filter((url) => !url.startsWith(lab.url) && !url.startsWith("data:") && !url.startsWith("blob:"))).toEqual([]);
  await look(page, "docx");
});

test("an EMF picture is drawn, its own bitmap included", async ({ lab, signedIn: page }) => {
  const path = join(files(lab), "figure.docx");
  writeFileSync(path, emfDocx());
  await page.goto(view(lab, path));
  const picture = page.locator(".office-picture");
  await expect(picture).toBeVisible();
  // The only thing in the SVG is a red `data:` bitmap, so this reads it from the screen.
  await expect
    .poll(() =>
      picture.evaluate((img: HTMLImageElement) => {
        const canvas = document.createElement("canvas");
        canvas.width = canvas.height = 10;
        const context = canvas.getContext("2d")!;
        context.drawImage(img, 0, 0, 10, 10);
        return [...context.getImageData(5, 5, 1, 1).data].join();
      }),
    )
    .toBe("255,0,0,255");
});

test("a Hangul document reads with its outline, table and equation", async ({ lab, signedIn: page }) => {
  const path = join(files(lab), "plan.hwpx");
  writeFileSync(path, hwpx());
  await page.goto(view(lab, path));
  await expect(page.getByRole("heading", { name: /연구 목표/ })).toContainText("1.");
  await expect(page.getByText("t = {L} over {v} + t _{serdes}")).toBeVisible();
  await expect(page.getByRole("cell", { name: "두 해에 걸쳐 진행" })).toBeVisible();
  await look(page, "hwpx");
});

test("a presentation shows its slides, notes, chart and what it cannot draw", async ({ lab, signedIn: page }) => {
  const path = join(files(lab), "talk.pptx");
  writeFileSync(path, pptx());
  await page.goto(view(lab, path));
  const stage = page.locator(".slides-stage");
  await expect(stage).toContainText("칩렛 연결 설계");
  await expect(page.getByRole("region", { name: "발표자 노트" })).toContainText("목표만");
  await expect(stage.locator("img")).toHaveJSProperty("naturalWidth", 16);
  const box = (await stage.locator(".slide").boundingBox())!;
  expect(box.width / box.height).toBeCloseTo(16 / 9, 2);
  await look(page, "pptx-1");
  const next = page.getByRole("button", { name: "다음 슬라이드" });
  expect((await next.boundingBox())!.height).toBeGreaterThanOrEqual(44);
  await next.click();
  await expect(stage).toContainText("Flow and results");
  await expect(stage.getByRole("img", { name: "chart" })).toBeVisible();
  await expect(stage).toContainText("표시하지 않음");
  await look(page, "pptx-2");
  await page.getByRole("button", { name: "슬라이드 3 (숨긴 슬라이드)" }).click();
  await expect(stage).toContainText("Hidden backup");
});

test("the links drawn in a slide's thumbnail take no focus", async ({ lab, signedIn: page }) => {
  const path = join(files(lab), "linked.pptx");
  writeFileSync(path, pptx(true));
  await page.goto(view(lab, path));
  await expect(page.locator(".slides-stage").getByRole("link", { name: "spec" })).toBeVisible();
  const link = page.locator(".slides-thumb a").first();
  await link.evaluate((a: HTMLElement) => a.focus());
  await expect(link).not.toBeFocused();
  // The thumbnail is still pressed as a whole.
  await page.getByRole("button", { name: "슬라이드 2", exact: true }).click();
  const thumb = (await page.locator(".slides-thumb").first().boundingBox())!;
  await page.mouse.click(thumb.x + thumb.width / 2, thumb.y + thumb.height / 2);
  await expect(page.locator(".slides-stage")).toContainText("칩렛 연결 설계");
});

test("a workbook of 100,000 rows keeps its frozen panes and draws only what is seen", async ({ lab, signedIn: page }) => {
  // A debug server reads a sheet this long some twenty times slower than a release one.
  test.setTimeout(90_000);
  const path = join(files(lab), "results.xlsx");
  writeFileSync(path, xlsx(100_000));
  await page.goto(view(lab, path));
  const grid = page.getByRole("grid", { name: "결과 시트" });
  await expect(grid.getByRole("gridcell", { name: "측정 결과 (merged A1:F1)" })).toBeVisible({ timeout: 40_000 });
  await expect(grid.getByRole("gridcell", { name: "2023-03-18" }).first()).toBeVisible();
  expect(await grid.getByRole("gridcell").count()).toBeLessThan(1500);
  await look(page, "xlsx");
  await grid.evaluate((el) => (el.scrollTop = el.scrollHeight));
  await expect(grid.getByRole("rowheader", { name: "100000", exact: true })).toBeVisible();
  await expect(grid.getByRole("gridcell", { name: "99998", exact: true })).toBeVisible();
  // The frozen heading row is still there, at the top.
  const heading = grid.getByRole("gridcell", { name: "Delay (ns)" });
  const top = (await grid.boundingBox())!.y;
  expect((await heading.boundingBox())!.y - top).toBeLessThan(90);
  expect(await grid.getByRole("gridcell").count()).toBeLessThan(1500);
  await grid.getByRole("gridcell", { name: "99998", exact: true }).click();
  await expect(page.getByRole("status", { name: "선택한 칸" })).toHaveText("99998");
  await look(page, "xlsx-end");
  await page.getByRole("tab", { name: "Summary" }).click();
  await expect(page.getByRole("gridcell", { name: "second sheet" })).toBeVisible();
});

test("a wide sheet shows its last rows, and one saved while it is open is read again", async ({ lab, signedIn: page }) => {
  const path = join(files(lab), "wide.xlsx");
  writeFileSync(path, wideXlsx(200, 400));
  await page.goto(view(lab, path));
  const grid = page.getByRole("grid", { name: "Wide 시트" });
  await expect(grid.getByRole("gridcell", { name: "1000", exact: true })).toBeVisible();
  await grid.evaluate((el) => (el.scrollTop = el.scrollHeight));
  await expect(grid.getByRole("gridcell", { name: "200000", exact: true })).toBeVisible();
  // The new file has rows the page has not asked for yet.
  writeFileSync(path, xlsx(600));
  await page.reload();
  const results = page.getByRole("grid", { name: "결과 시트" });
  await expect(results.getByRole("gridcell", { name: "Delay (ns)" })).toBeVisible();
  writeFileSync(path, wideXlsx(700, 5));
  await results.evaluate((el) => (el.scrollTop = el.scrollHeight));
  await expect(grid).toBeVisible();
  await expect(page.getByRole("tab")).toHaveText(["Wide"]);
  await grid.evaluate((el) => (el.scrollTop = el.scrollHeight));
  await expect(grid.getByRole("gridcell", { name: "700000", exact: true })).toBeVisible();
  await expect(page.getByRole("alert")).toHaveCount(0);
});

test("a protected or broken or old file says what it is", async ({ lab, signedIn: page }) => {
  const root = files(lab);
  const cfb = Buffer.alloc(2048);
  Buffer.from([0xd0, 0xcf, 0x11, 0xe0, 0xa1, 0xb1, 0x1a, 0xe1]).copy(cfb);
  Buffer.from("EncryptedPackage", "utf16le").copy(cfb, 1024);
  writeFileSync(join(root, "secret.docx"), cfb);
  writeFileSync(join(root, "cut.pptx"), pptx().subarray(0, 400));
  writeFileSync(join(root, "old.hwp"), cfb);
  for (const [name, said] of [["secret.docx", "암호"], ["cut.pptx", "손상"], ["old.hwp", "옛 형식"]]) {
    await page.goto(view(lab, join(root, name)));
    await expect(page.getByRole("alert")).toContainText(said);
  }
});
