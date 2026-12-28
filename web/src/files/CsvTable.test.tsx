import { fireEvent, render } from "@testing-library/react";
import { expect, it } from "vitest";
import { CsvTable } from "./CsvTable";

it("draws the rows of a long table as they are scrolled to", () => {
  const rows = [["n"], ...Array.from({ length: 700 }, (_, i) => [`row ${i + 1}`])];
  const { container } = render(<CsvTable rows={rows} />);
  const drawn = () => container.querySelectorAll("tbody tr").length;
  const table = container.querySelector(".fileview-csv")!;
  let height = 9000;
  Object.defineProperties(table, { scrollHeight: { get: () => height }, clientHeight: { get: () => 600 } });
  expect(drawn()).toBe(300);
  table.scrollTop = 1000;
  fireEvent.scroll(table);
  expect(drawn()).toBe(300);
  table.scrollTop = 8000;
  fireEvent.scroll(table);
  expect(drawn()).toBe(600);
  height = 18000;
  table.scrollTop = 17000;
  fireEvent.scroll(table);
  expect(drawn()).toBe(700);
  expect(container.querySelector("tbody tr:last-child")!.textContent).toBe("700row 700");
});
