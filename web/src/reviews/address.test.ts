import { expect, it } from "vitest";
import { reviewUrl, shortFolder } from "./address";

it("addresses a review server by the name the app itself was opened with", () => {
  expect(reviewUrl("localhost", 8774, null)).toBe("http://localhost:8774/");
  expect(reviewUrl("127.0.0.1", 8775, "my slides")).toBe("http://127.0.0.1:8775/?artifact=my%20slides");
});

it("shortens a folder to its last two parts", () => {
  expect(shortFolder("/home/me/work/papers/fusion cell")).toBe("…/papers/fusion cell");
  expect(shortFolder("/work/talks")).toBe("/work/talks");
  expect(shortFolder("/work/talks/")).toBe("/work/talks");
  expect(shortFolder(null)).toBe("");
});
