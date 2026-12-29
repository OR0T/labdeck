import { chmodSync, existsSync, mkdirSync, readFileSync, statSync, symlinkSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { createServer } from "node:http";
import { expect, freePort, keyHeader, test, type Lab } from "./fixtures";

// A 1×1 red PNG.
const PNG = Buffer.from("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8DwHwAFBQIAX8jx0gAAAABJRU5ErkJggg==", "base64");

function tree(lab: Lab): string {
  const root = join(lab.dir, "work");
  mkdirSync(join(root, "runs", "exp 1"), { recursive: true });
  writeFileSync(join(root, "runs", "exp 1", "train.log"), "epoch 1\nepoch 2\n");
  writeFileSync(join(root, "notes.md"), "# 실험 노트\n\n| a | b |\n|---|---|\n| 1 | 2 |\n");
  writeFileSync(join(root, "plot.png"), PNG);
  writeFileSync(join(root, ".secret"), "x");
  writeFileSync(join(root, "weights.pt"), Buffer.from([0, 1, 2, 3]));
  return root;
}

const at = (lab: Lab, path: string) => `${lab.url}/files?path=${encodeURIComponent(path)}`;
const rows = (page: import("@playwright/test").Page) => page.getByTestId("file-row");

async function openRow(locator: import("@playwright/test").Locator, isPhone: boolean) {
  if (isPhone) await locator.click();
  else await locator.dblclick();
}

test("the files tab starts at home and remembers the last folder", async ({ lab, signedIn: page }) => {
  const root = tree(lab);
  await page.getByRole("navigation", { name: "주 메뉴" }).getByRole("link", { name: "파일" }).click();
  await expect(page).toHaveURL(/\/files/);
  await expect(page.getByRole("navigation", { name: "경로" })).toContainText("home");
  await page.goto(at(lab, root));
  await expect(rows(page)).toHaveCount(4);
  await page.goto(`${lab.url}/`);
  await page.getByRole("navigation", { name: "주 메뉴" }).getByRole("link", { name: "파일" }).click();
  await expect(rows(page).first()).toContainText("runs");
});

test("folders open and breadcrumbs lead back", async ({ lab, signedIn: page }, testInfo) => {
  const isPhone = testInfo.project.name === "phone";
  const root = tree(lab);
  await page.goto(at(lab, root));
  await expect(rows(page)).toHaveText([/runs/, /notes\.md/, /plot\.png/, /weights\.pt/]);
  for (const row of await rows(page).all()) {
    const { height } = (await row.boundingBox())!;
    if (isPhone) {
      expect(height).toBeGreaterThanOrEqual(48);
      expect(height).toBeLessThanOrEqual(56);
    } else {
      expect(height).toBeGreaterThanOrEqual(36);
      expect(height).toBeLessThanOrEqual(48);
    }
  }
  await expect(rows(page).nth(3)).toContainText("4 B");
  await openRow(rows(page).first(), isPhone);
  await openRow(rows(page).first(), isPhone);
  await expect(rows(page)).toHaveText([/train\.log/]);
  await expect(page).toHaveURL(new RegExp(encodeURIComponent("exp 1")));
  await page.getByRole("navigation", { name: "경로" }).getByRole("link", { name: "work" }).click();
  await expect(rows(page)).toHaveCount(4);
  await page.goBack();
  await expect(rows(page)).toHaveText([/train\.log/]);
});

test("hidden files show only when asked", async ({ lab, signedIn: page }) => {
  await page.goto(at(lab, tree(lab)));
  await expect(rows(page)).toHaveCount(4);
  await page.getByRole("button", { name: "숨김 파일" }).click();
  await expect(rows(page)).toHaveCount(5);
  await expect(page.getByRole("button", { name: "숨김 파일" })).toHaveAttribute("aria-pressed", "true");
});

test("a folder that cannot be read says so", async ({ lab, signedIn: page }) => {
  await page.goto(at(lab, join(lab.dir, "nowhere")));
  await expect(page.getByRole("alert")).toContainText("없습니다");
  await page.getByRole("navigation", { name: "경로" }).getByRole("link", { name: "/", exact: true }).click();
  await expect(rows(page).first()).toBeVisible();
});

test("a long log shows its end first and reaches its start", async ({ lab, signedIn: page }, testInfo) => {
  const isPhone = testInfo.project.name === "phone";
  const root = tree(lab);
  const lines = Array.from({ length: 30000 }, (_, n) => `step ${String(n).padStart(6, "0")} loss 0.1234`);
  writeFileSync(join(root, "big.log"), lines.join("\n") + "\n");
  await page.goto(at(lab, root));
  await openRow(rows(page).filter({ hasText: "big.log" }), isPhone);
  await expect(page).toHaveURL(/\/files\/view/);
  const text = page.getByTestId("file-text");
  await expect(text).toContainText("step 029999");
  await expect(text).not.toContainText("step 000000");
  // The newest lines are what a log is opened for.
  await expect.poll(() => text.evaluate((el) => el.scrollHeight - el.scrollTop - el.clientHeight)).toBeLessThan(40);
  await page.getByRole("button", { name: "맨 위" }).click();
  await expect(text).toContainText("step 000000");
  await expect(text).not.toContainText("step 029999");
  // Only the lines near the screen are in the page.
  expect(await text.locator(".tx-row").count()).toBeLessThan(200);
});

test("refresh picks up what was appended", async ({ lab, signedIn: page }) => {
  const root = tree(lab);
  const log = join(root, "runs", "exp 1", "train.log");
  await page.goto(`${lab.url}/files/view?path=${encodeURIComponent(log)}`);
  await expect(page.getByTestId("file-text")).toContainText("epoch 2");
  writeFileSync(log, "epoch 1\nepoch 2\nepoch 3\n");
  await page.getByRole("button", { name: "새로 고침" }).click();
  await expect(page.getByTestId("file-text")).toContainText("epoch 3");
});

test("pictures and markdown are drawn, and markdown has its source", async ({ lab, signedIn: page }, testInfo) => {
  const isPhone = testInfo.project.name === "phone";
  const root = tree(lab);
  await page.goto(at(lab, root));
  await openRow(rows(page).filter({ hasText: "plot.png" }), isPhone);
  const picture = page.getByRole("img", { name: "plot.png" });
  await expect(picture).toBeVisible();
  expect(await picture.evaluate((el: HTMLImageElement) => el.naturalWidth)).toBe(1);
  await page.goBack();
  await openRow(rows(page).filter({ hasText: "notes.md" }), isPhone);
  await expect(page.getByRole("heading", { name: "실험 노트" })).toBeVisible();
  await expect(page.getByRole("table")).toBeVisible();
  await page.getByRole("button", { name: "원문" }).click();
  await expect(page.getByTestId("file-text")).toContainText("# 실험 노트");
});

test("a file that cannot be shown offers a download", async ({ lab, signedIn: page }, testInfo) => {
  const isPhone = testInfo.project.name === "phone";
  const root = tree(lab);
  await page.goto(at(lab, root));
  await openRow(rows(page).filter({ hasText: "weights.pt" }), isPhone);
  await expect(page.getByText("이 형식은 여기서 볼 수 없습니다")).toBeVisible();
  const [saved] = await Promise.all([page.waitForEvent("download"), page.getByRole("button", { name: "내려받기" }).click()]);
  expect(saved.suggestedFilename()).toBe("weights.pt");
  expect(saved.url()).toMatch(/download=1&ticket=/);
  expect(saved.url()).not.toMatch(/key=/);
  expect((await page.request.get(saved.url())).status()).toBe(401);
});

test("uploading adds the file and asks before replacing or keeping both", async ({ lab, signedIn: page }) => {
  const root = tree(lab);
  await page.goto(at(lab, root));
  await expect(rows(page)).toHaveCount(4);
  const input = page.getByLabel("파일 올리기");
  await input.setInputFiles([
    { name: "결과 표.csv", mimeType: "text/csv", buffer: Buffer.from("a,b\n1,2\n") },
    { name: "second.txt", mimeType: "text/plain", buffer: Buffer.from("two") },
  ]);
  await expect(rows(page).filter({ hasText: "결과 표.csv" })).toBeVisible();
  await expect(rows(page).filter({ hasText: "second.txt" })).toBeVisible();
  expect(readFileSync(join(root, "결과 표.csv"), "utf8")).toBe("a,b\n1,2\n");

  // Conflict -> Cancel leaves file unchanged
  await input.setInputFiles([{ name: "second.txt", mimeType: "text/plain", buffer: Buffer.from("replaced") }]);
  const dialog = page.getByRole("dialog");
  await expect(dialog).toContainText("second.txt");
  expect(readFileSync(join(root, "second.txt"), "utf8")).toBe("two");
  await dialog.getByRole("button", { name: "취소" }).click();
  await expect(dialog).toHaveCount(0);
  expect(readFileSync(join(root, "second.txt"), "utf8")).toBe("two");

  // Conflict -> Keep both creates "second (1).txt"
  await input.setInputFiles([{ name: "second.txt", mimeType: "text/plain", buffer: Buffer.from("kept-copy") }]);
  await page.getByRole("dialog").getByRole("button", { name: "둘 다 유지" }).click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect.poll(() => existsSync(join(root, "second (1).txt"))).toBe(true);
  expect(readFileSync(join(root, "second (1).txt"), "utf8")).toBe("kept-copy");
  expect(readFileSync(join(root, "second.txt"), "utf8")).toBe("two");

  // Conflict -> Replace overwrites
  await input.setInputFiles([{ name: "second.txt", mimeType: "text/plain", buffer: Buffer.from("replaced") }]);
  await page.getByRole("dialog").getByRole("button", { name: "덮어쓰기" }).click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect.poll(() => readFileSync(join(root, "second.txt"), "utf8")).toBe("replaced");
});

test("the session menu opens the folder of the pane", async ({ lab, signedIn: page }) => {
  const root = tree(lab);
  lab.tmux("new-session", "-d", "-s", "inwork", "-c", root, "-n", "w", "/bin/sh");
  await page.goto(`${lab.url}/s/inwork`);
  await expect(page.getByTestId("terminal")).toBeVisible();
  await page.getByRole("button", { name: "세션 메뉴" }).click();
  await page.getByRole("button", { name: "이 pane의 폴더 열기" }).click();
  await expect(page).toHaveURL(/\/files\?path=/);
  await expect(rows(page)).toHaveText([/runs/, /notes\.md/, /plot\.png/, /weights\.pt/]);
});

test("an upload that fails leaves its reason on screen", async ({ lab, signedIn: page }) => {
  const root = tree(lab);
  await page.goto(at(lab, root));
  await expect(rows(page)).toHaveCount(4);
  chmodSync(root, 0o555);
  try {
    await page.getByLabel("파일 올리기").setInputFiles([{ name: "new.txt", mimeType: "text/plain", buffer: Buffer.from("x") }]);
    const alert = page.getByRole("alert");
    await expect(alert).toContainText("쓸 권한이 없습니다");
    await page.waitForTimeout(600);
    await expect(alert).toContainText("쓸 권한이 없습니다");
    await expect(rows(page)).toHaveCount(4);
  } finally {
    chmodSync(root, 0o755);
  }
});

test("a slow listing of another folder does not replace the one on screen", async ({ lab, signedIn: page }) => {
  const root = tree(lab);
  await page.goto(at(lab, root));
  await expect(rows(page)).toHaveCount(4);
  await page.route(/\/api\/files\/list$/, async (route) => {
    await new Promise((done) => setTimeout(done, 700));
    await route.continue();
  });
  await page.goto(`${lab.url}/files`);
  await expect(rows(page)).toHaveCount(4);
  await page.waitForTimeout(1200);
  await expect(rows(page)).toHaveCount(4);
  await expect(page).toHaveURL(new RegExp(encodeURIComponent(root).replace(/[.*+?^${}()|[\]\\]/g, "\\$&")));
});

test("a picture of markup opened as a page sends its keyed address to no other port", async ({ lab, signedIn: page }) => {
  const asked: string[] = [];
  const other = createServer((request, response) => {
    asked.push(`${request.url} ${request.headers.referer ?? ""}`);
    response.end();
  });
  const port = await freePort();
  await new Promise<void>((done) => other.listen(port, "127.0.0.1", done));
  const root = tree(lab);
  const svg = join(root, "fig.svg");
  writeFileSync(svg, `<svg xmlns="http://www.w3.org/2000/svg" referrerpolicy="unsafe-url"><image href="http://localhost:${port}/x.png" width="10" height="10"/><style>@import url("http://localhost:${port}/x.css");</style></svg>`);
  const key = (await keyHeader(page))["x-labdeck-key"];
  await page.goto(`${lab.url}/api/files/content?path=${encodeURIComponent(svg)}&key=${key}`);
  await page.waitForTimeout(500);
  other.close();
  expect(asked).toEqual([]);
});

test("new folder, F2 inline rename, trash, undo, and grid view work", async ({ lab, signedIn: page }, testInfo) => {
  test.skip(testInfo.project.name === "phone", "desktop/tablet keyboard and sidebar flow");
  const root = tree(lab);
  await page.goto(at(lab, root));
  await expect(rows(page)).toHaveCount(4);

  // Create new folder
  await page.getByRole("button", { name: "새 폴더" }).click();
  const dialog = page.getByRole("dialog");
  await dialog.getByRole("textbox").fill("models");
  await dialog.getByRole("button", { name: "만들기" }).click();
  await expect(rows(page).filter({ hasText: "models" })).toBeVisible();

  // Select models and rename via F2
  await rows(page).filter({ hasText: "models" }).click();
  await page.keyboard.press("F2");
  const renameBox = page.getByRole("textbox", { name: "이름 바꾸기" });
  await expect(renameBox).toBeVisible();
  await renameBox.fill("checkpoints");
  await renameBox.press("Enter");
  await expect(rows(page).filter({ hasText: "checkpoints" })).toBeVisible();
  expect(existsSync(join(root, "checkpoints"))).toBe(true);

  // Undo rename via Cmd/Ctrl+Z
  await page.keyboard.press("Control+z");
  await expect(rows(page).filter({ hasText: "models" })).toBeVisible();

  // Trash via Delete key, then undo
  await rows(page).filter({ hasText: "models" }).click();
  await page.keyboard.press("Delete");
  await expect(rows(page).filter({ hasText: "models" })).toHaveCount(0);
  await page.getByTestId("undo-banner").getByRole("button", { name: "되돌리기" }).click();
  await expect(rows(page).filter({ hasText: "models" })).toBeVisible();

  // Switch to Grid view and verify image thumbnail
  await page.getByRole("button", { name: "격자 보기" }).click();
  await expect(page.locator(".grid-card .grid-thumb img").first()).toBeVisible();
  await page.getByRole("button", { name: "목록 보기" }).click();
});

test("context menu, Get Info chmod, bookmarks, editable path, and search work", async ({ lab, signedIn: page }, testInfo) => {
  test.skip(testInfo.project.name === "phone", "desktop/tablet flow");
  const root = tree(lab);
  const script = join(root, "run.sh");
  writeFileSync(script, "#!/bin/sh\necho ok\n");
  chmodSync(script, 0o644);
  // Add an NFD Korean file for search verification
  writeFileSync(join(root, "runs", "\u1100\u1161\u1102\u1161.txt"), "korean");

  await page.goto(at(lab, root));
  await expect(rows(page).filter({ hasText: "run.sh" })).toBeVisible();

  // Context menu -> Get Info -> chmod +x for owner
  await rows(page).filter({ hasText: "run.sh" }).click({ button: "right" });
  const menu = page.getByRole("menu");
  await expect(menu).toBeVisible();
  await menu.getByRole("menuitem", { name: /정보 보기/ }).click();
  const info = page.getByRole("dialog", { name: "정보" });
  await expect(info).toContainText("rw-r--r--");
  await info.getByRole("checkbox", { name: "소유자 실행" }).check();
  await info.getByRole("button", { name: "권한 적용" }).click();
  await expect.poll(() => statSync(script).mode & 0o777).toBe(0o744);
  await info.getByRole("button", { name: "취소" }).click();

  // Bookmark current folder
  await page.getByRole("button", { name: "현재 폴더 책갈피 추가" }).click();
  await expect(page.getByRole("complementary", { name: "위치 사이드바" })).toContainText("work");

  // Streamed search finds NFD Korean file with NFC query
  const search = page.getByRole("searchbox", { name: "파일 이름 검색" });
  await search.fill("가나");
  await expect(page.locator(".search-hit-row")).toHaveCount(1);
  await page.getByRole("button", { name: "검색 지우기" }).first().click();

  // Editable path bar navigates
  await page.getByRole("button", { name: "경로 입력" }).click();
  const pathInput = page.getByRole("textbox", { name: "이동할 경로" });
  await pathInput.fill(join(root, "runs"));
  await pathInput.press("Enter");
  await expect(rows(page).filter({ hasText: "exp 1" })).toBeVisible();
});

test("Quick Look previews CSV, code, sandboxed HTML, cycles with arrows, and edits with ETag conflict check", async ({ lab, signedIn: page }, testInfo) => {
  test.skip(testInfo.project.name === "phone", "desktop/tablet Quick Look flow");
  const root = tree(lab);
  writeFileSync(join(root, "data.csv"), "model,loss\nbase,0.42\nours,0.31\n");
  writeFileSync(join(root, "demo.html"), "<html><body><h1>Safe</h1><script>window.parent.postMessage('XSS','*');</script></body></html>");
  writeFileSync(join(root, "edit.py"), "def hello():\n    return 1\n");

  await page.goto(at(lab, root));
  // Open Quick Look on data.csv via Space
  await rows(page).filter({ hasText: "data.csv" }).click();
  await page.keyboard.press("Space");
  const ql = page.getByRole("dialog", { name: /빠른 보기/ });
  await expect(ql).toBeVisible();
  await expect(ql.locator(".csv-table")).toContainText("0.31");

  // Arrow right cycles to next file
  const firstTitle = await ql.locator("h2").innerText();
  await page.keyboard.press("ArrowRight");
  await expect(ql.locator("h2")).not.toHaveText(firstTitle);
  await page.keyboard.press("Escape");
  await expect(ql).toHaveCount(0);

  // Open demo.html in Quick Look and verify iframe has empty sandbox (no script execution)
  await rows(page).filter({ hasText: "demo.html" }).click();
  await page.keyboard.press("Space");
  const htmlQl = page.getByRole("dialog", { name: /빠른 보기/ });
  await expect(htmlQl.locator("iframe")).toHaveAttribute("sandbox", "");
  await page.keyboard.press("Escape");

  // Open edit.py in Quick Look, verify syntax highlighting, edit, trigger disk change conflict, then force save
  await rows(page).filter({ hasText: "edit.py" }).click();
  await page.keyboard.press("Space");
  const editQl = page.getByRole("dialog", { name: /빠른 보기/ });
  await expect(editQl.locator(".tok-kw")).toContainText(["def"]);
  await editQl.getByRole("button", { name: "편집" }).click();
  const textarea = editQl.getByRole("textbox", { name: "편집 중" });
  await textarea.fill("def hello():\n    return 2\n");
  // Simulate concurrent disk modification
  writeFileSync(join(root, "edit.py"), "def hello():\n    return 99\n");
  await editQl.getByRole("button", { name: "저장" }).click();
  await expect(editQl.getByRole("alert")).toContainText("디스크에서 변경");
  await editQl.getByRole("button", { name: "내 내용으로 덮어쓰기" }).click();
  await expect.poll(() => readFileSync(join(root, "edit.py"), "utf8")).toBe("def hello():\n    return 2\n");
});

test("phone has Places sheet and 44px touch targets", async ({ lab, signedIn: page }, testInfo) => {
  test.skip(testInfo.project.name !== "phone", "phone-only layout test");
  const root = tree(lab);
  await page.goto(at(lab, root));
  // No persistent sidebar on phone
  await expect(page.locator(".files-body > .files-sidebar")).toHaveCount(0);
  // Open Places sheet
  const placesBtn = page.getByRole("button", { name: "위치" });
  const box = (await placesBtn.boundingBox())!;
  expect(box.width).toBeGreaterThanOrEqual(44);
  expect(box.height).toBeGreaterThanOrEqual(44);
  await placesBtn.click();
  await expect(page.getByRole("group", { name: "위치" })).toBeVisible();
  await expect(page.getByRole("button", { name: "휴지통" })).toBeVisible();
});

test("HTML and Markdown previews block external requests, CP949/CRLF edits round-trip, and symlinks cannot be edited", async ({ lab, signedIn: page }, testInfo) => {
  test.skip(testInfo.project.name === "phone", "desktop/tablet Quick Look safety flow");
  const asked: string[] = [];
  const other = createServer((req, res) => {
    asked.push(req.url ?? "");
    res.end();
  });
  const port = await freePort();
  await new Promise<void>((done) => other.listen(port, "127.0.0.1", done));

  const root = tree(lab);
  writeFileSync(
    join(root, "leak.html"),
    `<html><body><h1>Safe</h1><img src="http://localhost:${port}/img.png"><style>@import url("http://localhost:${port}/a.css");</style><script>fetch("http://localhost:${port}/js")</script></body></html>`,
  );
  writeFileSync(
    join(root, "leak.md"),
    `# Notes\n\n![pixel](http://localhost:${port}/md.png)\n\n[x](javascript:alert(1))\n\n<script>fetch("http://localhost:${port}/mdjs")</script>`,
  );
  // CP949: "가갂\r\n나" (no trailing newline)
  const cp949Path = join(root, "cp949.txt");
  writeFileSync(cp949Path, Buffer.from([0xb0, 0xa1, 0x81, 0x41, 0x0d, 0x0a, 0xb3, 0xaa]));
  const realTarget = join(root, "target.txt");
  writeFileSync(realTarget, "real");
  symlinkSync(realTarget, join(root, "sym.txt"));

  await page.goto(at(lab, root));

  // HTML preview makes zero requests to other port
  await rows(page).filter({ hasText: "leak.html" }).click();
  await page.keyboard.press("Space");
  await expect(page.getByRole("dialog", { name: /빠른 보기/ }).locator("iframe")).toHaveAttribute("referrerpolicy", "no-referrer");
  await page.waitForTimeout(300);
  await page.keyboard.press("Escape");

  // Markdown preview makes zero requests to other port
  await rows(page).filter({ hasText: "leak.md" }).click();
  await page.keyboard.press("Space");
  await expect(page.getByRole("dialog", { name: /빠른 보기/ }).getByRole("heading", { name: "Notes" })).toBeVisible();
  await page.waitForTimeout(300);
  await page.keyboard.press("Escape");

  other.close();
  expect(asked).toEqual([]);

  // CP949 + CRLF + no final newline round-trip edit
  await rows(page).filter({ hasText: "cp949.txt" }).click();
  await page.keyboard.press("Space");
  const cpQl = page.getByRole("dialog", { name: /빠른 보기/ });
  await expect(cpQl).toContainText("가갂");
  await cpQl.getByRole("button", { name: "편집" }).click();
  const ta = cpQl.getByRole("textbox", { name: "편집 중" });
  await expect(ta).toHaveValue("가갂\n나");
  await ta.fill("가갂\n다");
  await cpQl.getByRole("button", { name: "저장" }).click();
  await expect(cpQl).toContainText("저장됨");
  await expect.poll(() => Buffer.compare(readFileSync(cp949Path), Buffer.from([0xb0, 0xa1, 0x81, 0x41, 0x0d, 0x0a, 0xb4, 0xd9]))).toBe(0);
  await page.keyboard.press("Escape");
  await expect(cpQl).toHaveCount(0);

  // Symlinked file has Edit disabled
  await rows(page).filter({ hasText: "sym.txt" }).click();
  await page.keyboard.press("Space");
  const symQl = page.getByRole("dialog", { name: /빠른 보기/ });
  await expect(symQl.getByRole("button", { name: "편집" })).toBeDisabled();
  await page.keyboard.press("Escape");
});

test("Enter on a button presses it and leaves the picked file closed", async ({ lab, signedIn: page }, testInfo) => {
  test.skip(testInfo.project.name === "phone", "with a keyboard");
  await page.goto(at(lab, tree(lab)));
  await rows(page).filter({ hasText: "notes.md" }).click();
  const button = page.getByRole("button", { name: "새 폴더" }).first();
  await button.focus();
  await page.keyboard.press("Enter");
  await expect(page.getByRole("dialog")).toHaveCount(1);
  await expect(page.getByRole("dialog")).not.toContainText("실험 노트");
  await page.keyboard.press("Escape");
  // On the list it opens the file, as before.
  await rows(page).filter({ hasText: "notes.md" }).click();
  await page.keyboard.press(" ");
  await expect(page.getByRole("dialog")).toContainText("실험 노트");
});

test("the browser asks before the page is left with a file still going up", async ({ lab, signedIn: page }) => {
  await page.goto(at(lab, tree(lab)));
  await expect(rows(page)).toHaveCount(4);
  const asks = () =>
    page.evaluate(() => {
      const leaving = new Event("beforeunload", { cancelable: true });
      dispatchEvent(leaving);
      return leaving.defaultPrevented;
    });
  let go = () => undefined as void;
  const held = new Promise<void>((done) => (go = done));
  await page.route(/\/api\/files\/content/, async (route) => {
    await held;
    await route.continue();
  });
  expect(await asks()).toBe(false);
  await page.getByLabel("파일 올리기").setInputFiles([{ name: "slow.txt", mimeType: "text/plain", buffer: Buffer.from("x") }]);
  await expect.poll(asks).toBe(true);
  go();
  await expect(rows(page).filter({ hasText: "slow.txt" })).toBeVisible();
  await expect.poll(asks).toBe(false);
});

test("a long table is drawn as it is scrolled to, to its last row", async ({ lab, signedIn: page }) => {
  const root = tree(lab);
  writeFileSync(join(root, "sweep.csv"), `n,delay\n${Array.from({ length: 1000 }, (_, i) => `${i + 1},d${i + 1}`).join("\n")}\n`);
  await page.goto(`${lab.url}/files/view?path=${encodeURIComponent(join(root, "sweep.csv"))}`);
  const drawn = page.locator(".csv-table tbody tr");
  await expect(drawn).toHaveCount(300);
  await expect(async () => {
    await page.locator(".fileview-csv").evaluate((table) => table.scrollTo(0, table.scrollHeight));
    await expect(drawn).toHaveCount(1000, { timeout: 300 });
  }).toPass();
  await expect(page.getByRole("cell", { name: "d1000", exact: true })).toBeVisible();
});

test("a text being edited is there again after the browser ended the page, and is saved over nothing newer", async ({ lab, signedIn: page }) => {
  const root = tree(lab);
  const file = join(root, "run.sh");
  writeFileSync(file, "echo old\n");
  const view = `${lab.url}/files/view?path=${encodeURIComponent(file)}`;
  await page.goto(view);
  await page.getByRole("button", { name: "편집", exact: true }).click();
  await page.locator("textarea").fill("echo new\n");
  await page.waitForTimeout(800);
  // Ended as a system short of memory does it: another page of the same browser, nothing asked.
  const next = await page.context().newPage();
  await page.close({ runBeforeUnload: false });
  await next.goto(view);
  await expect(next.locator("textarea")).toHaveValue("echo new\n");
  await expect(next.getByText("저장하지 않은 수정을 이어서 엽니다.")).toBeVisible();
  await next.keyboard.press("Control+s");
  await expect.poll(() => readFileSync(file, "utf8")).toBe("echo new\n");
  // The file is written a moment before the page hears of it and lets the kept text go.
  await expect(next.getByText("저장됨", { exact: true })).toBeVisible();
  await next.reload();
  await expect(next.getByText("echo new")).toBeVisible();
  await expect(next.locator("textarea")).toHaveCount(0);
});

test("a text brought back and let go shows the file as it is now", async ({ lab, signedIn: page }) => {
  const file = join(tree(lab), "notes.md");
  writeFileSync(file, "first\n");
  const view = `${lab.url}/files/view?path=${encodeURIComponent(file)}`;
  await page.goto(view);
  await page.getByRole("button", { name: "편집", exact: true }).click();
  await page.locator("textarea").fill("mine\n");
  await page.waitForTimeout(800);
  const next = await page.context().newPage();
  await page.close({ runBeforeUnload: false });
  writeFileSync(file, "written by another\n");
  await next.goto(view);
  await expect(next.locator("textarea")).toHaveValue("mine\n");
  await next.getByRole("button", { name: "변경 취소" }).click();
  await expect(next.getByText("written by another")).toBeVisible();
  await expect(next.getByText("first")).toHaveCount(0);
});

test("after a button was pressed, the arrows and Enter are for the list again", async ({ lab, signedIn: page }) => {
  const root = tree(lab);
  writeFileSync(join(root, "zz-last.txt"), "opened by Enter\n");
  await page.goto(`${lab.url}/files?path=${encodeURIComponent(root)}`);
  await expect(page.getByText("zz-last.txt")).toBeVisible();
  await page.locator("button:visible").last().focus();
  await page.keyboard.press("End");
  await page.keyboard.press("Enter");
  await expect(page.getByText("opened by Enter")).toBeVisible();
});

test("a folder dropped on a folder of the list that has one of its name is asked about first", async ({ lab, signedIn: page }) => {
  const root = tree(lab);
  await page.goto(at(lab, root));
  await rows(page).filter({ hasText: "runs" }).first().evaluate((row) => {
    let read = false;
    const file = { isFile: true, isDirectory: false, name: "new.txt", file: (give: (file: File) => void) => give(new File(["new"], "new.txt")) };
    const folder = { isFile: false, isDirectory: true, name: "exp 1", createReader: () => ({ readEntries: (give: (all: unknown[]) => void) => (give(read ? [] : [file]), (read = true)) }) };
    const drop = new Event("drop", { bubbles: true, cancelable: true });
    Object.defineProperty(drop, "dataTransfer", { value: { types: ["Files"], files: [], items: [{ kind: "file", webkitGetAsEntry: () => folder }], getData: () => "" } });
    row.dispatchEvent(drop);
  });
  await expect(page.getByRole("dialog", { name: "폴더 병합 확인" })).toBeVisible();
  expect(existsSync(join(root, "runs", "exp 1", "new.txt"))).toBe(false);
  await page.getByRole("button", { name: "합쳐서 올리기" }).click();
  await expect.poll(() => existsSync(join(root, "runs", "exp 1", "new.txt"))).toBe(true);
  expect(existsSync(join(root, "runs", "exp 1", "train.log"))).toBe(true);
});

test("what was cut can still be pasted after another file was dragged away", async ({ lab, signedIn: page }, testInfo) => {
  test.skip(testInfo.project.name === "phone", "a mouse drags");
  const root = tree(lab);
  await page.goto(at(lab, root));
  await rows(page).filter({ hasText: "notes.md" }).first().click();
  await page.keyboard.press("Control+x");
  await rows(page).filter({ hasText: "plot.png" }).first().dragTo(rows(page).filter({ hasText: "runs" }).first());
  await expect.poll(() => existsSync(join(root, "runs", "plot.png"))).toBe(true);
  await rows(page).filter({ hasText: "runs" }).first().dblclick();
  await expect(rows(page).filter({ hasText: "plot.png" })).toBeVisible();
  await page.keyboard.press("Control+v");
  await expect.poll(() => existsSync(join(root, "runs", "notes.md"))).toBe(true);
});
