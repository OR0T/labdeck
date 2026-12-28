import { act, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { api } from "../api";
import { Composer } from "./Composer";

vi.mock("../shell/useWide", () => ({ useWide: () => false }));

const box = () => screen.getByLabelText("메시지") as HTMLTextAreaElement;
const composer = <Composer pane="%1" mailbox="%1" target={{ kind: "claude" }} state="done" onSend={() => {}} onOpenTerminal={() => {}} />;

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

test("a file still being stored when the conversation is left is in the message on coming back", async () => {
  vi.spyOn(api, "get").mockResolvedValue({ mode: null });
  let stored = (_: Response) => {};
  vi.stubGlobal("fetch", () => new Promise<Response>((done) => (stored = done)));
  const first = render(composer);
  fireEvent.change(box(), { target: { value: "보세요" } });
  await act(async () => void fireEvent.change(document.querySelector("input[type=file]")!, { target: { files: [new File(["x"], "a.png")] } }));
  first.unmount();
  render(composer);
  fireEvent.change(box(), { target: { value: "보세요, 급합니다" } });
  await act(async () => stored(new Response(JSON.stringify({ path: "/home/me/a.png" }))));
  expect(box().value).toContain("/home/me/a.png");
  expect(box().value).toContain("보세요, 급합니다");
  expect(localStorage.getItem("labdeck.draft.%1")).toBe(JSON.stringify(box().value));
});
