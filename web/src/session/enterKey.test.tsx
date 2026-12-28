// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { api } from "../api";
import { Composer } from "./Composer";
import { MenuSheet, type Menu } from "./MenuSheet";

vi.mock("../shell/useWide", () => ({ useWide: () => true }));

beforeEach(() => localStorage.clear());
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

const menu: Menu = { title: "어느 쪽?", context: ["Ask · 방향"], choices: [{ number: 1, label: "A", typed: false }, { number: 2, label: "Type something else", typed: true }], next: false, last: false, ask: { at: 1, of: 1, answered: false } };

// Safari finishes the syllable first and then reports Enter with the input method's key code.
const safari = { key: "Enter", keyCode: 229, isComposing: false };
const composing = { key: "Enter", keyCode: 229, isComposing: true };

test("Enter right after a Hangul syllable sends the message in Safari", async () => {
  vi.spyOn(api, "get").mockResolvedValue({ mode: null });
  const onSend = vi.fn();
  render(<Composer pane="%1" mailbox="%1" target={{ kind: "claude" }} state="done" onSend={onSend} onOpenTerminal={() => {}} />);
  const box = screen.getByLabelText("메시지");
  await act(async () => void fireEvent.change(box, { target: { value: "안녕" } }));
  await act(async () => void fireEvent.keyDown(box, composing));
  expect(onSend).not.toHaveBeenCalled();
  await act(async () => void fireEvent.keyDown(box, safari));
  expect(onSend).toHaveBeenCalledTimes(1);
});

test("Enter right after a Hangul syllable gives the written answer in Safari", async () => {
  vi.useFakeTimers();
  vi.spyOn(api, "get").mockResolvedValue({ menu });
  const post = vi.spyOn(api, "post").mockResolvedValue({ menu: null });
  render(<MenuSheet pane="%1" onOpenTerminal={() => {}} />);
  await act(() => vi.advanceTimersByTimeAsync(0));
  await act(() => vi.advanceTimersByTimeAsync(400));
  const box = screen.getByRole("textbox");
  await act(async () => void fireEvent.change(box, { target: { value: "둘 다" } }));
  await act(async () => void fireEvent.keyDown(box, composing));
  expect(post).not.toHaveBeenCalled();
  await act(async () => void fireEvent.keyDown(box, safari));
  expect(post).toHaveBeenCalledTimes(1);
  vi.useRealTimers();
});
