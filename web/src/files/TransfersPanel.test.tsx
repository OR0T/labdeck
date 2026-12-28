import { act, fireEvent, screen, within } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { strings } from "../strings";
import { fakeServer, file, openFiles, pickUploads, row } from "./testServer";
import { uploadOne } from "./transfers";

const uploads: FakeXHR[] = [];
class FakeXHR {
  status = 0;
  name = "";
  size = 0;
  upload = { onprogress: null as ((event: ProgressEvent) => void) | null };
  onload: (() => void) | null = null;
  onabort: (() => void) | null = null;
  open() {}
  setRequestHeader() {}
  send(file: File) {
    this.name = file.name;
    this.size = file.size;
    uploads.push(this);
  }
  abort() { this.onabort?.(); }
  progress(loaded: number) {
    this.upload.onprogress?.(new ProgressEvent("progress", { loaded, total: this.size, lengthComputable: true }));
  }
  finish(status = 201) {
    this.status = status;
    this.onload?.();
  }
}

afterEach(() => {
  uploads.length = 0;
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

it("coalesces upload progress bursts but immediately reports the last byte", async () => {
  vi.stubGlobal("XMLHttpRequest", FakeXHR);
  let now = 0;
  vi.spyOn(performance, "now").mockImplementation(() => now);
  const progress: number[] = [];
  const request = uploadOne("/work/a", new File(["0123456789"], "a"), { overwrite: false, mkdirs: false }, (n) => progress.push(n));
  for (let loaded = 1; loaded <= 10; loaded++) {
    now += 20;
    uploads[0].progress(loaded);
  }
  expect(progress).toEqual([7, 10]);
  request.abort();
  expect((await request.promise).aborted).toBe(true);
});

it("distinguishes bytes sent from server confirmation and identifies the file to retry", async () => {
  const t = strings.files;
  fakeServer({ "/w": [file("ready.txt")] });
  vi.stubGlobal("XMLHttpRequest", FakeXHR);
  openFiles("/w");
  await row("ready.txt");
  pickUploads("a.txt", "b.txt");
  await act(async () => uploads[0].progress(1));
  expect(screen.getByRole("progressbar", { name: "a.txt" })).toHaveAttribute("aria-valuenow", "100");
  expect(screen.getByText(t.saving)).toBeInTheDocument();
  expect(screen.getByText(`${t.transferDone} 0/2`)).toBeInTheDocument();
  await act(async () => uploads[0].finish(500));
  expect(screen.getByRole("button", { name: t.transferCancel })).toHaveAccessibleDescription("b.txt");
  fireEvent.click(within(screen.getByRole("alert")).getByRole("button", { name: strings.notices.close }));
  expect(screen.queryByRole("alert")).toBeNull();
  expect(screen.getByRole("progressbar", { name: "b.txt" })).toBeInTheDocument();
  const retry = screen.getByRole("button", { name: t.transferRetry });
  expect(retry).toHaveAccessibleDescription("a.txt");
  fireEvent.click(retry);
  await act(async () => uploads[1].finish());
  expect(screen.getByText(`${t.transferDone} 1/2`)).toBeInTheDocument();
  await act(async () => uploads[2].finish());
  expect(screen.getByText(`${t.transferDone} 2/2`)).toBeInTheDocument();
  expect(uploads.map((u) => u.name)).toEqual(["a.txt", "b.txt", "a.txt"]);
  expect(screen.queryByRole("progressbar", { name: "a.txt" })).toBeNull();
});
