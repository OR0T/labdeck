import { cleanup, fireEvent, render } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { Dialog } from "./Dialog";

afterEach(cleanup);

it("leaves Escape alone in a window that is put away", () => {
  const close = vi.fn();
  const box = (hidden: boolean) => (
    <div className="win" hidden={hidden}>
      <Dialog title="t" onClose={close}>
        x
      </Dialog>
    </div>
  );
  const { rerender } = render(box(true));
  fireEvent.keyDown(window, { key: "Escape" });
  expect(close).not.toHaveBeenCalled();
  rerender(box(false));
  fireEvent.keyDown(window, { key: "Escape" });
  expect(close).toHaveBeenCalledTimes(1);
});
