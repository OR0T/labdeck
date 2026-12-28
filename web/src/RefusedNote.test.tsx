import { fireEvent, render, screen } from "@testing-library/react";
import { beforeEach, expect, it } from "vitest";
import { RefusedNote } from "./RefusedNote";

beforeEach(() => localStorage.clear());

it("tells which version was refused until it is closed, and again for the next one", () => {
  const { rerender } = render(<RefusedNote version="1.7.0" running="1.6.15" />);
  expect(screen.getByRole("alert").textContent).toContain("1.7.0");
  expect(screen.getByRole("alert").textContent).toContain("1.6.15");
  fireEvent.click(screen.getByRole("button", { name: "닫기" }));
  expect(screen.queryByRole("alert")).toBeNull();
  rerender(<RefusedNote version="1.7.1" running="1.6.15" />);
  expect(screen.getByRole("alert").textContent).toContain("1.7.1");
});
