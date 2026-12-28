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
    await page.getByRole("link", { name: "페이지", exact: true }).click();
    await expect(page).toHaveURL(/\/reviews$/);
    // One table for each tool, as the review hub shows them: name, folder, port, state.
    const group = page.getByRole("region", { name: "TeX (tex-mcp)" });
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
    // The tool is told with the name, as the same paper can be under both: over the page on a
    // phone, before the tabs of its own group on a wide screen.
    if ((page.viewportSize()?.width ?? 0) < 900) await expect(page.getByRole("heading", { name: "fusion cell" })).toContainText("TeX");
    else await expect(page.getByRole("tablist", { name: "TeX" }).getByRole("tab", { name: "fusion cell" })).toHaveAttribute("aria-selected", "true");
    await expect(page.frameLocator('iframe[title="fusion cell"]').getByRole("heading", { name: "가짜 논문 검토 화면" })).toBeVisible();
    // Through labdeck's own port, under the tool's own name: nothing else has to be forwarded.
    const address = new RegExp(`^http://p${port}-[0-9a-f]{32}\\.labdeck\\.localhost:${lab.port}/$`);
    await expect(page.locator("iframe")).toHaveAttribute("src", address);
    await expect(page.getByRole("link", { name: "새 탭에서 열기" })).toHaveAttribute("href", address);
    // The frame keeps no cookie: the name alone is the pass, which is what a new tab gets too.
    expect((await page.context().cookies()).filter((cookie) => cookie.domain.startsWith("p"))).toEqual([]);
    // On a wide screen the sidebar has a link of the same name; this is the way back above the frame.
    await page.locator(".review-head, .review-tabs").getByRole("link", { name: "페이지", exact: true }).click();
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
  const row = page.getByRole("region", { name: "HTML (html-mcp)" }).getByTestId("review");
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
  await expect(page.getByText("띄워 둔 페이지가 없습니다")).toBeVisible();
});

test("opens only review servers that are on the list", async ({ lab, signedIn: page }) => {
  const server = await fakePaper();
  try {
    // Something else of mine listens there; a link naming its port must not put it in the frame.
    const port = (server.address() as AddressInfo).port;
    await page.goto(`${lab.url}/reviews/open?port=${port}&name=main.tex`);
    await expect(page.getByRole("alert")).toContainText("띄워 둔 페이지가 없습니다");
    await expect(page.locator("iframe")).toHaveCount(0);
    // Started since, it opens in the same window.
    lab.review(201, "tex-mcp", port);
    await page.getByRole("button", { name: "다시 확인" }).click();
    await expect(page.locator("iframe")).toHaveCount(1);
    await page.goto(`${lab.url}/reviews/open?port=abc`);
    await expect(page.getByRole("alert")).toContainText("띄워 둔 페이지가 없습니다");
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

test("with a mouse, the tabs over a document are a thin edge that opens while the pointer is on it", async ({ lab, signedIn: _setUp, browser }) => {
  const [one, two] = [await paperIn("/work/alpha"), await paperIn("/work/beta")];
  const context = await browser.newContext({ viewport: { width: 1400, height: 900 }, hasTouch: false });
  try {
    lab.review(100, "tex-mcp", (one.address() as AddressInfo).port);
    lab.review(101, "tex-mcp", (two.address() as AddressInfo).port);
    const page = await context.newPage();
    await lab.signInOneSite(page);
    await page.goto(`${lab.oneSite}/reviews`);
    await page.getByRole("link", { name: "alpha" }).click();
    const frame = page.locator('iframe[title="alpha"]');
    await expect(page.frameLocator('iframe[title="alpha"]').getByRole("heading", { name: "/work/alpha" })).toBeVisible();
    const tabs = page.locator(".review-frame > .review-tabs");
    const edge = (await tabs.boundingBox())!;
    // Whether the tabs are what the pointer would meet halfway down their row, over the document's top.
    const shown = () => page.evaluate(([x, y]) => document.elementFromPoint(x, y)?.closest(".review-tabs") !== null, [edge.x + 60, edge.y + edge.height / 2 + 4]);
    // Closed, only the edge is left, and the document starts right under it.
    await expect.poll(shown).toBe(false);
    expect((await frame.boundingBox())!.y - edge.y).toBeLessThan(10);
    // The pointer on the edge brings the tabs down over the document, and one can be chosen.
    await page.mouse.move(edge.x + edge.width / 2, edge.y + 3);
    await expect.poll(shown).toBe(true);
    await tabs.getByRole("tab", { name: "beta" }).click();
    await expect(page.frameLocator('iframe[title="beta"]').getByRole("heading", { name: "/work/beta" })).toBeVisible();
    // Away from them, they go back to the edge.
    await page.mouse.move(edge.x + edge.width / 2, edge.y + 400);
    await expect.poll(shown).toBe(false);
    // The window's title bar, which names the document, opens them too, and the pointer goes on down to them.
    const title = (await page.getByTestId("window").locator(".win-title").boundingBox())!;
    await page.mouse.move(title.x + title.width / 2, title.y + title.height / 2);
    await expect.poll(shown).toBe(true);
    await page.mouse.move(edge.x + 60, edge.y + edge.height / 2, { steps: 5 });
    await page.waitForTimeout(600);
    expect(await shown()).toBe(true);
    await page.mouse.move(edge.x + edge.width / 2, edge.y + 400);
    await expect.poll(shown).toBe(false);

    // The pin keeps them down, above the document, and stays chosen when the page comes again.
    const pin = tabs.getByRole("button", { name: "탭 막대 고정 (자동 숨기기 끄기)" });
    await page.mouse.move(edge.x + edge.width / 2, edge.y + 3);
    await expect.poll(shown).toBe(true);
    await pin.click();
    await expect(pin).toHaveAttribute("aria-pressed", "true");
    await page.mouse.move(edge.x + edge.width / 2, edge.y + 400);
    await page.waitForTimeout(600);
    expect(await shown()).toBe(true);
    const under = page.locator('iframe[title="beta"]');
    expect((await under.boundingBox())!.y).toBeGreaterThanOrEqual((await tabs.boundingBox())!.y + (await tabs.boundingBox())!.height - 1);
    await page.reload();
    await expect(page.frameLocator('iframe[title="beta"]').getByRole("heading", { name: "/work/beta" })).toBeVisible();
    await expect(pin).toHaveAttribute("aria-pressed", "true");
    await expect.poll(shown).toBe(true);
    // Taken out, they wait as an edge again.
    await pin.click();
    await expect(pin).toHaveAttribute("aria-pressed", "false");
    await page.mouse.move(edge.x + edge.width / 2, edge.y + 400);
    await expect.poll(shown).toBe(false);
  } finally {
    await context.close();
    for (const server of [one, two]) server.close();
  }
});

test("on a wide screen the documents of one tool are tabs: TeX with TeX, HTML with HTML", async ({ lab, signedIn: page, viewport }) => {
  const [one, two, pages, reader] = [await paperIn("/work/alpha"), await paperIn("/work/beta"), await paperIn("/work/gamma"), await fakePaper()];
  try {
    lab.review(100, "tex-mcp", (one.address() as AddressInfo).port);
    lab.review(101, "tex-mcp", (two.address() as AddressInfo).port);
    lab.review(200, "html-mcp", (pages.address() as AddressInfo).port);
    lab.review(300, "sunlight", (reader.address() as AddressInfo).port);
    await lab.signInOneSite(page);
    await page.goto(`${lab.oneSite}/reviews`);
    await page.getByRole("link", { name: "alpha" }).click();
    await expect(page.frameLocator('iframe[title="alpha"]').getByRole("heading", { name: "/work/alpha" })).toBeVisible();
    if ((viewport?.width ?? 0) < 900) {
      await expect(page.getByRole("tablist")).toHaveCount(0);
      return;
    }
    const tabs = page.getByRole("tablist", { name: "TeX" });
    // The group is named before its tabs; the pages of html-mcp and the reader are not among them.
    await expect(page.locator(".review-tabs .review-mark")).toHaveText("TeX");
    await expect(tabs.getByRole("tab")).toHaveText(["alpha", "beta"]);
    await expect(tabs.getByRole("tab", { name: "alpha" })).toHaveAttribute("aria-selected", "true");
    await tabs.getByRole("tab", { name: "beta" }).click();
    await expect(page.frameLocator('iframe[title="beta"]').getByRole("heading", { name: "/work/beta" })).toBeVisible();
    await expect(tabs.getByRole("tab", { name: "beta" })).toHaveAttribute("aria-selected", "true");
    // Command with a number stays the browser's.
    const asked = await page.evaluate(() => {
      const key = new KeyboardEvent("keydown", { code: "Digit1", key: "1", metaKey: true, bubbles: true, cancelable: true });
      window.dispatchEvent(key);
      return key.defaultPrevented;
    });
    expect(asked).toBe(false);

    // An HTML page has the HTML pages as its tabs.
    await page.locator(".review-tabs").getByRole("link", { name: "페이지", exact: true }).click();
    await page.getByRole("region", { name: "HTML (html-mcp)" }).getByRole("link").click();
    await expect(page.getByRole("tablist", { name: "HTML" }).getByRole("tab")).toHaveText(["html-mcp"]);
    await expect(page.getByRole("tablist", { name: "TeX" })).toHaveCount(0);
  } finally {
    for (const server of [one, two, pages, reader]) server.close();
  }
});

test("what a tool's page keeps in its browser storage is there again after a reload, and in another browser", async ({ lab, signedIn: page, browser }) => {
  // A stand-in tex-mcp-web whose page keeps a choice in localStorage, as its split and translation are.
  const server = createServer((request, response) => {
    if (request.url === "/paper") {
      response.setHeader("content-type", "application/json");
      response.end(JSON.stringify({ main_file: "main.tex", watch_dir: "/work/papers/fusion cell", compiling: false, comments: { open: 0, resolved: 0, archived: 0, stale: 0 } }));
      return;
    }
    response.setHeader("content-type", "text/html; charset=utf-8");
    response.end(
      `<!doctype html><html><head><title>paper</title></head><body><h1 id="split"></h1><button id="more">더</button><script>
        const show = () => (document.getElementById("split").textContent = "split " + (localStorage.getItem("split") ?? "none"));
        document.getElementById("more").onclick = () => { localStorage.setItem("split", String(Number(localStorage.getItem("split") ?? 0) + 1)); show(); };
        show();
      </script></body></html>`,
    );
  });
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
  try {
    const port = (server.address() as AddressInfo).port;
    lab.review(100, "tex-mcp", port);
    const at = `${lab.url}/reviews/open?port=${port}&name=main.tex`;
    await page.goto(at);
    const tool = page.frameLocator('iframe[title="main.tex"]');
    await expect(tool.getByRole("heading")).toHaveText("split none");
    await tool.getByRole("button", { name: "더" }).click();
    await tool.getByRole("button", { name: "더" }).click();
    await expect(tool.getByRole("heading")).toHaveText("split 2");
    // Sent on a moment after the change.
    await page.waitForTimeout(800);
    await page.reload();
    await expect(page.frameLocator('iframe[title="main.tex"]').getByRole("heading")).toHaveText("split 2");

    // Another browser, which has nothing of the tool's origin, as Safari may keep nothing of a
    // frame's storage: labdeck puts it back. (Signing in there signs this one out.)
    const fresh = async (then: (page: import("@playwright/test").Page) => Promise<void>) => {
      const other = await browser.newContext({ viewport: page.viewportSize() ?? undefined });
      try {
        const there = await other.newPage();
        await lab.signIn(there);
        await there.goto(at);
        await then(there);
      } finally {
        await other.close();
      }
    };
    await fresh(async (there) => {
      const again = there.frameLocator('iframe[title="main.tex"]');
      await expect(again.getByRole("heading")).toHaveText("split 2");
      await again.getByRole("button", { name: "더" }).click();
      await expect(again.getByRole("heading")).toHaveText("split 3");
      // Leaving the page at once still sends it.
      await there.goto(`${lab.url}/sessions`);
    });
    await fresh(async (there) => {
      await expect(there.frameLocator('iframe[title="main.tex"]').getByRole("heading")).toHaveText("split 3");
    });
  } finally {
    server.close();
  }
});

test("a page shared with you names its owner and opens like your own", async ({ lab, signedIn: page }) => {
  const server = await fakePaper();
  try {
    const port = (server.address() as AddressInfo).port;
    // Listed only where the settings say so.
    await lab.listShared();
    // Another account's page: labdeck cannot read its sockets, only that it listens.
    lab.review(100, "tex-mcp", port, process.getuid!() + 1);
    await lab.signInOneSite(page);
    await page.goto(`${lab.oneSite}/reviews`);
    const row = page.getByRole("region", { name: "TeX (tex-mcp)" }).getByTestId("review");
    await expect(row).toContainText("의 페이지, 공유받음");
    await row.getByRole("link").click();
    await expect(page.frameLocator('iframe[title="fusion cell"]').getByRole("heading", { name: "가짜 논문 검토 화면" })).toBeVisible();
  } finally {
    server.close();
  }
});

/**
 * A stand-in html-mcp-web for the project in `folder` with two artifacts. Its page shows the artifact its address
 * names and switches between them as html-mcp does, changing only its own address.
 */
function htmlProject(folder: string): Promise<Server> {
  const server = createServer((request, response) => {
    const url = new URL(request.url ?? "/", "http://x");
    response.setHeader("content-type", "application/json");
    if (url.pathname === "/state") {
      response.end(JSON.stringify({ project_dir: folder, artifacts: { slides: { main_file: "artifacts/slides/slides.html", layout: "slides" }, report: { main_file: "artifacts/report/report.html", layout: "report" } } }));
    } else if (url.pathname.endsWith("/comments")) {
      response.end(JSON.stringify({ comments: url.pathname.includes("slides") ? [{}, {}] : [{}] }));
    } else {
      response.setHeader("content-type", "text/html; charset=utf-8");
      response.end(`<!doctype html><title>html-mcp</title><h1 id="shown"></h1><button id="other">report</button>
<script>
  const shown = () => { const q = new URLSearchParams(location.search); document.getElementById("shown").textContent = (q.get("artifact") || "slides") + (q.get("embedded") === "1" ? " embedded" : ""); };
  document.getElementById("other").onclick = () => { const q = new URLSearchParams(location.search); q.set("artifact", "report"); history.replaceState(null, "", "?" + q); shown(); };
  shown();
</script>`);
    }
  });
  return new Promise((done) => server.listen(0, "127.0.0.1", () => done(server)));
}

test("an html-mcp project is one tab in labdeck, its artifacts html-mcp's own tabs inside it, framed as embedded", async ({ lab, signedIn: page, viewport }) => {
  const server = await htmlProject("/work/lab meeting");
  try {
    const port = (server.address() as AddressInfo).port;
    lab.review(200, "html-mcp", port);
    await lab.signInOneSite(page);
    await page.goto(`${lab.oneSite}/reviews`);
    // One row, named by the project's folder, with the open comments of both artifacts.
    const rows = page.getByRole("region", { name: "HTML (html-mcp)" }).getByTestId("review");
    await expect(rows).toHaveCount(1);
    await expect(rows).toContainText("lab meeting");
    await expect(rows).toContainText("3");
    await rows.getByRole("link").click();
    const frame = page.frameLocator('iframe[title="lab meeting"]');
    // Framed at the project's start, told it is inside labdeck.
    await expect(frame.getByRole("heading")).toHaveText("slides embedded");
    await expect(page.locator("iframe")).toHaveAttribute("src", new RegExp(`^http://p${port}-[0-9a-f]{32}\\.labdeck\\.localhost:${new URL(lab.oneSite).port}/\\?embedded=1$`));
    // The address for a tab of its own is the page as it is, not embedded.
    await expect(page.getByRole("link", { name: "새 탭에서 열기" })).toHaveAttribute("href", /\/$/);
    const tabs = page.getByRole("tablist", { name: "HTML" });
    if ((viewport?.width ?? 0) >= 900) await expect(tabs.getByRole("tab")).toHaveText(["lab meeting"]);
    // Another artifact inside html-mcp leaves labdeck's tab and address as they are.
    const at = page.url();
    await frame.getByRole("button", { name: "report" }).click();
    await expect(frame.getByRole("heading")).toHaveText("report embedded");
    expect(page.url()).toBe(at);
    if ((viewport?.width ?? 0) >= 900) await expect(tabs.getByRole("tab", { name: "lab meeting" })).toHaveAttribute("aria-selected", "true");
    // A reload opens the project again at its start: labdeck keeps the project, html-mcp its own choice.
    await page.reload();
    await expect(frame.getByRole("heading")).toHaveText("slides embedded");
    expect(page.url()).toBe(at);
  } finally {
    server.close();
  }
});

test("an embedded page is told dark when labdeck uses the night theme", async ({ lab, signedIn: page }) => {
  await page.emulateMedia({ colorScheme: "light" });
  const server = createServer((req, res) => {
    if (req.url === "/api/status") {
      res.writeHead(200, { "content-type": "application/json" });
      res.end(JSON.stringify({ doc_name: "night-check.tex", unresolved_comments: 0 }));
      return;
    }
    res.writeHead(200, { "content-type": "text/html; charset=utf-8" });
    res.end(
      `<!doctype html><head></head><body><h1 id="scheme"></h1><script>document.getElementById("scheme").textContent = matchMedia("(prefers-color-scheme: dark)").matches ? "dark" : "light";</script></body>`,
    );
  });
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", () => done()));
  try {
    const port = (server.address() as AddressInfo).port;
    lab.review(101, "tex-mcp", port);
    await page.goto(`${lab.url}/settings`);
    await page.getByLabel("화면 테마").selectOption({ label: "밤" });
    await page.goto(`${lab.url}/reviews/open?port=${port}&name=night-check.tex`);
    await expect(page.locator("iframe")).toHaveAttribute("name", "labdeck-dark");
    await expect(page.frameLocator('iframe[title="night-check.tex"]').locator("#scheme")).toHaveText("dark");
  } finally {
    server.close();
  }
});
