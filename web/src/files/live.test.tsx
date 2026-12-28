import { act, fireEvent, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { strings } from "../strings";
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

it("keeps the list on the screen when looking again finds no server", async () => {
  const server = fakeServer({ "/w": [file("a.txt")] });
  openFiles("/w");
  await row("a.txt");
  server.instead = (url) => (url.startsWith("/api/files/list") ? Promise.reject(new TypeError("offline")) : undefined);
  await server.changed();
  expect(names()).toEqual(["a.txt"]);
});
