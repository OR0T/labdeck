import { mkdirSync, readFileSync, writeFileSync, existsSync } from "node:fs";
import { createServer, type Server } from "node:http";
import type { AddressInfo } from "node:net";
import { join } from "node:path";
import type { FrameLocator, Locator, Page } from "@playwright/test";
import { expect, test, type Lab } from "./fixtures";

/** A small PDF with one blank A5 page per entry. */
function tinyPdf(pages: number): Buffer {
  const objects = ["<< /Type /Catalog /Pages 2 0 R >>", `<< /Type /Pages /Count ${pages} /Kids [${Array.from({ length: pages }, (_, n) => `${n + 3} 0 R`).join(" ")}] >>`];
  for (let n = 0; n < pages; n++) objects.push("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 420 595] >>");
  let text = "%PDF-1.4\n";
  const offsets: number[] = [];
  objects.forEach((body, n) => {
    offsets.push(text.length);
    text += `${n + 1} 0 obj\n${body}\nendobj\n`;
  });
  const xref = text.length;
  text += `xref\n0 ${objects.length + 1}\n0000000000 65535 f \n${offsets.map((at) => `${String(at).padStart(10, "0")} 00000 n \n`).join("")}`;
  text += `trailer\n<< /Size ${objects.length + 1} /Root 1 0 R >>\nstartxref\n${xref}\n%%EOF\n`;
  return Buffer.from(text, "latin1");
}

function shelve(lab: Lab, name: string, pages = 2): string {
  const path = join(lab.home, "papers", name);
  mkdirSync(join(path, ".."), { recursive: true });
  writeFileSync(path, tinyPdf(pages));
  return path;
}

const notesOf = (pdf: string) => pdf.replace(/\.pdf$/, ".notes.json");

/** Unfolds the handwriting palette, which starts folded. */
async function unfold(scope: Page | FrameLocator) {
  const toggle = scope.getByRole("button", { name: /^필기 도구 (펼치기|접기)$/ });
  if ((await toggle.getAttribute("aria-expanded")) === "false") await toggle.click();
  await expect(scope.getByRole("toolbar", { name: "필기 도구" })).toBeVisible();
}

async function openPaper(page: Page, lab: Lab, name: string) {
  await page.goto(`${lab.url}/papers`);
  await page.getByTestId("paper").filter({ hasText: name }).click();
  await expect(page.locator('[data-testid="page"] canvas[data-drawn]').first()).toBeVisible();
  await unfold(page);
}

/** Drags the mouse across the first page, in fractions of its size. */
async function drag(page: Page, from: [number, number], to: [number, number]) {
  const box = (await page.getByTestId("page").first().boundingBox())!;
  await page.mouse.move(box.x + box.width * from[0], box.y + box.height * from[1]);
  await page.mouse.down();
  await page.mouse.move(box.x + box.width * ((from[0] + to[0]) / 2), box.y + box.height * ((from[1] + to[1]) / 2), { steps: 3 });
  await page.mouse.move(box.x + box.width * to[0], box.y + box.height * to[1], { steps: 3 });
  await page.mouse.up();
}

/** How many strokes the first page holds. */
const written = (page: Page, count: number) => expect(page.getByTestId("page").first()).toHaveAttribute("data-strokes", String(count));
/** How much ink a page shows: the sum of the opacity of the ink canvases within it, wherever they are kept. */
const inkOn = (target: Locator) =>
  target.evaluate((element) => {
    const canvases: HTMLCanvasElement[] = [];
    const walk = (root: Element | ShadowRoot) => {
      for (const one of root.querySelectorAll("*")) {
        if (one instanceof HTMLCanvasElement && one.classList.contains("ink-canvas")) canvases.push(one);
        if (one.shadowRoot) walk(one.shadowRoot);
      }
    };
    walk(element);
    let sum = 0;
    for (const canvas of canvases) {
      if (!canvas.width) continue;
      const data = canvas.getContext("2d")!.getImageData(0, 0, canvas.width, canvas.height).data;
      for (let i = 3; i < data.length; i += 4) sum += data[i];
    }
    return sum;
  });
/** How much ink the first page shows. */
const ink = (page: Page) => inkOn(page.getByTestId("page").first());

test("lists the PDFs of the papers folder and opens one", async ({ lab, signedIn: page }) => {
  await page.goto(lab.url);
  await page.getByRole("link", { name: "논문", exact: true }).click();
  await expect(page.getByText("폴더에 PDF를 넣으면 여기에 나옵니다")).toBeVisible();

  shelve(lab, "2026/placement survey.pdf");
  await page.reload();
  await page.getByTestId("paper-folder").filter({ hasText: "2026" }).click();
  const row = page.getByTestId("paper");
  await expect(row).toContainText("placement survey.pdf");
  await row.click();
  await expect(page).toHaveURL(/\/papers\/view\?/);
  await expect(page.getByRole("heading", { name: "placement survey.pdf" })).toBeVisible();
  await expect(page.getByTestId("page")).toHaveCount(2);
  await expect(page.locator('[data-testid="page"] canvas[data-drawn]').first()).toBeVisible();
  // The page keeps the PDF's own shape (420 by 595).
  const box = (await page.getByTestId("page").first().boundingBox())!;
  expect(box.height / box.width).toBeCloseTo(595 / 420, 1);
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
});

test("a stroke is kept beside the PDF, which stays as it was", async ({ lab, signedIn: page }) => {
  const pdf = shelve(lab, "paper.pdf");
  const original = readFileSync(pdf);
  await openPaper(page, lab, "paper.pdf");

  // With the hand, dragging writes nothing.
  await drag(page, [0.2, 0.2], [0.6, 0.3]);
  await written(page, 0);

  await page.getByRole("button", { name: "펜", exact: true }).click();
  await page.getByRole("button", { name: "색 2" }).click();
  await drag(page, [0.2, 0.2], [0.6, 0.3]);
  await written(page, 1);
  expect(await ink(page)).toBeGreaterThan(0);
  await expect(page.getByRole("status")).toHaveText("저장됨");
  await expect.poll(() => existsSync(notesOf(pdf))).toBe(true);

  const notes = JSON.parse(readFileSync(notesOf(pdf), "utf8"));
  expect(notes.rev).toBe(1);
  const [stroke] = notes.pages["1"];
  expect(stroke.tool).toBe("pen");
  expect(stroke.colour).toBe("#d1343b");
  expect(stroke.points[0]).toBeCloseTo(0.2, 1);
  expect(stroke.points.at(-1)).toBeCloseTo(0.3, 1);
  expect(readFileSync(pdf).equals(original)).toBe(true);

  await page.reload();
  await written(page, 1);
  expect(await ink(page)).toBeGreaterThan(0);
  await page.goto(`${lab.url}/papers`);
  await expect(page.getByTestId("paper")).toContainText("필기");
});

test("the eraser removes a stroke and undo brings it back", async ({ lab, signedIn: page }) => {
  const pdf = shelve(lab, "paper.pdf");
  await openPaper(page, lab, "paper.pdf");
  await page.getByRole("button", { name: "형광펜" }).click();
  await drag(page, [0.2, 0.2], [0.7, 0.2]);
  await drag(page, [0.2, 0.5], [0.7, 0.5]);
  await written(page, 2);
  await expect(page.getByRole("button", { name: "되돌리기" })).toBeEnabled();

  await page.getByRole("button", { name: "지우개" }).click();
  await drag(page, [0.45, 0.1], [0.45, 0.3]);
  await written(page, 1);
  await page.getByRole("button", { name: "되돌리기" }).click();
  await written(page, 2);
  await page.getByRole("button", { name: "되돌리기" }).click();
  await page.getByRole("button", { name: "되돌리기" }).click();
  await written(page, 0);
  await expect(page.getByRole("button", { name: "되돌리기" })).toBeDisabled();
  expect(await ink(page)).toBe(0);
  // Every step can be taken again.
  await page.getByRole("button", { name: "다시 하기" }).click();
  await page.getByRole("button", { name: "다시 하기" }).click();
  await written(page, 2);
  await page.getByRole("button", { name: "되돌리기" }).click();
  await page.getByRole("button", { name: "되돌리기" }).click();
  await expect(page.getByRole("button", { name: "다시 하기" })).toBeEnabled();
  await expect(page.getByRole("status")).toHaveText("저장됨");
  await expect.poll(() => JSON.parse(readFileSync(notesOf(pdf), "utf8")).pages).toEqual({});
});

test("a finger scrolls and writes only when asked", async ({ lab, signedIn: page }) => {
  shelve(lab, "paper.pdf");
  await openPaper(page, lab, "paper.pdf");
  await page.getByRole("button", { name: "펜", exact: true }).click();
  const box = (await page.getByTestId("page").first().boundingBox())!;
  await page.touchscreen.tap(box.x + box.width / 2, box.y + box.height / 3);
  await written(page, 0);

  await page.getByRole("button", { name: "손가락으로 쓰기" }).click();
  await page.touchscreen.tap(box.x + box.width / 2, box.y + box.height / 3);
  await written(page, 1);
});

test("notes changed on another device are loaded, and what was written here is put on top", async ({ lab, signedIn: page }) => {
  const pdf = shelve(lab, "paper.pdf");
  await openPaper(page, lab, "paper.pdf");
  const theirs = { tool: "pen", colour: "#1f5fd1", width: 0.0025, points: [0.1, 0.8, 0.9, 0.8, 0.9, 0.9] };
  writeFileSync(notesOf(pdf), JSON.stringify({ version: 1, rev: 5, pages: { "1": [theirs, theirs] } }));

  await page.getByRole("button", { name: "펜", exact: true }).click();
  await drag(page, [0.2, 0.2], [0.6, 0.3]);
  await expect(page.getByRole("alert")).toContainText("다른 기기에서 필기가 바뀌어");
  // Their two strokes and the one written here: nothing is lost on either side.
  await written(page, 3);
  await expect.poll(() => JSON.parse(readFileSync(notesOf(pdf), "utf8")).rev).toBe(6);
  expect(JSON.parse(readFileSync(notesOf(pdf), "utf8")).pages["1"]).toHaveLength(3);
  await drag(page, [0.2, 0.4], [0.6, 0.4]);
  await expect.poll(() => JSON.parse(readFileSync(notesOf(pdf), "utf8")).rev).toBe(7);
  expect(JSON.parse(readFileSync(notesOf(pdf), "utf8")).pages["1"]).toHaveLength(4);
});

/** A stand-in for Sunlight: takes a PDF and shows a page for it. */
function fakeReader(got: { bytes: number }): Promise<Server> {
  const server = createServer((request, response) => {
    if (request.method === "POST" && request.url === "/api/papers") {
      let size = 0;
      request.on("data", (chunk: Buffer) => (size += chunk.length));
      request.on("end", () => {
        got.bytes = size;
        response.setHeader("content-type", "application/json");
        response.end(JSON.stringify({ id: "abc123", status: "analyzing" }));
      });
    } else {
      response.setHeader("content-type", "text/html; charset=utf-8");
      response.end("<!doctype html><title>reader</title><h1 id=h></h1><script>h.textContent = '가짜 리더 ' + location.hash</script>");
    }
  });
  return new Promise((done) => server.listen(0, "127.0.0.1", () => done(server)));
}

test("a paper is handed to the running reader after asking", async ({ lab, signedIn: page }) => {
  const got = { bytes: 0 };
  const server = await fakeReader(got);
  try {
    const port = (server.address() as AddressInfo).port;
    shelve(lab, "paper.pdf");
    await openPaper(page, lab, "paper.pdf");
    await expect(page.getByRole("button", { name: "Sunlight로 열기" })).toHaveCount(0);

    lab.review(300, "sunlight", port);
    await page.reload();
    await page.getByRole("button", { name: "Sunlight로 열기" }).click();
    const dialog = page.getByRole("dialog");
    await expect(dialog).toContainText("Claude 구독으로 번역과 요약을 시작합니다");
    expect(got.bytes).toBe(0);
    await dialog.getByRole("button", { name: "보내고 열기" }).click();
    await expect(page).toHaveURL(/\/reviews\/open\?/);
    await expect(page.frameLocator('iframe[title="Sunlight"]').getByRole("heading")).toHaveText("가짜 리더 #/paper/abc123");
    expect(got.bytes).toBeGreaterThan(tinyPdf(2).length);
  } finally {
    server.close();
  }
});

/** Sends pointer events of a made-up pointer to the first page, in fractions of its size. */
async function pointer(page: Page, steps: [string, number, string, number, number, number?, Record<string, number | boolean>?][]) {
  await page.getByTestId("page").first().evaluate((element, steps) => {
    const box = element.getBoundingClientRect();
    for (const [type, pointerId, pointerType, x, y, pressure, more] of steps) {
      element.dispatchEvent(new PointerEvent(type, { bubbles: true, cancelable: true, pointerId, pointerType, button: 0, pressure, clientX: box.left + box.width * x, clientY: box.top + box.height * y, ...more }));
    }
  }, steps);
}

test("the pencil keeps how far the Pencil leaned and which way, and draws grains of graphite", async ({ lab, signedIn: page }) => {
  const pdf = shelve(lab, "paper.pdf");
  await openPaper(page, lab, "paper.pdf");
  await page.getByRole("button", { name: "연필", exact: true }).click();
  // Sixty degrees to the right: laid well over, as for shading.
  const side = { tiltX: 60, tiltY: 0, buttons: 1 };
  await pointer(page, [
    ["pointerdown", 21, "pen", 0.2, 0.4, 0.5, side],
    ["pointermove", 21, "pen", 0.35, 0.42, 0.6, side],
    ["pointermove", 21, "pen", 0.5, 0.4, 0.7, side],
    ["pointerup", 21, "pen", 0.5, 0.4, 0, side],
  ]);
  await written(page, 1);
  expect(await ink(page)).toBeGreaterThan(0);
  await expect.poll(() => existsSync(notesOf(pdf))).toBe(true);
  const [stroke] = JSON.parse(readFileSync(notesOf(pdf), "utf8")).pages["1"];
  expect(stroke.tool).toBe("pencil");
  expect(stroke.pressure).toEqual([0.5, 0.6, 0.7]);
  expect(stroke.tilt).toEqual([0.67, 0.67, 0.67]);
  expect(stroke.azimuth).toEqual([0, 0, 0]);

  // Held upright, nothing about leaning is kept.
  const upright = { tiltX: 0, tiltY: 0, buttons: 1 };
  await pointer(page, [["pointerdown", 22, "pen", 0.2, 0.7, 0.5, upright], ["pointermove", 22, "pen", 0.5, 0.72, 0.5, upright], ["pointerup", 22, "pen", 0.5, 0.72, 0, upright]]);
  await written(page, 2);
  await expect.poll(() => JSON.parse(readFileSync(notesOf(pdf), "utf8")).pages["1"]?.length).toBe(2);
  expect(JSON.parse(readFileSync(notesOf(pdf), "utf8")).pages["1"][1].tilt).toBeUndefined();
});

test("the palette starts folded in a corner, and one press swaps the eraser and what was held before", async ({ lab, signedIn: page }) => {
  shelve(lab, "paper.pdf");
  await page.goto(`${lab.url}/papers`);
  await page.getByTestId("paper").click();
  await expect(page.locator('[data-testid="page"] canvas[data-drawn]').first()).toBeVisible();
  const toggle = page.getByRole("button", { name: "필기 도구 펼치기" });
  await expect(toggle).toHaveAttribute("aria-expanded", "false");
  await expect(page.getByRole("toolbar", { name: "필기 도구" })).toBeHidden();
  // Folded, a Pencil still writes, and the swap makes it rub out instead.
  const pen = (id: number, y: number): [string, number, string, number, number, number?, Record<string, number | boolean>?][] => [
    ["pointerdown", id, "pen", 0.2, y, 0.5, { buttons: 1 }],
    ["pointermove", id, "pen", 0.5, y, 0.5, { buttons: 1 }],
    ["pointerup", id, "pen", 0.5, y, 0, { buttons: 0 }],
  ];
  await pointer(page, pen(41, 0.3));
  await written(page, 1);
  const swap = page.getByRole("button", { name: "지우개와 펜 바꾸기" });
  await swap.click();
  await expect(swap).toHaveAttribute("aria-pressed", "true");
  await pointer(page, pen(42, 0.3));
  await written(page, 0);
  await swap.click();
  await expect(swap).toHaveAttribute("aria-pressed", "false");
  await pointer(page, pen(43, 0.6));
  await written(page, 1);
  // Unfolded, the whole palette is there, and it stays so on the next visit.
  await toggle.click();
  await expect(page.getByRole("toolbar", { name: "필기 도구" })).toBeVisible();
  await expect(swap).toBeHidden();
  await page.reload();
  await expect(page.getByRole("button", { name: "필기 도구 접기" })).toHaveAttribute("aria-expanded", "true");
});

test("a Pencil above the page shows where it would write, and leaves nothing", async ({ lab, signedIn: page }) => {
  shelve(lab, "paper.pdf");
  await openPaper(page, lab, "paper.pdf");
  expect(await ink(page)).toBe(0);
  await pointer(page, [["pointermove", 31, "pen", 0.5, 0.5, 0, { buttons: 0 }]]);
  await expect.poll(() => ink(page)).toBeGreaterThan(0);
  await pointer(page, [["pointerleave", 31, "pen", 1.2, 0.5, 0, { buttons: 0, bubbles: false }]]);
  await expect.poll(() => ink(page)).toBe(0);
  await written(page, 0);
});

test("a Pencil writes without a tool being picked, and how hard it pressed is kept", async ({ lab, signedIn: page }) => {
  const pdf = shelve(lab, "paper.pdf");
  await openPaper(page, lab, "paper.pdf");
  // The hand is chosen: a mouse writes nothing, the Pencil writes with the pen.
  await pointer(page, [["pointerdown", 11, "pen", 0.2, 0.2, 0.2], ["pointermove", 11, "pen", 0.3, 0.25, 0.6], ["pointermove", 11, "pen", 0.4, 0.2, 0.9], ["pointerup", 11, "pen", 0.4, 0.2, 0]]);
  await written(page, 1);
  // A touch of the Pencil that does not move is a tap on what lies there, not a dot.
  await pointer(page, [["pointerdown", 11, "pen", 0.7, 0.7, 0.3], ["pointerup", 11, "pen", 0.7, 0.7, 0]]);
  await written(page, 1);
  await expect.poll(() => existsSync(notesOf(pdf))).toBe(true);
  const [stroke] = JSON.parse(readFileSync(notesOf(pdf), "utf8")).pages["1"];
  expect(stroke.tool).toBe("pen");
  expect(stroke.pressure).toEqual([0.2, 0.6, 0.9]);
  expect(stroke.points).toHaveLength(6);
});

test("the pen's width is chosen and remembered", async ({ lab, signedIn: page }) => {
  const pdf = shelve(lab, "paper.pdf");
  await openPaper(page, lab, "paper.pdf");
  await page.getByRole("button", { name: "펜", exact: true }).click();
  await page.getByRole("button", { name: "굵기 3" }).click();
  await drag(page, [0.2, 0.2], [0.6, 0.3]);
  await expect.poll(() => (existsSync(notesOf(pdf)) ? JSON.parse(readFileSync(notesOf(pdf), "utf8")).pages["1"][0].width : 0)).toBe(0.0042);
  // A mouse tells no pressure, so none is kept.
  expect(JSON.parse(readFileSync(notesOf(pdf), "utf8")).pages["1"][0].pressure).toBeUndefined();
  await page.reload();
  await expect(page.getByRole("button", { name: "굵기 3" })).toHaveAttribute("aria-pressed", "true");
});

test("a PDF among the files shows every page", async ({ lab, signedIn: page }) => {
  const pdf = shelve(lab, "paper.pdf", 3);
  await page.goto(`${lab.url}/files/view?path=${encodeURIComponent(pdf)}`);
  await expect(page.getByTestId("page")).toHaveCount(3);
  await expect(page.locator('[data-testid="page"] canvas[data-drawn]').first()).toBeVisible();
  await expect(page.getByRole("link", { name: "새 탭에서 열기" })).toBeVisible();
});

test("a stroke the system takes away leaves no mark, and a second pointer does not replace the first", async ({ lab, signedIn: page }) => {
  const pdf = shelve(lab, "paper.pdf");
  await openPaper(page, lab, "paper.pdf");
  await page.getByRole("button", { name: "펜", exact: true }).click();
  await pointer(page, [["pointerdown", 11, "pen", 0.2, 0.2], ["pointermove", 11, "pen", 0.3, 0.2], ["pointercancel", 11, "pen", 0.3, 0.2]]);
  await written(page, 0);

  // The palm lands while the Pencil writes; the Pencil's stroke goes on.
  await pointer(page, [
    ["pointerdown", 11, "pen", 0.2, 0.5],
    ["pointermove", 11, "pen", 0.3, 0.5],
    ["pointerdown", 12, "mouse", 0.8, 0.9],
    ["pointermove", 11, "pen", 0.4, 0.5],
    ["pointerup", 12, "mouse", 0.8, 0.9],
    ["pointermove", 11, "pen", 0.5, 0.5],
    ["pointerup", 11, "pen", 0.5, 0.5],
  ]);
  await written(page, 1);
  await expect.poll(() => (existsSync(notesOf(pdf)) ? JSON.parse(readFileSync(notesOf(pdf), "utf8")).pages["1"]?.[0]?.points.length : 0)).toBe(8);
});

test("a page far from the screen gives its canvas back", async ({ lab, signedIn: page }) => {
  shelve(lab, "long.pdf", 14);
  await openPaper(page, lab, "long.pdf");
  const first = page.locator('[data-testid="page"] canvas').first();
  expect(await first.evaluate((canvas: HTMLCanvasElement) => canvas.width)).toBeGreaterThan(0);
  await page.getByTestId("page").last().scrollIntoViewIfNeeded();
  await expect(page.locator('[data-testid="page"] canvas[data-drawn]').last()).toBeVisible();
  await expect.poll(() => first.evaluate((canvas: HTMLCanvasElement) => canvas.width)).toBe(0);
  // Coming back draws it again.
  await page.getByTestId("page").first().scrollIntoViewIfNeeded();
  await expect.poll(() => first.evaluate((canvas: HTMLCanvasElement) => canvas.width)).toBeGreaterThan(0);
});

test("what was just written is saved when the page is left", async ({ lab, signedIn: page }) => {
  const pdf = shelve(lab, "paper.pdf");
  await openPaper(page, lab, "paper.pdf");
  await page.getByRole("button", { name: "펜", exact: true }).click();
  await drag(page, [0.2, 0.2], [0.6, 0.3]);
  await page.evaluate(() => window.dispatchEvent(new Event("pagehide")));
  // Well before the one-second wait after a stroke.
  await expect.poll(() => existsSync(notesOf(pdf)), { timeout: 600, intervals: [50] }).toBe(true);
});

test("the library is walked by folder and searched by name", async ({ lab, signedIn: page }) => {
  shelve(lab, "top.pdf");
  shelve(lab, "eda/placement.pdf");
  shelve(lab, "eda/routing/maze router.pdf");
  shelve(lab, "ml/attention.pdf");
  await page.goto(`${lab.url}/papers`);
  await expect(page.getByTestId("paper")).toHaveText([/top/]);
  await expect(page.getByTestId("paper-folder")).toHaveText([/eda.*2편/, /ml.*1편/]);
  await page.getByTestId("paper-folder").filter({ hasText: "eda" }).click();
  await expect(page).toHaveURL(/dir=eda$/);
  await expect(page.getByTestId("paper")).toHaveText([/placement/]);
  await page.getByTestId("paper-folder").filter({ hasText: "routing" }).click();
  await expect(page.getByTestId("paper")).toHaveText([/maze router/]);
  // The way back up, one folder at a time.
  await page.getByRole("navigation", { name: "폴더 위치" }).getByRole("link", { name: "eda" }).click();
  await expect(page.getByTestId("paper")).toHaveText([/placement/]);

  // A search looks everywhere and tells where each paper lies.
  await page.getByRole("searchbox", { name: "논문 찾기" }).fill("ROUTER maze");
  await expect(page.getByTestId("paper")).toHaveText([/maze router.*eda\/routing/]);
  await expect(page.getByTestId("paper-folder")).toHaveCount(0);
  await page.getByRole("searchbox", { name: "논문 찾기" }).fill("없는 논문");
  await expect(page.getByText("찾는 논문이 없습니다.")).toBeVisible();
  await page.getByRole("searchbox", { name: "논문 찾기" }).fill("");
  await expect(page.getByTestId("paper")).toHaveText([/placement/]);
});

/** A stand-in for Sunlight whose page is built the way Sunlight builds its own. */
function sunlightLike(): Promise<Server> {
  const page = `<!doctype html><html><head><title>reader</title>
<style>.page{position:relative;background:#fff;width:300px;height:400px;margin:12px}.row{display:flex}</style></head>
<body><div id="viewer"><div id="pages"></div></div><script>
function build() {
  const box = document.getElementById('pages');
  box.innerHTML = '';
  if (!/^#\\/paper\\//.test(location.hash)) return;
  for (let i = 0; i < 2; i++) {
    const row = document.createElement('div');
    row.className = 'row';
    for (const kind of i === 0 ? ['original', 'translated'] : ['original']) {
      const el = document.createElement('div');
      el.className = 'page';
      el.dataset.page = i;
      el.dataset.kind = kind;
      row.appendChild(el);
    }
    box.appendChild(row);
  }
}
// As Sunlight does: the page's first canvas is the PDF's, put in place of the one there, and
// taken away when the page is far from the screen.
window.paint = (i) => {
  const el = document.querySelector('.page[data-page="' + i + '"]');
  const canvas = document.createElement('canvas');
  canvas.width = 300; canvas.height = 400;
  const old = el.querySelector('canvas');
  if (old) old.replaceWith(canvas); else el.prepend(canvas);
};
window.release = (i) => el(i).querySelector('canvas')?.remove();
const el = (i) => document.querySelector('.page[data-page="' + i + '"]');
window.addEventListener('hashchange', build);
window.rebuild = build;
build();
</script></body></html>`;
  const server = createServer((request, response) => {
    if (request.method === "POST" && request.url === "/api/papers") {
      request.resume();
      request.on("end", () => {
        response.setHeader("content-type", "application/json");
        response.end(JSON.stringify({ id: "abc123" }));
      });
    } else if (request.url === "/api/papers/abc123") {
      response.setHeader("content-type", "application/json");
      response.end(JSON.stringify({ id: "abc123" }));
    } else {
      response.setHeader("content-type", "text/html; charset=utf-8");
      response.end(page);
    }
  });
  return new Promise((done) => server.listen(0, "127.0.0.1", () => done(server)));
}

test("what is written in the reader shows over Sunlight's pages, and the other way round", async ({ lab, signedIn: page }) => {
  const server = await sunlightLike();
  try {
    const pdf = shelve(lab, "paper.pdf");
    lab.review(300, "sunlight", (server.address() as AddressInfo).port);
    await lab.signInOneSite(page);
    await page.goto(`${lab.oneSite}/papers`);
    await page.getByTestId("paper").click();
    await expect(page.locator('[data-testid="page"] canvas[data-drawn]').first()).toBeVisible();
    await unfold(page);
    await page.getByRole("button", { name: "펜", exact: true }).click();
    await drag(page, [0.2, 0.2], [0.6, 0.3]);
    await written(page, 1);

    await page.getByRole("button", { name: "Sunlight로 열기" }).click();
    await page.getByRole("dialog").getByRole("button", { name: "보내고 열기" }).click();
    await expect(page).toHaveURL(/\/reviews\/open\?/);
    const frame = page.frameLocator('iframe[title="Sunlight"]');
    const first = frame.locator('.page[data-page="0"][data-kind="original"]');
    // The stroke from labdeck's reader is on the first page here too.
    await expect(first).toHaveAttribute("data-strokes", "1");
    await expect(frame.locator('.page[data-page="1"]')).toHaveAttribute("data-strokes", "0");

    // The same palette, floating over the tool's page; the tool chosen is the device's own.
    await unfold(frame);
    const across = async (target: typeof first) => {
      const box = (await target.boundingBox())!;
      await page.mouse.move(box.x + box.width * 0.2, box.y + box.height * 0.6);
      await page.mouse.down();
      await page.mouse.move(box.x + box.width * 0.5, box.y + box.height * 0.65, { steps: 4 });
      await page.mouse.move(box.x + box.width * 0.8, box.y + box.height * 0.6, { steps: 4 });
      await page.mouse.up();
    };
    await frame.getByRole("button", { name: "펜", exact: true }).click();
    await across(first);
    await expect(first).toHaveAttribute("data-strokes", "2");
    // A translated page is another sheet: what is written there stays there.
    const translated = frame.locator('.page[data-kind="translated"]');
    await across(translated);
    await expect(translated).toHaveAttribute("data-strokes", "1");
    await expect(frame.getByRole("status")).toHaveText("저장됨");
    const notes = JSON.parse(readFileSync(notesOf(pdf), "utf8"));
    expect(notes.pages["1"]).toHaveLength(2);
    expect(notes.pages["t1"]).toHaveLength(1);

    // The tool builds its pages again (a zoom): the ink is drawn on the new ones.
    await frame.locator("#pages").evaluate(() => (window as unknown as { rebuild(): void }).rebuild());
    await expect(first).toHaveAttribute("data-strokes", "2");

    // From now on the paper opens in Sunlight directly, without being sent again.
    await page.goto(`${lab.oneSite}/papers`);
    const row = page.getByTestId("paper");
    await expect(row).toContainText("Sunlight");
    await row.click();
    await expect(page).toHaveURL(/\/reviews\/open\?/);
    await expect(page.frameLocator('iframe[title="Sunlight"]').locator('.page[data-page="0"][data-kind="original"]')).toHaveAttribute("data-strokes", "2");
    // And labdeck's own reader is one step away, with the same strokes.
    await page.goto(`${lab.oneSite}/papers`);
    await row.getByRole("link", { name: "원본" }).click();
    await expect(page).toHaveURL(/\/papers\/view\?/);
    await written(page, 2);
  } finally {
    server.close();
  }
});

test("ink over Sunlight's page stays when Sunlight draws the page or lets it go", async ({ lab, signedIn: page }) => {
  const server = await sunlightLike();
  try {
    shelve(lab, "paper.pdf");
    lab.review(300, "sunlight", (server.address() as AddressInfo).port);
    await lab.signInOneSite(page);
    await page.goto(`${lab.oneSite}/papers`);
    await page.getByTestId("paper").click();
    await page.getByRole("button", { name: "Sunlight로 열기" }).click();
    await page.getByRole("dialog").getByRole("button", { name: "보내고 열기" }).click();
    const frame = page.frameLocator('iframe[title="Sunlight"]');
    const first = frame.locator('.page[data-page="0"][data-kind="original"]');
    await unfold(frame);
    await frame.getByRole("button", { name: "펜", exact: true }).click();
    const box = (await first.boundingBox())!;
    await page.mouse.move(box.x + box.width * 0.2, box.y + box.height * 0.6);
    await page.mouse.down();
    await page.mouse.move(box.x + box.width * 0.8, box.y + box.height * 0.65, { steps: 6 });
    await page.mouse.up();
    await expect(first).toHaveAttribute("data-strokes", "1");
    expect(await inkOn(first)).toBeGreaterThan(0);

    const sunlight = (call: string) => first.evaluate((_, call) => (window as unknown as Record<string, (i: number) => void>)[call](0), call);
    // The PDF arrives after the ink, then goes and comes back as the page is scrolled past.
    await sunlight("paint");
    expect(await inkOn(first)).toBeGreaterThan(0);
    await sunlight("release");
    await sunlight("paint");
    expect(await inkOn(first)).toBeGreaterThan(0);
    // What is written afterwards shows too.
    await page.mouse.move(box.x + box.width * 0.2, box.y + box.height * 0.3);
    await page.mouse.down();
    await page.mouse.move(box.x + box.width * 0.8, box.y + box.height * 0.35, { steps: 6 });
    await page.mouse.up();
    await expect(first).toHaveAttribute("data-strokes", "2");
    await sunlight("release");
    await sunlight("paint");
    expect(await inkOn(first)).toBeGreaterThan(0);
  } finally {
    server.close();
  }
});

test("the papers screen starts Sunlight when none runs", async ({ lab, signedIn: page }) => {
  const mark = join(lab.home, "started");
  const script = join(lab.home, "fake-sunlight");
  writeFileSync(script, `#!/bin/sh\ntouch '${mark}'\n`, { mode: 0o755 });
  mkdirSync(join(lab.home, ".config/labdeck/tools"), { recursive: true });
  writeFileSync(
    join(lab.home, ".config/labdeck/tools/sunlight.toml"),
    `name = "sunlight"\ntitle = "Sunlight"\nkind = "reader"\ncommands = ["sunlight"]\n[send]\npath = "/api/papers"\nfield = "file"\nid = "id"\nopen = "/#/paper/{id}"\n[start]\ncommand = "${script}"\n`,
  );
  lab.stopServer();
  await lab.start();
  shelve(lab, "paper.pdf");
  await page.goto(`${lab.url}/papers`);
  await expect(page.getByRole("status")).toHaveText("Sunlight를 시작하는 중");
  await expect.poll(() => existsSync(mark)).toBe(true);
  await expect(page.getByRole("link", { name: "Sunlight 열기" })).toHaveCount(0);
  // Once it listens, the screen finds it by itself.
  lab.review(300, "sunlight", 1);
  await expect(page.getByRole("link", { name: "Sunlight 열기" })).toBeVisible();
  await expect(page.getByRole("status")).toHaveCount(0);
});

test("a Sunlight window that finds none running starts it, and opens once it listens", async ({ lab, signedIn: page }) => {
  const mark = join(lab.home, "started");
  const script = join(lab.home, "fake-sunlight");
  writeFileSync(script, `#!/bin/sh\ntouch '${mark}'\n`, { mode: 0o755 });
  mkdirSync(join(lab.home, ".config/labdeck/tools"), { recursive: true });
  writeFileSync(
    join(lab.home, ".config/labdeck/tools/sunlight.toml"),
    `name = "sunlight"\ntitle = "Sunlight"\nkind = "reader"\ncommands = ["sunlight"]\n[send]\npath = "/api/papers"\nfield = "file"\nid = "id"\nopen = "/#/paper/{id}"\n[start]\ncommand = "${script}"\n`,
  );
  lab.stopServer();
  await lab.start();
  const server = await fakeReader({ bytes: 0 });
  try {
    const port = (server.address() as AddressInfo).port;
    // A window of the desktop is kept, so it can come back before the papers screen was ever opened.
    await page.goto(`${lab.url}/reviews/open?port=${port}&name=Sunlight&path=%2F&from=papers`);
    await expect(page.getByRole("status")).toHaveText("Sunlight를 시작하는 중");
    await expect.poll(() => existsSync(mark)).toBe(true);
    lab.review(300, "sunlight", port);
    await expect(page.frameLocator("iframe").locator("#h")).toContainText("가짜 리더");
    await expect(page.getByRole("status")).toHaveCount(0);
  } finally {
    server.close();
  }
});

test("a palm that lands while the Pencil writes does not scroll the page", async ({ lab, signedIn: page }) => {
  shelve(lab, "paper.pdf");
  await openPaper(page, lab, "paper.pdf");
  /** Whether a finger moving on the first page is kept from scrolling it. */
  const held = () =>
    page.getByTestId("page").first().evaluate((element) => {
      const box = element.getBoundingClientRect();
      const touch = new Touch({ identifier: 7, target: element, clientX: box.left + 40, clientY: box.top + 300 });
      const event = new TouchEvent("touchmove", { touches: [touch], changedTouches: [touch], cancelable: true, bubbles: true });
      element.dispatchEvent(event);
      return event.defaultPrevented;
    });
  expect(await held()).toBe(false);
  await pointer(page, [["pointerdown", 11, "pen", 0.2, 0.2, 0.5], ["pointermove", 11, "pen", 0.3, 0.2, 0.5]]);
  expect(await held()).toBe(true);
  await pointer(page, [["pointerup", 11, "pen", 0.3, 0.2, 0]]);
  expect(await held()).toBe(false);
});

/** What the paper's zoom says it is. */
const zoomShown = (page: Page) => page.locator(".pdf-zoom .num");
/** Where the point a fraction `fx`, `fy` into the first page is on the screen. */
const pointOf = (page: Page, fx: number, fy: number) =>
  page.getByTestId("page").first().evaluate((element, [fx, fy]) => {
    const box = element.getBoundingClientRect();
    return [box.left + box.width * fx, box.top + box.height * fy];
  }, [fx, fy]);

test("two fingers zoom the paper, not the page, and what is between them stays there", async ({ lab, signedIn: page }) => {
  shelve(lab, "paper.pdf", 3);
  await openPaper(page, lab, "paper.pdf");
  await expect(zoomShown(page)).toHaveText("100%");
  const sheet = page.locator(".pdf-sheet");
  const before = (await sheet.boundingBox())!.width;
  const [cx, cy] = await pointOf(page, 0.4, 0.3);
  const prevented = await page.locator(".pdf-pages").evaluate((scroller, [cx, cy]) => {
    const touch = (identifier: number, x: number) => new Touch({ identifier, target: scroller, clientX: x, clientY: cy });
    const send = (type: string, touches: Touch[], changed: Touch[]) => {
      const event = new TouchEvent(type, { touches, targetTouches: touches, changedTouches: changed, bubbles: true, cancelable: true });
      scroller.dispatchEvent(event);
      return event.defaultPrevented;
    };
    send("touchstart", [touch(1, cx - 40)], [touch(1, cx - 40)]);
    send("touchstart", [touch(1, cx - 40), touch(2, cx + 40)], [touch(2, cx + 40)]);
    const moved = send("touchmove", [touch(1, cx - 60), touch(2, cx + 60)], [touch(1, cx - 60), touch(2, cx + 60)]);
    send("touchmove", [touch(1, cx - 80), touch(2, cx + 80)], [touch(1, cx - 80), touch(2, cx + 80)]);
    send("touchend", [touch(1, cx - 80)], [touch(2, cx + 80)]);
    send("touchend", [], [touch(1, cx - 80)]);
    return moved;
  }, [cx, cy]);
  // The browser is told not to zoom the whole app.
  expect(prevented).toBe(true);
  await expect(zoomShown(page)).toHaveText("200%");
  await expect.poll(async () => Math.round((await sheet.boundingBox())!.width / before)).toBe(2);
  const [x, y] = await pointOf(page, 0.4, 0.3);
  expect(Math.abs(x - cx)).toBeLessThan(16);
  expect(Math.abs(y - cy)).toBeLessThan(16);
  expect(await page.evaluate(() => window.visualViewport?.scale ?? 1)).toBe(1);
});

test("a trackpad's pinch zooms the paper, in Chrome and in Safari, and the buttons step", async ({ lab, signedIn: page }) => {
  shelve(lab, "paper.pdf", 2);
  await openPaper(page, lab, "paper.pdf");
  const [cx, cy] = await pointOf(page, 0.5, 0.2);
  // Chrome and Edge tell a pinch as a wheel with Control held.
  const prevented = await page.locator(".pdf-pages").evaluate((scroller, [cx, cy]) => {
    let all = true;
    for (let n = 0; n < 5; n++) {
      const event = new WheelEvent("wheel", { deltaY: -8, ctrlKey: true, clientX: cx, clientY: cy, bubbles: true, cancelable: true });
      scroller.dispatchEvent(event);
      all &&= event.defaultPrevented;
    }
    return all;
  }, [cx, cy]);
  expect(prevented).toBe(true);
  await expect.poll(async () => parseInt((await zoomShown(page).textContent()) ?? "0")).toBeGreaterThan(120);
  // Safari tells it as gesture events with a scale.
  await page.getByRole("button", { name: "작게" }).click();
  await expect(zoomShown(page)).toHaveText("100%");
  await page.locator(".pdf-pages").evaluate((scroller, [cx, cy]) => {
    const gesture = (type: string, scale: number) => {
      const event = new Event(type, { bubbles: true, cancelable: true });
      Object.assign(event, { scale, clientX: cx, clientY: cy });
      scroller.dispatchEvent(event);
    };
    gesture("gesturestart", 1);
    gesture("gesturechange", 1.2);
    gesture("gesturechange", 1.5);
    gesture("gestureend", 1.5);
  }, [cx, cy]);
  await expect(zoomShown(page)).toHaveText("150%");
  await page.getByRole("button", { name: "크게" }).click();
  await expect(zoomShown(page)).toHaveText("200%");
});

test("a second finger makes a pinch of what the first began writing, and leaves no mark", async ({ lab, signedIn: page }) => {
  shelve(lab, "paper.pdf");
  await openPaper(page, lab, "paper.pdf");
  await page.getByRole("button", { name: "펜", exact: true }).click();
  await page.getByRole("button", { name: "손가락으로 쓰기" }).click();
  await pointer(page, [
    ["pointerdown", 71, "touch", 0.3, 0.3, 0.5],
    ["pointermove", 71, "touch", 0.35, 0.3, 0.5],
    ["pointerdown", 72, "touch", 0.6, 0.3, 0.5],
    ["pointermove", 71, "touch", 0.25, 0.3, 0.5],
    ["pointerup", 72, "touch", 0.7, 0.3, 0],
    ["pointerup", 71, "touch", 0.2, 0.3, 0],
  ]);
  await written(page, 0);
  // One finger alone still writes.
  await pointer(page, [["pointerdown", 73, "touch", 0.3, 0.6, 0.5], ["pointermove", 73, "touch", 0.6, 0.6, 0.5], ["pointerup", 73, "touch", 0.6, 0.6, 0]]);
  await written(page, 1);
});

/** A stand-in for Sunlight's Linux release: every API call needs the secret of its session
 *  file, and a browser comes in only through an address made for once. */
function signingReader(secret: string, got: { bytes: number; codes: number }): Promise<Server> {
  const server = createServer((request, response) => {
    const json = (status: number, body: unknown) => {
      response.statusCode = status;
      response.setHeader("content-type", "application/json");
      response.end(JSON.stringify(body));
    };
    if (request.url?.startsWith("/api/") && request.headers["x-sunlight-session"] !== secret) return json(401, { detail: "session" });
    if (request.method === "POST" && request.url === "/api/papers") {
      let size = 0;
      request.on("data", (chunk: Buffer) => (size += chunk.length));
      request.on("end", () => {
        got.bytes = size;
        json(200, { id: "abc123" });
      });
    } else if (request.method === "POST" && request.url === "/api/launch-code") {
      got.codes += 1;
      json(200, { code: `c${got.codes}`, url: `http://127.0.0.1:${(server.address() as AddressInfo).port}/open?code=c${got.codes}` });
    } else {
      response.setHeader("content-type", "text/html; charset=utf-8");
      response.setHeader("content-security-policy", "frame-ancestors 'none'");
      response.end("<!doctype html><title>reader</title><h1>signed in</h1>");
    }
  });
  return new Promise((done) => server.listen(0, "127.0.0.1", () => done(server)));
}

test("a reader that lets a browser in only by an address made for once opens in a tab of its own", async ({ lab, signedIn: page }) => {
  const got = { bytes: 0, codes: 0 };
  const server = await signingReader("s3cret", got);
  try {
    const port = (server.address() as AddressInfo).port;
    mkdirSync(join(lab.home, ".local/share/sunlight/data"), { recursive: true });
    writeFileSync(join(lab.home, ".local/share/sunlight/data/session.json"), JSON.stringify({ token: "s3cret", port, pid: 300 }));
    lab.review(300, "sunlight-server", port);
    shelve(lab, "paper.pdf");
    await openPaper(page, lab, "paper.pdf");
    await page.getByRole("button", { name: "Sunlight로 열기" }).click();
    await page.getByRole("dialog").getByRole("button", { name: "보내고 열기" }).click();
    await expect(page.getByRole("status")).toContainText("새 탭에서 열립니다");
    expect(got.bytes).toBeGreaterThan(tinyPdf(2).length);
    await expect(page.locator("iframe")).toHaveCount(0);

    const [tab] = await Promise.all([page.waitForEvent("popup"), page.getByRole("button", { name: "Sunlight 열기" }).click()]);
    await expect(tab).toHaveURL(new RegExp(`127\\.0\\.0\\.1:${port}/open\\?code=c\\d+&next=%2F%23%2Fpaper%2Fabc123$`));
    await expect(tab.getByRole("heading")).toHaveText("signed in");
  } finally {
    server.close();
  }
});
