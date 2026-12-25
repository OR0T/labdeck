import { describe, expect, it } from "vitest";
import { columnName, formatCell } from "./numfmt";

const text = (value: number | string | boolean, fmt: string, date1904 = false) => formatCell(value, fmt, date1904).text;

describe("formatCell", () => {
  it("shows stored numbers plainly under General", () => {
    expect(text(1.5, "General")).toBe("1.5");
    expect(text(0.1 + 0.2, "General")).toBe("0.3");
    expect(text(123456789012, "General")).toBe("1.23457E+11");
    expect(text("abc", "General")).toBe("abc");
    expect(text(true, "General")).toBe("TRUE");
  });

  it("groups, rounds and pads as the code says", () => {
    expect(text(1234567.891, "#,##0.00")).toBe("1,234,567.89");
    expect(text(5, "0000")).toBe("0005");
    expect(text(0.4567, "0.0%")).toBe("45.7%");
    expect(text(1234567, "#,##0,")).toBe("1,235");
    expect(text(12345, "0.00E+00")).toBe("1.23E+04");
    expect(text(0.5, "#.##")).toBe(".5");
    expect(text(2.25, "# ?/?")).toBe("2 1/4");
  });

  it("takes the section for the sign, with its colour and literals", () => {
    const fmt = '#,##0;[Red](#,##0);"-"';
    expect(formatCell(-1200, fmt)).toEqual({ text: "(1,200)", color: "red" });
    expect(text(0, fmt)).toBe("-");
    expect(text(-3, "0.0")).toBe("-3.0");
    expect(text(1500, '[$₩-412]#,##0;-[$₩-412]#,##0')).toBe("₩1,500");
    expect(text(3, '0"개"')).toBe("3개");
    expect(text(1200, "_(* #,##0_);_(* (#,##0)")).toBe(" 1,200 ");
    expect(text("x", '0;0;0;"<"@">"')).toBe("<x>");
  });

  it("shows dates and times from serials", () => {
    expect(text(45000, "yyyy-mm-dd")).toBe("2023-03-15");
    expect(text(45000.5625, "yyyy-mm-dd h:mm")).toBe("2023-03-15 13:30");
    expect(text(45000.5625, "h:mm AM/PM")).toBe("1:30 PM");
    expect(text(45000, 'yyyy"년" m"월" d"일" (aaa)')).toBe("2023년 3월 15일 (수)");
    expect(text(45000, "d-mmm-yy")).toBe("15-Mar-23");
    expect(text(1.5, "[h]:mm:ss")).toBe("36:00:00");
    expect(text(1, "yyyy-mm-dd")).toBe("1900-01-01");
    expect(text(60, "yyyy-mm-dd")).toBe("1900-02-29");
    expect(text(61, "yyyy-mm-dd")).toBe("1900-03-01");
    expect(text(0, "yyyy-mm-dd", true)).toBe("1904-01-01");
    expect(text(-1, "yyyy-mm-dd")).toBe("-1");
  });

  it("names columns as a spreadsheet does", () => {
    expect([0, 25, 26, 16383].map(columnName)).toEqual(["A", "Z", "AA", "XFD"]);
  });
});
