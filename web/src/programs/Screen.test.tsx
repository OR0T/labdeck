import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { api } from "../api";
import { Screen } from "./Screen";

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

it("reports a rejected paste only from the current program frame", async () => {
  vi.stubGlobal("matchMedia", () => ({ matches: false }));
  vi.spyOn(api, "post").mockResolvedValue({ name: "xpra-1" });
  await act(async () => { render(<Screen workspace="w" on shown off={null} />); });
  const frame = screen.getByTitle<HTMLIFrameElement>("프로그램 화면");
  const failure = (origin: string) => act(() => void window.dispatchEvent(new MessageEvent("message", {
    origin, source: frame.contentWindow, data: { type: "labdeck-xpra-paste-failed" },
  })));
  failure("https://other.invalid");
  expect(screen.queryByRole("alert")).toBeNull();
  failure(new URL(frame.src).origin);
  expect(screen.getByRole("alert")).toHaveTextContent("글을 보내지 못했습니다");
  fireEvent.click(screen.getByRole("button", { name: "닫기" }));
  expect(screen.queryByRole("alert")).toBeNull();
});

it("gives a text back that could not be sent to a program", async () => {
  vi.stubGlobal("matchMedia", () => ({ matches: false }));
  vi.spyOn(api, "post").mockResolvedValue({ name: "xpra-1" });
  await act(async () => { render(<Screen workspace="w" on shown off={null} />); });
  const frame = screen.getByTitle<HTMLIFrameElement>("프로그램 화면");
  fireEvent.click(screen.getByRole("button", { name: "클립보드" }));
  fireEvent.change(screen.getByRole("textbox"), { target: { value: "report_timing" } });
  fireEvent.submit(screen.getByRole("textbox").closest("form")!);
  expect(screen.queryByRole("textbox")).toBeNull();
  act(() => void window.dispatchEvent(new MessageEvent("message", {
    origin: new URL(frame.src).origin, source: frame.contentWindow, data: { type: "labdeck-xpra-paste-failed" },
  })));
  expect(screen.getByRole("textbox")).toHaveValue("report_timing");
});

it("copies what a program copied also on a page without the browser's clipboard, and says so only when it did", async () => {
  vi.stubGlobal("matchMedia", () => ({ matches: false }));
  vi.spyOn(api, "post").mockResolvedValue({ name: "xpra-1" });
  const copy = vi.fn(() => false);
  Object.assign(document, { execCommand: copy });
  // Let the mocked open request and the frame's message listener settle before posting.
  await act(async () => { render(<Screen workspace="w" on shown off={null} />); });
  const frame = screen.getByTitle<HTMLIFrameElement>("프로그램 화면");
  const origin = new URL(frame.src).origin;
  act(() => void window.dispatchEvent(new MessageEvent("message", { origin, source: frame.contentWindow, data: { type: "labdeck-xpra-clipboard", text: "net_42" } })));
  fireEvent.click(screen.getByRole("button", { name: "클립보드" }));
  fireEvent.click(screen.getByRole("button", { name: "복사" }));
  await act(async () => undefined);
  expect(screen.queryByText("복사했습니다")).toBeNull();
  copy.mockReturnValue(true);
  fireEvent.click(screen.getByRole("button", { name: "복사" }));
  await waitFor(() => expect(screen.getByText("복사했습니다")).toBeVisible());
  expect(copy).toHaveBeenLastCalledWith("copy");
});
