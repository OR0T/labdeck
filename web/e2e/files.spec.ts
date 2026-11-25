import { chmodSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { expect, test, type Lab } from "./fixtures";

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

test("folders open on a tap and the path leads back", async ({ lab, signedIn: page }) => {
  const root = tree(lab);
  await page.goto(at(lab, root));
  await expect(rows(page)).toHaveText([/runs/, /notes\.md/, /plot\.png/, /weights\.pt/]);
  for (const row of await rows(page).all()) {
    const { height } = (await row.boundingBox())!;
    expect(height).toBeGreaterThanOrEqual(48);
    expect(height).toBeLessThanOrEqual(56);
  }
  await expect(rows(page).nth(3)).toContainText("4 B");
  await rows(page).first().click();
  await rows(page).first().click();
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

test("a text file shows its end first and loads what comes before", async ({ lab, signedIn: page }) => {
  const root = tree(lab);
  const lines = Array.from({ length: 30000 }, (_, n) => `step ${String(n).padStart(6, "0")} loss 0.1234`);
  writeFileSync(join(root, "big.log"), lines.join("\n") + "\n");
  await page.goto(at(lab, root));
  await rows(page).filter({ hasText: "big.log" }).click();
  await expect(page).toHaveURL(/\/files\/view/);
  const text = page.getByTestId("file-text");
  await expect(text).toContainText("step 029999");
  await expect(text).not.toContainText("step 000000");
  // The newest lines are what a log is opened for.
  await expect.poll(() => text.evaluate((el) => el.scrollHeight - el.scrollTop - el.clientHeight)).toBeLessThan(40);
  const first = (await text.innerText()).split("\n")[0];
  expect(first).toMatch(/^step \d{6} loss 0\.1234$/);
  await page.getByRole("button", { name: "앞부분 더 보기" }).click();
  await page.getByRole("button", { name: "앞부분 더 보기" }).click();
  await expect(text).toContainText("step 000000");
  await expect(page.getByRole("button", { name: "앞부분 더 보기" })).toHaveCount(0);
  expect((await text.innerText()).split("\n").filter((l) => l.startsWith("step")).length).toBe(30000);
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

test("pictures and markdown are drawn, and markdown has its source", async ({ lab, signedIn: page }) => {
  const root = tree(lab);
  await page.goto(at(lab, root));
  await rows(page).filter({ hasText: "plot.png" }).click();
  const picture = page.getByRole("img", { name: "plot.png" });
  await expect(picture).toBeVisible();
  expect(await picture.evaluate((el: HTMLImageElement) => el.naturalWidth)).toBe(1);
  await page.goBack();
  await rows(page).filter({ hasText: "notes.md" }).click();
  await expect(page.getByRole("heading", { name: "실험 노트" })).toBeVisible();
  await expect(page.getByRole("table")).toBeVisible();
  await page.getByRole("button", { name: "원문" }).click();
  await expect(page.getByTestId("file-text")).toContainText("# 실험 노트");
});

test("a file that cannot be shown offers a download", async ({ lab, signedIn: page }) => {
  const root = tree(lab);
  await page.goto(at(lab, root));
  await rows(page).filter({ hasText: "weights.pt" }).click();
  await expect(page.getByText("이 형식은 여기서 볼 수 없습니다")).toBeVisible();
  const link = page.getByRole("link", { name: "내려받기" });
  await expect(link).toHaveAttribute("href", /download=1/);
  const response = await page.request.get(new URL((await link.getAttribute("href"))!, lab.url).toString());
  expect(response.headers()["content-disposition"]).toMatch(/^attachment/);
});

test("uploading adds the file and asks before replacing one", async ({ lab, signedIn: page }) => {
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

  await input.setInputFiles([{ name: "second.txt", mimeType: "text/plain", buffer: Buffer.from("replaced") }]);
  const dialog = page.getByRole("dialog");
  await expect(dialog).toContainText("second.txt");
  expect(readFileSync(join(root, "second.txt"), "utf8")).toBe("two");
  await dialog.getByRole("button", { name: "취소" }).click();
  await expect(dialog).toHaveCount(0);
  expect(readFileSync(join(root, "second.txt"), "utf8")).toBe("two");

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
    await page.waitForTimeout(1000);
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
  // The home folder answers late, after the remembered folder has been drawn.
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
