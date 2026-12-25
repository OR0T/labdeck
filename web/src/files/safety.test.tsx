import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import { afterEach, describe, expect, it, vi } from "vitest";
import { FilePreviewBody } from "./FilePreviewBody";
import Files from "./Files";
import { safeDisplayName } from "./types";
import { watchFolder } from "./api";

const originalFetch = globalThis.fetch;

afterEach(() => {
  globalThis.fetch = originalFetch;
  vi.restoreAllMocks();
});

function mockResponse(body: string | Uint8Array, headers: Record<string, string> = {}, status = 200): Response {
  return new Response(body as BodyInit, { status, headers });
}

/** The server's first answer about a small text file: the text pane shows it. */
const smallText = () =>
  mockResponse(JSON.stringify({ kind: "text", dialect: null, table: null, size: 10, id: "1-1", gz: false, cut: false, symlink: false }), {
    "content-type": "application/json",
  });
const isOpen = (input: RequestInfo | URL) => String(input).startsWith("/api/files/text/open");

describe("web file browser safety", () => {
  it("strips BiDi override characters from filenames in safeDisplayName", () => {
    const spoofed = "report\u202Efdp.exe";
    expect(safeDisplayName(spoofed)).toBe("reportfdp.exe");
    expect(safeDisplayName("a\u2066b\u2069c")).toBe("abc");
  });

  it("injects strict CSP meta and no-referrer into HTML preview iframe", async () => {
    const html = '<html><body><h1>Hi</h1><img src="http://localhost:9999/leak.png"><script>alert(1)</script></body></html>';
    globalThis.fetch = vi.fn().mockResolvedValue(
      mockResponse(html, {
        "content-type": "text/plain; charset=utf-8",
        "etag": '"1-0-10-1"',
      }),
    );

    const { container } = render(<FilePreviewBody path="/work/demo.html" zoom={1} onZoom={() => undefined} />);
    const iframe = await waitFor(() => {
      const el = container.querySelector("iframe");
      expect(el).not.toBeNull();
      return el!;
    });

    expect(iframe.getAttribute("sandbox")).toBe("");
    expect(iframe.getAttribute("referrerpolicy")).toBe("no-referrer");
    const srcdoc = iframe.getAttribute("srcdoc") ?? "";
    expect(srcdoc).toContain("Content-Security-Policy");
    expect(srcdoc).toContain("default-src 'none'");
  });

  it("blocks external and same-origin image fetches in Markdown file preview", async () => {
    const md = '# Title\n\n![tracker](http://127.0.0.1:9999/pixel.png)\n\n![api](/api/files/content?path=/etc/passwd)\n\n[bad](javascript:alert(1))\n\n<script>window.__xss=1</script>';
    globalThis.fetch = vi.fn().mockResolvedValue(
      mockResponse(md, {
        "content-type": "text/plain; charset=utf-8",
        "etag": '"1-0-10-1"',
      }),
    );

    const { container } = render(<FilePreviewBody path="/work/README.md" zoom={1} onZoom={() => undefined} />);
    await waitFor(() => expect(screen.getByRole("heading", { name: "Title" })).toBeInTheDocument());

    expect(container.querySelector("script")).toBeNull();
    // External / same-origin <img> tags MUST NOT be rendered in untrusted Markdown previews!
    expect(container.querySelector("img")).toBeNull();
    const link = container.querySelector("a");
    expect(link?.getAttribute("href") ?? "").not.toContain("javascript:");
  });

  it("disables editing on symlinks when server returns x-labdeck-symlink: 1", async () => {
    globalThis.fetch = vi.fn().mockImplementation(async (input: RequestInfo | URL) =>
      isOpen(input)
        ? smallText()
        : mockResponse("linked content", {
            "content-type": "text/plain; charset=utf-8",
            "etag": '"1-0-14-1"',
            "x-labdeck-symlink": "1",
          }),
    );

    render(<FilePreviewBody path="/work/link.txt" zoom={1} onZoom={() => undefined} />);
    const editBtn = await waitFor(() => screen.getByRole("button", { name: "편집" }));
    expect(editBtn).toBeDisabled();
  });

  it("preserves CP949, BOM, and CRLF headers on edit and shows an alert banner on save errors", async () => {
    const calls: { url: string; method: string; body?: string }[] = [];
    globalThis.fetch = vi.fn().mockImplementation(async (input: RequestInfo | URL, init?: RequestInit) => {
      const url = String(input);
      const method = init?.method ?? "GET";
      calls.push({ url, method, body: typeof init?.body === "string" ? init.body : undefined });
      if (isOpen(input)) return smallText();
      if (method === "GET") {
        return mockResponse("가나다\n라", {
          "content-type": "text/plain; charset=utf-8",
          "etag": '"1-0-10-1"',
          "x-labdeck-encoding": "cp949",
          "x-labdeck-bom": "1",
          "x-labdeck-eol": "crlf",
        });
      }
      return mockResponse(JSON.stringify({ error: "unencodable", message: "CP949로 저장할 수 없는 문자가 포함되어 있습니다." }), {
        "content-type": "application/json",
      }, 400);
    });

    render(<FilePreviewBody path="/work/cp949.txt" zoom={1} onZoom={() => undefined} />);
    const editBtn = await waitFor(() => screen.getByRole("button", { name: "편집" }));
    fireEvent.click(editBtn);

    const textarea = await waitFor(() => screen.getByRole("textbox", { name: "편집 중" }));
    fireEvent.change(textarea, { target: { value: "가나다\n🚀" } });
    fireEvent.click(screen.getByRole("button", { name: "저장" }));

    const alert = await waitFor(() => screen.getByRole("alert"));
    expect(alert).toHaveTextContent("CP949");
    const put = calls.find((c) => c.method === "PUT");
    expect(put).toBeDefined();
    expect(put!.url).toContain("edit=1");
    expect(put!.url).toContain("encoding=cp949");
    expect(put!.url).toContain("bom=1");
    expect(put!.url).toContain("eol=crlf");
  });

  it("watchFolder uses fetch with x-labdeck-key header instead of leaking key in EventSource URL", async () => {
    const fetchMock = vi.fn().mockImplementation(async (_url: string, init?: RequestInit) => {
      const stream = new ReadableStream({
        start(controller) {
          controller.enqueue(new TextEncoder().encode("event: changed\ndata: {\"version\":\"2\"}\n\n"));
          controller.close();
        },
      });
      expect((init?.headers as Record<string, string>)?.["x-labdeck-key"]).toBeDefined();
      return new Response(stream, { status: 200, headers: { "content-type": "text/event-stream" } });
    });
    globalThis.fetch = fetchMock;

    const onChanged = vi.fn();
    const stop = watchFolder("/work", onChanged);
    await waitFor(() => expect(onChanged).toHaveBeenCalledTimes(1));
    stop();
    expect(fetchMock).toHaveBeenCalledTimes(1);
    expect(String(fetchMock.mock.calls[0][0])).not.toContain("key=");
  });

  it("ignores accidental micro-drag slips, confirms dragging a folder, and offers an immediate undo banner with stamp", async () => {
    const moveCalls: Record<string, unknown>[] = [];
    globalThis.fetch = vi.fn().mockImplementation(async (input: RequestInfo | URL, init?: RequestInit) => {
      const url = String(input);
      if (url.startsWith("/api/files/list")) {
        return mockResponse(
          JSON.stringify({
            path: "/work",
            parent: "/",
            home: "/home/u",
            entries: [
              { name: "folderA", kind: "dir", size: 0, modified: 1, mode: 0o755, symlink: false, broken: false, hidden: false },
              { name: "folderB", kind: "dir", size: 0, modified: 1, mode: 0o755, symlink: false, broken: false, hidden: false },
              { name: "note.txt", kind: "file", size: 5, modified: 1, mode: 0o644, symlink: false, broken: false, hidden: false },
            ],
            truncated: false,
            free_bytes: 1000,
            total_bytes: 2000,
            version: "1",
          }),
          { "content-type": "application/json" },
        );
      }
      if (url === "/api/files/trash") {
        return mockResponse(JSON.stringify({ items: [] }), { "content-type": "application/json" });
      }
      if (url.startsWith("/api/files/watch")) {
        return new Response(new ReadableStream({ start() {} }), { status: 200 });
      }
      if (url === "/api/files/move") {
        const body = JSON.parse(String(init?.body ?? "{}"));
        moveCalls.push(body);
        return mockResponse(
          JSON.stringify({
            moved: (body.items as string[]).map((p) => ({
              from: p,
              to: `${body.dest}/${p.split("/").pop()}`,
              stamp: "stamp-123",
            })),
          }),
          { "content-type": "application/json" },
        );
      }
      return mockResponse("{}", { "content-type": "application/json" });
    });

    // Mock matchMedia and virtualizer container height so rows render in jsdom
    Object.defineProperty(window, "matchMedia", {
      configurable: true,
      value: (query: string) => ({
        matches: query.includes("min-width"),
        media: query,
        addEventListener: () => undefined,
        removeEventListener: () => undefined,
      }),
    });
    Object.defineProperty(HTMLElement.prototype, "getBoundingClientRect", {
      configurable: true,
      value: () => ({ width: 800, height: 600, top: 0, left: 0, right: 800, bottom: 600 }),
    });
    Object.defineProperty(HTMLElement.prototype, "offsetHeight", { configurable: true, value: 600 });
    Object.defineProperty(HTMLElement.prototype, "clientHeight", { configurable: true, value: 600 });

    render(
      <MemoryRouter initialEntries={["/files?path=%2Fwork"]}>
        <Routes>
          <Route path="/files" element={<Files />} />
        </Routes>
      </MemoryRouter>,
    );

    const rowA = await waitFor(() => screen.getByText("folderA").closest("[data-testid='file-row']")!);
    const rowB = screen.getByText("folderB").closest("[data-testid='file-row']")!;

    const makeDT = () => {
      const store: Record<string, string> = {};
      return {
        types: ["application/x-labdeck-paths"],
        effectAllowed: "move",
        dropEffect: "move",
        setData: (k: string, v: string) => {
          store[k] = v;
        },
        getData: (k: string) => store[k] ?? "",
      };
    };

    // 1. Micro-drag slip (< 24px) must NOT move anything!
    const dt1 = makeDT();
    fireEvent.dragStart(rowA, { clientX: 100, clientY: 100, dataTransfer: dt1 });
    fireEvent.dragOver(rowB, { clientX: 105, clientY: 105, dataTransfer: dt1 });
    fireEvent.drop(rowB, { clientX: 105, clientY: 105, dataTransfer: dt1 });
    expect(moveCalls).toHaveLength(0);

    // 2. Deliberate drag of a folder (>= 24px) must ask confirmation before moving!
    const dt2 = makeDT();
    fireEvent.dragStart(rowA, { clientX: 100, clientY: 100, dataTransfer: dt2 });
    fireEvent.dragOver(rowB, { clientX: 100, clientY: 180, dataTransfer: dt2 });
    fireEvent.drop(rowB, { clientX: 100, clientY: 180, dataTransfer: dt2 });
    const confirmDialog = await waitFor(() => screen.getByRole("dialog"));
    expect(confirmDialog).toHaveTextContent("folderA");
    expect(confirmDialog).toHaveTextContent("folderB");
    expect(moveCalls).toHaveLength(0);

    // Confirm move -> executes move AND immediately offers an inline undo banner with button
    fireEvent.click(confirmDialog.querySelector("button.primary, button.danger")!);
    await waitFor(() => expect(moveCalls).toHaveLength(1));
    const undoBanner = await waitFor(() => screen.getByTestId("undo-banner"));
    expect(undoBanner).toBeInTheDocument();

    // Clicking Undo passes expected_stamps!
    fireEvent.click(undoBanner.querySelector("button")!);
    await waitFor(() => expect(moveCalls).toHaveLength(2));
    expect(moveCalls[1].expected_stamps).toEqual(["stamp-123"]);
  });

  it("apply-to-remaining does not silently replace a newly-appearing conflict the user never saw", async () => {
    // Upload 3 files: a.txt (already exists in listing), b.txt (already exists in listing),
    // and c.txt (did NOT exist in listing when the user saw the conflict prompt, but returns 409!).
    // User checks "apply to remaining" on a.txt -> b.txt (seen) may be auto-replaced,
    // but c.txt (UNSEEN when the user approved!) MUST prompt again instead of silently replacing!
    const putCalls: string[] = [];
    const OrigXHR = globalThis.XMLHttpRequest;

    class FakeXHR {
      url = "";
      status = 0;
      responseText = "";
      upload = { onprogress: null as ((ev: ProgressEvent) => void) | null };
      onload: (() => void) | null = null;
      onerror: (() => void) | null = null;
      onabort: (() => void) | null = null;
      open(_method: string, url: string) {
        this.url = url;
      }
      setRequestHeader() {}
      abort() {}
      send() {
        putCalls.push(this.url);
        const isOverwrite = this.url.includes("overwrite=1");
        // All 3 return 409 on first try (simulating c.txt appearing concurrently on disk!)
        if (!isOverwrite) {
          this.status = 409;
          this.responseText = JSON.stringify({ error: "exists", message: "이미 있습니다." });
        } else {
          this.status = 201;
          this.responseText = JSON.stringify({ path: "/work/ok", size: 1 });
        }
        setTimeout(() => this.onload?.(), 0);
      }
    }
    globalThis.XMLHttpRequest = FakeXHR as unknown as typeof XMLHttpRequest;

    try {
      globalThis.fetch = vi.fn().mockImplementation(async (input: RequestInfo | URL) => {
        const url = String(input);
        if (url.startsWith("/api/files/list")) {
          return mockResponse(
            JSON.stringify({
              path: "/work",
              parent: "/",
              home: "/home/u",
              entries: [
                { name: "a.txt", kind: "file", size: 1, modified: 1, mode: 0o644, symlink: false, broken: false, hidden: false },
                { name: "b.txt", kind: "file", size: 1, modified: 1, mode: 0o644, symlink: false, broken: false, hidden: false },
              ],
              truncated: false,
              free_bytes: 1000,
              total_bytes: 2000,
              version: "1",
            }),
            { "content-type": "application/json" },
          );
        }
        if (url === "/api/files/trash") return mockResponse(JSON.stringify({ items: [] }), { "content-type": "application/json" });
        if (url.startsWith("/api/files/watch")) return new Response(new ReadableStream({ start() {} }), { status: 200 });
        return mockResponse("{}", { "content-type": "application/json" });
      });

      Object.defineProperty(window, "matchMedia", {
        configurable: true,
        value: (query: string) => ({
          matches: query.includes("min-width"),
          media: query,
          addEventListener: () => undefined,
          removeEventListener: () => undefined,
        }),
      });

      render(
        <MemoryRouter initialEntries={["/files?path=%2Fwork"]}>
          <Routes>
            <Route path="/files" element={<Files />} />
          </Routes>
        </MemoryRouter>,
      );

      await waitFor(() => expect(screen.getByLabelText("파일 올리기")).toBeInTheDocument());
      const input = screen.getByLabelText("파일 올리기") as HTMLInputElement;
      const files = [
        new File(["1"], "a.txt"),
        new File(["2"], "b.txt"),
        new File(["3"], "c.txt"),
      ];
      fireEvent.change(input, { target: { files } });

      // First conflict dialog for a.txt should also show b.txt (known conflict)
      const dialog1 = await waitFor(() => screen.getByRole("dialog"));
      expect(dialog1).toHaveTextContent("a.txt");
      expect(dialog1).toHaveTextContent("b.txt");
      const applyAllBox = dialog1.querySelector('input[type="checkbox"]')!;
      fireEvent.click(applyAllBox);
      fireEvent.click(screen.getByRole("button", { name: "덮어쓰기" }));

      // b.txt was shown, so it may be replaced automatically —
      // but c.txt was NOT in the shown conflict list, so a SECOND prompt MUST appear for c.txt!
      const dialog2 = await waitFor(() => {
        const d = screen.getByRole("dialog");
        expect(d).toHaveTextContent("c.txt");
        return d;
      });
      // Cancel c.txt so c.txt is NEVER overwritten
      fireEvent.click(dialog2.querySelector("button")!);
      await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
      expect(putCalls.some((u) => u.includes("c.txt") && u.includes("overwrite=1"))).toBe(false);
    } finally {
      globalThis.XMLHttpRequest = OrigXHR;
    }
  });
});
