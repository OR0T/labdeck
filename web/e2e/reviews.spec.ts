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
    // One table for each tool, as the review hub shows them: name, folder, port, state.
    const group = page.getByRole("region", { name: "LaTeX 논문 (tex-mcp)" });
    await expect(group.getByRole("heading")).toContainText("1");
    await expect(group.getByRole("columnheader")).toHaveText(["이름", "내용", "포트", "상태"]);
    const row = group.getByTestId("review");
    await expect(row.getByRole("link")).toHaveText("fusion cell");
    await expect(row).toContainText("…/papers/fusion cell");
    await expect(row).toContainText("댓글 3");
    await expect(row).toContainText(String(port));
    await expect(row).toContainText("켜짐");
    await row.getByRole("link").click();

    await expect(page).toHaveURL(/\/reviews\/open\?/);
    // A phone names it over the page; a wide screen has it as the tab that is open.
    if ((page.viewportSize()?.width ?? 0) < 900) await expect(page.getByRole("heading", { name: "fusion cell" })).toBeVisible();
    else await expect(page.getByRole("tab", { name: "fusion cell" })).toHaveAttribute("aria-selected", "true");
    await expect(page.frameLocator('iframe[title="fusion cell"]').getByRole("heading", { name: "가짜 논문 검토 화면" })).toBeVisible();
    // Through labdeck's own port, under the tool's own name: nothing else has to be forwarded.
    const address = new RegExp(`^http://p${port}-[0-9a-f]{32}\\.labdeck\\.localhost:${lab.port}/$`);
    await expect(page.locator("iframe")).toHaveAttribute("src", address);
    await expect(page.getByRole("link", { name: "새 탭에서 열기" })).toHaveAttribute("href", address);
    // The frame keeps no cookie: the name alone is the pass, which is what a new tab gets too.
    expect((await page.context().cookies()).filter((cookie) => cookie.domain.startsWith("p"))).toEqual([]);
    // The way back is above the frame: a button on a phone, the first thing on the tab line on a wide screen.
    await page.locator(".review-head, .session-tabs").getByRole("link", { name: "검토", exact: true }).first().click();
    await expect(page).toHaveURL(/\/reviews$/);
  } finally {
    server.close();
  }
});

test("opened as localhost, a tool still comes through the app's own port", async ({ lab, signedIn: page }) => {
  const server = await fakePaper();
  try {
    const port = (server.address() as AddressInfo).port;
    lab.review(100, "tex-mcp", port);
    await page.goto(`${lab.url}/reviews/open?port=${port}&name=main.tex`);
    await expect(page.frameLocator('iframe[title="main.tex"]').getByRole("heading", { name: "가짜 논문 검토 화면" })).toBeVisible();
    await expect(page.locator("iframe")).toHaveAttribute("src", new RegExp(`^http://p${port}-[0-9a-f]{32}\\.labdeck\\.localhost:${lab.port}/$`));
  } finally {
    server.close();
  }
});

test("tells which port to forward when the review server cannot be reached", async ({ lab, signedIn: page }) => {
  const port = await deadPort();
  lab.review(200, "html-mcp", port);
  await page.goto(`${lab.url}/reviews`);
  // It does not answer the server either, so only its kind and port are known.
  const row = page.getByRole("region", { name: "HTML 페이지 (html-mcp)" }).getByTestId("review");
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

test("leaves the reader out of the list, where only what is reviewed belongs", async ({ lab, signedIn: page }) => {
  const server = await fakePaper();
  const paper = await fakePaper();
  try {
    lab.review(300, "sunlight", (server.address() as AddressInfo).port);
    lab.review(100, "tex-mcp", (paper.address() as AddressInfo).port);
    await page.goto(`${lab.url}/reviews`);
    await expect(page.getByTestId("review")).toHaveCount(1);
    await expect(page.getByRole("main")).not.toContainText("Sunlight");
  } finally {
    server.close();
    paper.close();
  }
});


/** A stand-in for a review server of the paper in `folder`. */
function paperIn(folder: string): Promise<Server> {
  const server = createServer((request, response) => {
    if (request.url === "/paper") {
      response.setHeader("content-type", "application/json");
      response.end(JSON.stringify({ main_file: "main.tex", watch_dir: folder, compiling: false, comments: { open: 0, resolved: 0, archived: 0, stale: 0 } }));
    } else {
      response.setHeader("content-type", "text/html; charset=utf-8");
      response.end(`<!doctype html><title>paper</title><h1>${folder}</h1>`);
    }
  });
  return new Promise((done) => server.listen(0, "127.0.0.1", () => done(server)));
}

test("on a wide screen what is reviewed is a row of tabs, and the reader is not among them", async ({ lab, signedIn: page, viewport }) => {
  const [one, two, reader] = [await paperIn("/work/alpha"), await paperIn("/work/beta"), await fakePaper()];
  try {
    lab.review(100, "tex-mcp", (one.address() as AddressInfo).port);
    lab.review(101, "tex-mcp", (two.address() as AddressInfo).port);
    lab.review(300, "sunlight", (reader.address() as AddressInfo).port);
    await lab.signInOneSite(page);
    await page.goto(`${lab.oneSite}/reviews`);
    await page.getByRole("link", { name: "alpha" }).click();
    await expect(page.frameLocator('iframe[title="alpha"]').getByRole("heading", { name: "/work/alpha" })).toBeVisible();
    const tabs = page.getByRole("tablist", { name: "검토" });
    if ((viewport?.width ?? 0) < 900) {
      await expect(tabs).toHaveCount(0);
      return;
    }
    await expect(tabs.getByRole("tab")).toHaveText(["alpha", "beta"]);
    await expect(tabs.getByRole("tab", { name: "alpha" })).toHaveAttribute("aria-selected", "true");
    await tabs.getByRole("tab", { name: "beta" }).click();
    await expect(page.frameLocator('iframe[title="beta"]').getByRole("heading", { name: "/work/beta" })).toBeVisible();
    await expect(tabs.getByRole("tab", { name: "beta" })).toHaveAttribute("aria-selected", "true");
    // Command with a number, as in the terminal.
    await page.locator("body").click({ position: { x: 5, y: 5 } });
    await page.keyboard.press("Meta+1");
    await expect(page.frameLocator('iframe[title="alpha"]').getByRole("heading", { name: "/work/alpha" })).toBeVisible();
  } finally {
    for (const server of [one, two, reader]) server.close();
  }
});
