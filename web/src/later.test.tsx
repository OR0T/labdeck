import { act, render, screen } from "@testing-library/react";
import { Component, type ReactNode } from "react";
import { expect, it, vi } from "vitest";
import { later } from "./later";

const Hello = ({ name }: { name: string }) => <p>hello {name}</p>;

it("shows what waits, then the component as soon as its code came", async () => {
  let come = (_: { default: typeof Hello }) => {};
  const load = vi.fn(() => new Promise<{ default: typeof Hello }>((done) => (come = done)));
  const Later = later(load, () => <p>waiting</p>);
  const { unmount } = render(<Later name="a" />);
  expect(screen.getByText("waiting")).toBeTruthy();
  await act(async () => come({ default: Hello }));
  expect(screen.getByText("hello a")).toBeTruthy();
  expect(screen.queryByText("waiting")).toBeNull();

  // From then on it is there at once.
  unmount();
  render(<Later name="b" />);
  expect(screen.getByText("hello b")).toBeTruthy();
  expect(load).toHaveBeenCalledTimes(1);
});

it("fails as a component does when its code does not come", async () => {
  class Caught extends Component<{ children: ReactNode }> {
    state = { said: "" };
    static getDerivedStateFromError = (error: Error) => ({ said: error.message });
    render = () => this.state.said || this.props.children;
  }
  const quiet = vi.spyOn(console, "error").mockImplementation(() => undefined);
  const Later = later<object>(() => Promise.reject(new Error("gone")));
  render(<Caught><Later /></Caught>);
  expect(await screen.findByText("gone")).toBeTruthy();
  quiet.mockRestore();
});
