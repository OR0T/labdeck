import { act, fireEvent, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { fakeServer, fakeUploads, file, folder, names, openFiles, pickUploads, press, row } from "./testServer";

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
