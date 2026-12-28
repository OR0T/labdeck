import { act, fireEvent, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { fakeServer, fakeUploads, file, folder, names, openFiles, pickUploads, row } from "./testServer";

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
