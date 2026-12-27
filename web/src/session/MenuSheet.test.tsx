// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { api } from "../api";
import { MenuSheet, type Menu } from "./MenuSheet";

// Which lay-out it is does not matter here.
vi.mock("../shell/useWide", () => ({ useWide: () => false }));

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vi.useRealTimers();
});

const choice = (number: number, label: string, typed = false) => ({ number, label, typed });
const question: Menu = { title: "어느 쪽?", context: ["Ask · 방향"], choices: [choice(1, "A"), choice(2, "Type something else", true)], next: false, last: false, ask: { at: 1, of: 1, answered: false } };
const permission: Menu = { title: "Do you want to proceed?", context: ["Bash command", "ls"], choices: [choice(1, "Yes"), choice(2, "No")], next: false, last: false };

test("a menu that just took the place of another takes no tap at once", async () => {
  vi.useFakeTimers();
  vi.spyOn(api, "get").mockResolvedValue({ menu: question });
  const post = vi.spyOn(api, "post").mockResolvedValue({ menu: permission });
  render(<MenuSheet pane="%1" onOpenTerminal={() => {}} />);
  // The menu comes, then its moment passes.
  await act(() => vi.advanceTimersByTimeAsync(0));
  await act(() => vi.advanceTimersByTimeAsync(400));
  await act(async () => fireEvent.click(screen.getByRole("button", { name: "A" })));
  // The second tap of a double tap, where the choice was.
  const yes = screen.getByRole("button", { name: "Yes" }) as HTMLButtonElement;
  expect(yes.disabled).toBe(true);
  fireEvent.click(yes);
  expect(post).toHaveBeenCalledTimes(1);
  await act(() => vi.advanceTimersByTimeAsync(400));
  expect(yes.disabled).toBe(false);
});

test("closing is not offered while the field holds a text", async () => {
  vi.spyOn(api, "get").mockResolvedValue({ menu: { ...question, choices: [choice(1, "A"), choice(2, "쓰던 답")] } });
  render(<MenuSheet pane="%1" onOpenTerminal={() => {}} />);
  await screen.findByRole("button", { name: "쓰던 답" });
  expect(screen.queryByRole("button", { name: "닫기 (취소)" })).toBeNull();
});

test("the same menu, gone and back, takes no tap at once either", async () => {
  vi.useFakeTimers();
  const get = vi.spyOn(api, "get").mockResolvedValue({ menu: permission });
  render(<MenuSheet pane="%1" onOpenTerminal={() => {}} />);
  await act(() => vi.advanceTimersByTimeAsync(400));
  get.mockResolvedValue({ menu: null });
  await act(() => vi.advanceTimersByTimeAsync(2000));
  expect(screen.queryByRole("button", { name: "Yes" })).toBeNull();
  get.mockResolvedValue({ menu: permission });
  await act(() => vi.advanceTimersByTimeAsync(1600));
  await act(() => vi.advanceTimersByTimeAsync(100));
  const yes = screen.getByRole("button", { name: "Yes" }) as HTMLButtonElement;
  expect(yes.disabled).toBe(true);
  await act(() => vi.advanceTimersByTimeAsync(400));
  expect(yes.disabled).toBe(false);
});
