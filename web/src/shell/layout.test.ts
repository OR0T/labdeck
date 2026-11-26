import { expect, it } from "vitest";
import { chooseDock, chosenDock } from "./layout";

it("hides the Dock unless it was asked to stay", () => {
  localStorage.clear();
  expect(chosenDock()).toBe("hide");
  chooseDock("show");
  expect(chosenDock()).toBe("show");
  chooseDock("hide");
  expect(chosenDock()).toBe("hide");
});
