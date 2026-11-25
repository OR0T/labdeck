import { createServer, type Server } from "node:http";
import type { AddressInfo } from "node:net";
import { expect, test } from "./fixtures";

/** A stand-in for tex-mcp-web: a summary, and a page to show in the frame. */
function fakePaper(): Promise<Server> {
  const server = createServer((request, response) => {
    if (request.url === "/paper") {
      response.setHeader("content-type", "application/json");
      response.end(JSON.stringify({ main_file: "main.tex", watch_dir: "/work/papers/fusion cell", compiling: false, comments: { open: 3, resolved: 1, archived: 0, stale: 0 } }));
    } else {
      response.setHeader("content-type", "text/html; charset=utf-8");
      response.end("<!doctype html><title>paper</title><h1>가짜 논문 검토 화면</h1>");
    }
  });
  return new Promise((done) => server.listen(0, "127.0.0.1", () => done(server)));
}

/** A port on which nothing listens. */
async function deadPort(): Promise<number> {
  const server = await fakePaper();
  const port = (server.address() as AddressInfo).port;
  await new Promise((done) => server.close(done));
  return port;
}

test("lists review servers and opens one inside the app", async ({ lab, signedIn: page }) => {
  const server = await fakePaper();
  try {
    const port = (server.address() as AddressInfo).port;
    lab.review(100, "tex-mcp", port);
    // Opened as labdeck.localhost, the app and the tools it relays are one site.
    await lab.signInOneSite(page);
    await page.goto(lab.oneSite);
    await page.getByRole("link", { name: "검토", exact: true }).click();
    await expect(page).toHaveURL(/\/reviews$/);
    const row = page.getByTestId("review").filter({ hasText: "main.tex" });
    await expect(row).toContainText("논문");
    await expect(row).toContainText("…/papers/fusion cell");
    await expect(row).toContainText("댓글 3");
    await expect(row).toContainText(String(port));
    await row.getByRole("link").click();

    await expect(page).toHaveURL(/\/reviews\/open\?/);
    await expect(page.getByRole("heading", { name: "main.tex" })).toBeVisible();
    await expect(page.frameLocator('iframe[title="main.tex"]').getByRole("heading", { name: "가짜 논문 검토 화면" })).toBeVisible();
    // Through labdeck's own port, under the tool's own name: nothing else has to be forwarded.
    const address = new RegExp(`^http://p${port}-[0-9a-f]{32}\\.labdeck\\.localhost:${lab.port}/$`);
    await expect(page.locator("iframe")).toHaveAttribute("src", address);
    await expect(page.getByRole("link", { name: "새 탭에서 열기" })).toHaveAttribute("href", address);
    // The frame keeps no cookie: the name alone is the pass, which is what a new tab gets too.
    expect((await page.context().cookies()).filter((cookie) => cookie.domain.startsWith("p"))).toEqual([]);
    // On a wide screen the sidebar has a link of the same name; this is the way back above the frame.
    await page.locator(".review-head").getByRole("link", { name: "검토", exact: true }).click();
    await expect(page).toHaveURL(/\/reviews$/);
  } finally {
    server.close();
  }
});

test("tells which port to forward when the review server cannot be reached", async ({ lab, signedIn: page }) => {
  const port = await deadPort();
  lab.review(200, "html-mcp", port);
  await page.goto(`${lab.url}/reviews`);
  // It does not answer the server either, so only its kind and port are known.
  const row = page.getByTestId("review");
  await expect(row).toContainText("슬라이드·보고서");
  await expect(row).toContainText(String(port));
  await row.getByRole("link").click();
  const hint = page.getByRole("alert");
  await expect(hint).toContainText(`포트 ${port}`);
  await expect(hint).toContainText(`ssh -L ${port}:localhost:${port}`);
  // Opened as plain localhost, the other way is offered: one port under labdeck.localhost.
  await expect(hint.getByRole("link")).toHaveAttribute("href", `http://labdeck.localhost:${lab.port}/reviews`);
  await expect(page.locator("iframe")).toHaveCount(0);
  await expect(page.getByRole("button", { name: "다시 확인" })).toBeVisible();
});

test("says so when no review server is running", async ({ lab, signedIn: page }) => {
  await page.goto(`${lab.url}/reviews`);
  await expect(page.getByText("돌고 있는 검토 서버가 없습니다")).toBeVisible();
});

test("opens only review servers that are on the list", async ({ lab, signedIn: page }) => {
  const server = await fakePaper();
  try {
    // Something else of mine listens there; a link naming its port must not put it in the frame.
    const port = (server.address() as AddressInfo).port;
    await page.goto(`${lab.url}/reviews/open?port=${port}&name=main.tex`);
    await expect(page.getByRole("alert")).toContainText("검토 서버가 없습니다");
    await expect(page.locator("iframe")).toHaveCount(0);
    await page.goto(`${lab.url}/reviews/open?port=abc`);
    await expect(page.getByRole("alert")).toContainText("검토 서버가 없습니다");
  } finally {
    server.close();
  }
});

test("lists a reader that tells nothing about itself by its title, and opens it", async ({ lab, signedIn: page }) => {
  const server = await fakePaper();
  try {
    const port = (server.address() as AddressInfo).port;
    lab.review(300, "sunlight", port);
    await page.goto(`${lab.url}/reviews`);
    const row = page.getByTestId("review").filter({ hasText: "Sunlight" });
    await expect(row).toContainText("리더");
    await row.getByRole("link").click();
    await expect(page.frameLocator('iframe[title="Sunlight"]').getByRole("heading", { name: "가짜 논문 검토 화면" })).toBeVisible();
  } finally {
    server.close();
  }
});

test("opened as plain localhost, a tool is reached at its own port", async ({ lab, signedIn: page }) => {
  const server = await fakePaper();
  try {
    const port = (server.address() as AddressInfo).port;
    lab.review(100, "tex-mcp", port);
    await page.goto(`${lab.url}/reviews`);
    await page.getByTestId("review").getByRole("link").click();
    await expect(page.frameLocator('iframe[title="main.tex"]').getByRole("heading", { name: "가짜 논문 검토 화면" })).toBeVisible();
    const host = new URL(lab.url).hostname;
    await expect(page.locator("iframe")).toHaveAttribute("src", `http://${host}:${port}/`);
    await expect(page.getByRole("link", { name: "새 탭에서 열기" })).toHaveAttribute("href", `http://${host}:${port}/`);
  } finally {
    server.close();
  }
});
