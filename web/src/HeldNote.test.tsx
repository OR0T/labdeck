import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { HeldNote } from "./HeldNote";

describe("HeldNote", () => {
  it("tells the owner that another program holds the IPv6 address and which address to use", () => {
    render(<HeldNote port={8770} />);
    const note = screen.getByRole("alert");
    expect(note).toHaveTextContent("[::1]:8770");
    expect(note).toHaveTextContent("http://127.0.0.1:8770");
  });
});
