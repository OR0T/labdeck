import { act, fireEvent, render, screen } from "@testing-library/react";
import { MemoryRouter, Route, Routes, useNavigate } from "react-router-dom";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { KeptApart, Mishap } from "./Mishap";

let broken = true;
function Screen() {
  if (broken) throw new Error("made up");
  return <p>works</p>;
}
let go: (path: string) => void;
function Menu() {
  go = useNavigate();
  return <nav>menu</nav>;
}
const app = () =>
  render(
    <MemoryRouter initialEntries={["/a"]}>
      <Menu />
      <Routes>
        <Route element={<KeptApart />}>
          <Route path="a" element={<Screen />} />
          <Route path="b" element={<p>another</p>} />
        </Route>
      </Routes>
    </MemoryRouter>,
  );

beforeEach(() => {
  broken = true;
  vi.spyOn(console, "error").mockImplementation(() => undefined);
});
afterEach(() => vi.restoreAllMocks());

it("a screen that fails says so in its place, and opens again", () => {
  app();
  expect(screen.getByText("menu")).toBeTruthy();
  expect(screen.getByRole("alert").textContent).toContain("이 화면을 보여 주지 못했습니다");
  broken = false;
  fireEvent.click(screen.getByRole("button", { name: "다시 열기" }));
  expect(screen.getByText("works")).toBeTruthy();
});

it("going to another screen leaves the failure behind", () => {
  app();
  act(() => go("/b"));
  expect(screen.getByText("another")).toBeTruthy();
  expect(screen.queryByRole("alert")).toBeNull();
});

it("what lies over a screen leaves when it fails", () => {
  const left = vi.fn();
  const { container } = render(<Mishap at="x" onFail={left}><Screen /></Mishap>);
  expect(left).toHaveBeenCalledTimes(1);
  expect(container.textContent).toBe("");
});
