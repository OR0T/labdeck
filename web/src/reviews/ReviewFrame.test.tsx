import { act, fireEvent, render, screen } from "@testing-library/react";
import { Link, MemoryRouter } from "react-router-dom";
import { afterEach, expect, test, vi } from "vitest";
import { api, ApiError } from "../api";
import ReviewFrame from "./ReviewFrame";

vi.mock("../shell/useWide", () => ({ useWide: () => false, useRoomForWindows: () => false }));
afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

test("a document asked for before another does not take its place when its answer comes late", async () => {
  vi.spyOn(api, "get").mockResolvedValue([{ port: 7001 }, { port: 7002 }]);
  vi.spyOn(api, "post").mockImplementation((path) => Promise.reject(path.endsWith("/launch") ? new ApiError(404, "no_launch", "") : new ApiError(500, "error", "")) as never);
  const answer = new Map<string, () => void>();
  vi.stubGlobal("fetch", (url: string) => new Promise<void>((done) => answer.set(new URL(url).port, done)));
  render(
    <MemoryRouter initialEntries={["/reviews/open?port=7001&name=one&path=/"]}>
      <Link to="/reviews/open?port=7002&name=two&path=/">other</Link>
      <ReviewFrame />
    </MemoryRouter>,
  );
  await vi.waitFor(() => expect(answer.has("7001")).toBe(true));
  await act(async () => void fireEvent.click(screen.getByText("other")));
  await vi.waitFor(() => expect(answer.has("7002")).toBe(true));
  await act(async () => answer.get("7002")!());
  await act(async () => answer.get("7001")!());
  expect(document.querySelector("iframe")!.src).toContain(":7002/");
});
