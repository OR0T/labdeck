import { expect, it } from "vitest";
import { relayBase, reviewUrl, shortFolder } from "./address";

it("addresses a review server by the name the app itself was opened with", () => {
  expect(reviewUrl("localhost", 8774, "/")).toBe("http://localhost:8774/");
  expect(reviewUrl("127.0.0.1", 8775, "/?artifact=my%20slides")).toBe("http://127.0.0.1:8775/?artifact=my%20slides");
  // A path that could name another host is not used.
  expect(reviewUrl("localhost", 8774, "@evil.example/")).toBe("http://localhost:8774/");
  expect(reviewUrl("localhost", 8774, "")).toBe("http://localhost:8774/");
});

it("names a tool under labdeck's own port", () => {
  expect(relayBase("p8785-abc", "8770")).toBe("http://p8785-abc.labdeck.localhost:8770");
});

it("shortens a folder to its last two parts", () => {
  expect(shortFolder("/home/me/work/papers/fusion cell")).toBe("…/papers/fusion cell");
  expect(shortFolder("/work/talks")).toBe("/work/talks");
  expect(shortFolder("/work/talks/")).toBe("/work/talks");
  expect(shortFolder(null)).toBe("");
});
