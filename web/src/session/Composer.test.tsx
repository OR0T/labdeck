import { act, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { api } from "../api";
import { Composer } from "./Composer";

vi.mock("../shell/useWide", () => ({ useWide: () => false }));

const box = () => screen.getByLabelText("메시지") as HTMLTextAreaElement;
const composer = <Composer pane="%1" state="done" onSend={() => {}} onOpenTerminal={() => {}} />;

beforeEach(() => localStorage.clear());
afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

test("commands are suggested once the server is reached again", async () => {
  let up = false;
  vi.spyOn(api, "get").mockImplementation((path) => {
    if (!path.endsWith("/commands")) return Promise.resolve({ mode: null }) as never;
    return (up ? Promise.resolve([{ name: "compact", description: "", source: "" }]) : Promise.reject(new Error("offline"))) as never;
  });
  render(composer);
  const type = (value: string) => act(async () => void fireEvent.change(box(), { target: { value } }));
  await type("/c");
  expect(screen.queryByRole("option")).toBeNull();
  up = true;
  await type("/co");
  expect(screen.getByRole("option").textContent).toContain("/compact");
});
