import { act, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { api } from "../api";
import { strings } from "../strings";
import { Outside } from "./Authenticator";

const t = strings.settings.outside;

afterEach(() => vi.restoreAllMocks());

test("the address is copied also where the browser gives the page no clipboard", async () => {
  // As for a page opened by a plain http name.
  expect(navigator.clipboard).toBeUndefined();
  vi.spyOn(api, "get").mockResolvedValue({ available: true, state: "on", address: "https://made-up.example" });
  const copied = vi.fn(() => true);
  Object.assign(document, { execCommand: copied });
  render(<Outside />);
  const button = await screen.findByRole("button", { name: t.copy });
  await act(async () => void fireEvent.click(button));
  expect(copied).toHaveBeenCalledWith("copy");
  expect(button.textContent).toBe(t.copied);
});
