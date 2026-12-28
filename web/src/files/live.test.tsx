import { act, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { strings } from "../strings";
import { watchFolder } from "./api";
import { FilePreviewBody } from "./FilePreviewBody";
import { sortEntries } from "./format";
import { QuickLook } from "./QuickLook";
import { fakeServer, fakeUploads, file, folder, names, openFiles, pickUploads, press, row } from "./testServer";

const t = strings.files;
const tick = (ms = 20) => act(() => new Promise<void>((done) => setTimeout(done, ms)));

afterEach(() => {
  vi.useRealTimers();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

it("stays in the folder gone to when an upload into the one before ends", async () => {
  fakeServer({ "/w": [folder("a")], "/w/a": [file("in-a.txt")] });
  const sent = fakeUploads();
  openFiles("/w/a");
  await row("in-a.txt");
  pickUploads("big.bin");
  fireEvent.click(screen.getByRole("link", { name: "w" }));
  await row("a");
  await sent[0].end(201);
  await tick();
  expect(names()).toEqual(["a"]);
});

it("keeps the quick look on its file when another file comes into the folder", async () => {
  const server = fakeServer({ "/w": [file("b.txt"), file("c.txt")] });
  openFiles("/w");
  fireEvent.click(await row("b.txt"));
  press(" ");
  await screen.findByRole("dialog", { name: /b\.txt/ });
  server.folders["/w"] = [file("a.txt"), file("b.txt"), file("c.txt")];
  await server.changed();
  expect(names()).toHaveLength(3);
  expect(screen.getByRole("dialog").getAttribute("aria-label")).toContain("b.txt");
});

it("keeps a name being typed when the folder changes", async () => {
  const server = fakeServer({ "/w": [file("b.txt")] });
  openFiles("/w");
  fireEvent.click(await row("b.txt"));
  press("F2");
  const box = await screen.findByRole("textbox", { name: t.rename });
  fireEvent.change(box, { target: { value: "half typ" } });
  server.folders["/w"] = [file("a.txt"), file("b.txt")];
  await server.changed();
  expect(names()).toHaveLength(2);
  expect((screen.getByRole("textbox", { name: t.rename }) as HTMLInputElement).value).toBe("half typ");
});

it("does not scroll back to the file picked when the folder changes", async () => {
  const many = Array.from({ length: 200 }, (_, n) => file(`f${String(n).padStart(3, "0")}`));
  const server = fakeServer({ "/w": many });
  const scrollTo = vi.fn();
  vi.stubGlobal("scrollTo", scrollTo);
  HTMLElement.prototype.scrollTo = scrollTo;
  openFiles("/w");
  fireEvent.click(await row("f000"));
  press("End");
  await tick();
  expect(scrollTo).toHaveBeenCalled();
  const list = screen.getByRole("grid");
  list.scrollTop = 0;
  fireEvent.scroll(list);
  await tick(200);
  scrollTo.mockClear();
  server.folders["/w"] = [...many, file("new")];
  await server.changed();
  expect(scrollTo).not.toHaveBeenCalled();
});

it("shows what changed in the folder while the page was hidden", async () => {
  const server = fakeServer({ "/w": [file("a.txt")] });
  openFiles("/w");
  await row("a.txt");
  const seen = vi.spyOn(document, "visibilityState", "get").mockReturnValue("hidden");
  server.folders["/w"] = [file("a.txt"), file("b.txt")];
  await server.changed();
  expect(names()).toEqual(["a.txt"]);
  seen.mockReturnValue("visible");
  document.dispatchEvent(new Event("visibilitychange"));
  await tick(250);
  expect(names()).toEqual(["a.txt", "b.txt"]);
});

it("watches the folder again after the connection was lost, and looks at once", async () => {
  vi.useFakeTimers();
  const ask = vi.fn(async () => new Response(new ReadableStream({ start: (c) => c.close() })));
  vi.stubGlobal("fetch", ask);
  const changed = vi.fn();
  const stop = watchFolder("/w", changed);
  await vi.advanceTimersByTimeAsync(100);
  expect(ask).toHaveBeenCalledTimes(1);
  expect(changed).not.toHaveBeenCalled();
  ask.mockRejectedValueOnce(new TypeError("offline"));
  await vi.advanceTimersByTimeAsync(3000);
  expect(changed).not.toHaveBeenCalled();
  ask.mockResolvedValueOnce(new Response(new ReadableStream()));
  await vi.advanceTimersByTimeAsync(3000);
  expect(ask).toHaveBeenCalledTimes(3);
  expect(changed).toHaveBeenCalledTimes(1);
  stop();
  await vi.advanceTimersByTimeAsync(10_000);
  expect(ask).toHaveBeenCalledTimes(3);
});

it("keeps the list on the screen when looking again finds no server", async () => {
  const server = fakeServer({ "/w": [file("a.txt")] });
  openFiles("/w");
  await row("a.txt");
  server.instead = (url) => (url.startsWith("/api/files/list") ? Promise.reject(new TypeError("offline")) : undefined);
  await server.changed();
  expect(names()).toEqual(["a.txt"]);
});

const dropped = (name: string) => ({ types: ["Files"], files: [new File(["x"], name)], items: [], getData: () => "", dropEffect: "none" });

it("uploads a file dropped on a place in the path there only", async () => {
  fakeServer({ "/w": [folder("a")], "/w/a": [file("in-a.txt")] });
  const sent = fakeUploads();
  openFiles("/w/a");
  await row("in-a.txt");
  const place = screen.getByRole("link", { name: "w" });
  fireEvent.dragEnter(place, { dataTransfer: dropped("x.txt") });
  fireEvent.drop(place, { dataTransfer: dropped("x.txt") });
  await tick();
  expect(sent.map((one) => one.path)).toEqual(["/w/x.txt"]);
});

it("takes the drop sign away after a file was dropped on a folder of the list", async () => {
  fakeServer({ "/w": [folder("a")] });
  const sent = fakeUploads();
  openFiles("/w");
  const target = await row("a");
  fireEvent.dragEnter(target, { dataTransfer: dropped("x.txt") });
  expect(screen.queryByText(t.dropHint)).not.toBeNull();
  fireEvent.drop(target, { dataTransfer: dropped("x.txt") });
  await tick();
  expect(sent.map((one) => one.path)).toEqual(["/w/a/x.txt"]);
  expect(screen.queryByText(t.dropHint)).toBeNull();
});

it("asks about the files of two uploads one after the other", async () => {
  fakeServer({ "/w": [file("one"), file("two")] });
  const sent = fakeUploads();
  openFiles("/w");
  await row("one");
  pickUploads("one");
  pickUploads("two");
  await sent[1].end(409);
  await sent[0].end(409);
  expect(screen.getByRole("dialog").textContent).toContain("two");
  fireEvent.click(screen.getByRole("button", { name: t.skip }));
  await tick();
  expect(screen.getByRole("dialog").textContent).toContain("one");
  fireEvent.click(screen.getByRole("button", { name: t.skip }));
  await tick();
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(screen.getAllByText(t.transferSkipped)).toHaveLength(2);
});

it("sends the rest of an upload when the screen was left and one file is there already", async () => {
  fakeServer({ "/w": [file("one")] });
  const sent = fakeUploads();
  const { unmount } = openFiles("/w");
  await row("one");
  pickUploads("one", "two", "three");
  unmount();
  await sent[0].end(409);
  expect(sent.map((one) => one.path)).toEqual(["/w/one", "/w/two"]);
  expect(sent.some((one) => one.overwrite)).toBe(false);
});

it("sends the rest of an upload when the screen is left with the question open", async () => {
  fakeServer({ "/w": [file("one")] });
  const sent = fakeUploads();
  const { unmount } = openFiles("/w");
  await row("one");
  pickUploads("one", "two");
  await sent[0].end(409);
  screen.getByRole("dialog");
  unmount();
  await tick();
  expect(sent.map((one) => one.path)).toEqual(["/w/one", "/w/two"]);
});

it("opens the box for a path only when asked, not in every folder after", async () => {
  fakeServer({ "/w": [folder("a")], "/w/a": [file("in-a.txt")] });
  openFiles("/w/a");
  await row("in-a.txt");
  press("l", { ctrlKey: true });
  fireEvent.keyDown(screen.getByRole("textbox", { name: t.pathInput }), { key: "Escape" });
  fireEvent.click(screen.getByRole("link", { name: "w" }));
  await row("a");
  await tick();
  expect(screen.queryByRole("textbox", { name: t.pathInput })).toBeNull();
});

it("leaves the files picked in the folder alone while search results are shown", async () => {
  const server = fakeServer({ "/w": [file("a.txt")] });
  const hit = { name: "found.txt", path: "/w/x/found.txt", rel: "x/found.txt", parent: "/w/x", kind: "file", symlink: false, size: 1, modified: 1, mode: 0o644, hidden: false };
  server.instead = (url) => (url.startsWith("/api/files/search") ? new Response(`event: hit\ndata: ${JSON.stringify(hit)}\n\nevent: done\ndata: {"count":1,"truncated":false}\n\n`) : undefined);
  openFiles("/w");
  fireEvent.click(await row("a.txt"));
  fireEvent.change(screen.getByRole("searchbox"), { target: { value: "found" } });
  const found = (await screen.findByText("found.txt")).closest("button")!;
  // Enter on a result is the result's own.
  expect(fireEvent.keyDown(found, { key: "Enter" })).toBe(true);
  press("Delete");
  await tick();
  expect(screen.queryByText("opened")).toBeNull();
  expect(server.asked.filter((one) => one.url === "/api/files/trash" && one.method === "POST")).toEqual([]);
});

it("asks before the page is closed with text typed in the quick look", async () => {
  fakeServer({ "/w": [file("a.txt")] });
  openFiles("/w");
  fireEvent.click(await row("a.txt"));
  press(" ");
  fireEvent.click(await screen.findByRole("button", { name: t.edit }));
  fireEvent.change(await screen.findByLabelText(t.editing), { target: { value: "typed" } });
  const leaving = new Event("beforeunload", { cancelable: true });
  window.dispatchEvent(leaving);
  expect(leaving.defaultPrevented).toBe(true);
});

it("does not save over a change that a slow refresh brought after editing began", async () => {
  const server = fakeServer({});
  render(<FilePreviewBody path="/w/race.txt" zoom={1} onZoom={() => undefined} />);
  await screen.findByTestId("file-text");
  let late = () => {};
  server.instead = (url, init) =>
    url.startsWith("/api/files/content") && init?.method !== "PUT"
      ? new Promise((done) => (late = () => done(new Response("theirs", { headers: { "content-type": "text/plain", etag: '"2"' } }))))
      : undefined;
  fireEvent.click(screen.getByRole("button", { name: t.refresh }));
  fireEvent.click(screen.getByRole("button", { name: t.edit }));
  fireEvent.change(await screen.findByLabelText(t.editing), { target: { value: "mine" } });
  late();
  await tick();
  fireEvent.click(screen.getByRole("button", { name: t.saveChanges }));
  await tick();
  const saved = server.asked.find((one) => one.method === "PUT")!;
  expect(new URL(saved.url, "http://x").searchParams.get("if_match")).toBe('"1"');
});

it("picks a run of files from the one clicked first, also when files came before it", async () => {
  const server = fakeServer({ "/w": [file("b"), file("c"), file("d")] });
  openFiles("/w");
  fireEvent.click(await row("b"));
  server.folders["/w"] = [file("a"), file("b"), file("c"), file("d")];
  await server.changed();
  fireEvent.click(await row("d"), { shiftKey: true });
  const picked = screen.getAllByTestId("file-row").filter((one) => one.dataset.selected).map((one) => one.dataset.entryKey);
  expect(picked).toEqual(["b", "c", "d"]);
});

it("closes a menu opened on a file of the folder being left", async () => {
  const server = fakeServer({ "/w": [folder("sub"), file("same.txt")], "/w/sub": [file("same.txt"), file("other.txt")] });
  openFiles("/w");
  await row("sub");
  let come = () => {};
  const listing = { path: "/w/sub", parent: "/w", home: "/home/me", entries: server.folders["/w/sub"], truncated: false, free_bytes: 1, total_bytes: 2, version: "1" };
  server.instead = (url) => (url.startsWith("/api/files/list") ? new Promise((done) => (come = () => done(new Response(JSON.stringify(listing))))) : undefined);
  fireEvent.doubleClick(await row("sub"));
  // The new folder is slow to come, and the old one still shows.
  fireEvent.contextMenu(await row("same.txt"));
  screen.getByRole("menu");
  come();
  await row("other.txt");
  // What it would do now, it would do to the file of that name in the other folder.
  expect(screen.queryByRole("menu")).toBeNull();
  expect(screen.getAllByTestId("file-row").filter((one) => one.dataset.selected)).toEqual([]);
});

it("stays open when a drag over its text ends outside it", () => {
  fakeServer({});
  const closed = vi.fn();
  const { container } = render(<QuickLook dirPath="/w" items={[file("dragged.txt")]} index={0} onIndexChange={() => undefined} onOpenFull={() => undefined} onClose={closed} onSaved={() => undefined} />);
  const veil = container.querySelector(".ql-backdrop")!;
  // The browser gives the click to what holds both ends of the drag.
  fireEvent.mouseDown(screen.getByRole("dialog"));
  fireEvent.mouseUp(veil);
  fireEvent.click(veil);
  expect(closed).not.toHaveBeenCalled();
  fireEvent.mouseDown(veil);
  fireEvent.mouseUp(veil);
  fireEvent.click(veil);
  expect(closed).toHaveBeenCalledTimes(1);
});

it("says so when the connection breaks in the middle of a file", async () => {
  const server = fakeServer({});
  server.instead = (url) =>
    url.startsWith("/api/files/content") ? new Response(new ReadableStream({ pull: (c) => c.error(new TypeError("network")) }), { headers: { "content-type": "text/plain" } }) : undefined;
  render(<FilePreviewBody path="/w/broken.md" zoom={1} onZoom={() => undefined} />);
  expect((await screen.findByRole("alert")).textContent).toBe(t.unreachable);
});

it("sorts a folder of very many files without making the page wait", () => {
  const many = Array.from({ length: 20_000 }, (_, n) => file(`run_${(n * 7919) % 20_000}_result.log`));
  const plain = new Intl.Collator(undefined, { numeric: true, sensitivity: "base" });
  const time = (work: () => unknown) => {
    const from = performance.now();
    work();
    return performance.now() - from;
  };
  const least = time(() => [...many].sort((a, b) => plain.compare(a.name, b.name)));
  expect(time(() => sortEntries(many, "name", "asc"))).toBeLessThan(least * 5);
});

it("sends a file once that was cancelled and tried again before its turn came", async () => {
  fakeServer({ "/w": [file("a")] });
  const sent = fakeUploads();
  openFiles("/w");
  await row("a");
  pickUploads("one", "two");
  fireEvent.click(within(screen.getByText("two").closest(".transfer-row")!).getByRole("button", { name: t.transferCancel }));
  fireEvent.click(screen.getByRole("button", { name: t.transferRetry }));
  await tick();
  expect(sent.map((one) => one.path)).toEqual(["/w/one", "/w/two"]);
  await sent[1].end(201);
  await sent[0].end(201);
  await tick();
  expect(sent.map((one) => one.path)).toEqual(["/w/one", "/w/two"]);
  expect(screen.getAllByText(t.transferDone)).toHaveLength(2);
});
