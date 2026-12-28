// A server for the tests of the file screen: folders held in memory, and answers that can be held back.

import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import { vi } from "vitest";
import Files from "./Files";
import type { FileEntry } from "./types";

export const file = (name: string, more: Partial<FileEntry> = {}): FileEntry => ({
  name, kind: "file", size: 5, modified: 1, mode: 0o644, symlink: false, broken: false, hidden: false, ...more,
});
export const folder = (name: string) => file(name, { kind: "dir", size: 0, mode: 0o755 });

const json = (body: unknown, status = 200) => new Response(JSON.stringify(body), { status, headers: { "content-type": "application/json" } });

export function fakeServer(folders: Record<string, FileEntry[]>) {
  const watchers = new Set<ReadableStreamDefaultController<Uint8Array>>();
  const asked: { url: string; method: string; body: string }[] = [];
  const server = {
    folders,
    asked,
    /** What answers instead, when it answers at all. */
    instead: (_url: string, _init?: RequestInit): Promise<Response> | Response | undefined => undefined,
    /** Tells the page that the folder on the screen changed on disk. */
    changed: () =>
      act(async () => {
        for (const one of watchers) one.enqueue(new TextEncoder().encode('event: changed\ndata: {"version":"2"}\n\n'));
        await new Promise((done) => setTimeout(done, 250));
      }),
  };
  vi.stubGlobal("fetch", vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
    const url = String(input);
    asked.push({ url, method: init?.method ?? "GET", body: typeof init?.body === "string" ? init.body : "" });
    const other = server.instead(url, init);
    if (other) return other;
    const at = new URL(url, "http://x");
    if (at.pathname === "/api/files/list") {
      const path = at.searchParams.get("path") ?? "/w";
      return json({ path, parent: path.slice(0, path.lastIndexOf("/")) || "/", home: "/home/me", entries: server.folders[path] ?? [], truncated: false, free_bytes: 1, total_bytes: 2, version: "1" });
    }
    if (at.pathname === "/api/files/watch") {
      let mine: ReadableStreamDefaultController<Uint8Array>;
      return new Response(new ReadableStream<Uint8Array>({ start: (c) => void watchers.add((mine = c)), cancel: () => void watchers.delete(mine) }));
    }
    if (at.pathname === "/api/files/trash" && init?.method === "POST") return json({ trashed: [] });
    if (at.pathname === "/api/files/trash") return json({ items: [] });
    if (at.pathname === "/api/files/text/open") return json({ kind: "text", dialect: null, table: null, size: 3, id: "1-1", gz: false, cut: false, symlink: false });
    if (at.pathname === "/api/files/content") return new Response("old", { headers: { "content-type": "text/plain; charset=utf-8", etag: '"1"' } });
    return json({});
  }));
  return server;
}

/** Uploads that end when the test says so. */
export function fakeUploads() {
  const sent: { path: string; overwrite: boolean; end: (status: number) => Promise<void> }[] = [];
  vi.stubGlobal("XMLHttpRequest", class {
    url = "";
    status = 0;
    responseText = "{}";
    upload = {};
    onload = () => {};
    open(_method: string, url: string) {
      this.url = url;
    }
    setRequestHeader() {}
    abort() {}
    send() {
      const query = new URL(this.url, "http://x").searchParams;
      sent.push({
        path: query.get("path")!,
        overwrite: query.has("overwrite"),
        end: (status) => act(async () => {
          this.status = status;
          this.onload();
          await new Promise((done) => setTimeout(done, 20));
        }),
      });
    }
  });
  return sent;
}

/** The file screen on a desk, with room for its rows: jsdom lays nothing out. */
export function openFiles(path: string) {
  localStorage.clear();
  vi.stubGlobal("matchMedia", (query: string) => ({ matches: query.includes("min-width"), media: query, addEventListener() {}, removeEventListener() {} }));
  vi.spyOn(HTMLElement.prototype, "offsetHeight", "get").mockReturnValue(600);
  vi.spyOn(HTMLElement.prototype, "offsetWidth", "get").mockReturnValue(800);
  vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockReturnValue(600);
  return render(
    <MemoryRouter initialEntries={[`/files?path=${encodeURIComponent(path)}`]}>
      <Routes>
        <Route path="/files" element={<Files />} />
        <Route path="/files/view" element={<p>opened</p>} />
      </Routes>
    </MemoryRouter>,
  );
}

export const names = () => screen.queryAllByTestId("file-row").map((row) => row.dataset.entryKey);
export const row = (name: string) => waitFor(() => {
  const found = screen.getAllByTestId("file-row").find((one) => one.dataset.entryKey === name);
  if (!found) throw new Error(`no row ${name}`);
  return found;
});
export const press = (key: string, more: KeyboardEventInit = {}) => fireEvent.keyDown(document.body, { key, ...more });
export const pickUploads = (...files: string[]) => fireEvent.change(screen.getByLabelText("파일 올리기"), { target: { files: files.map((name) => new File(["x"], name)) } });
