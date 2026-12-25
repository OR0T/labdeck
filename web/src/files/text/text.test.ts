import { describe, expect, it } from "vitest";
import { ansiRuns, stripAnsi } from "./ansi";
import { highlightLine } from "./highlight";
import { severityOf } from "./severity";

const kinds = (line: string, dialect: string) =>
  highlightLine(line, dialect).filter((t) => t.kind !== "plain").map((t) => [t.kind, t.text]);
const whole = (line: string, dialect: string) => highlightLine(line, dialect).map((t) => t.text).join("");

describe("ANSI colours", () => {
  it("are shown or dropped, never left as codes", () => {
    const line = "\x1b[1;31mError\x1b[0m: \x1b[38;5;208mbad\x1b[0m \x1b]0;title\x07x\x1b[K";
    expect(stripAnsi(line)).toBe("Error: bad x");
    expect(ansiRuns(line)).toEqual([{ text: "Error", style: "ansi-1 ansi-bold" }, { text: ": bad x", style: "" }]);
    expect(ansiRuns("a\x1b")).toEqual([{ text: "a", style: "" }]);
  });
});

describe("netlist colours", () => {
  it("know SPICE comments and continuation lines", () => {
    expect(kinds("* a comment with .subckt", "spice")).toEqual([["cmt", "* a comment with .subckt"]]);
    expect(kinds(".subckt inv a y $ pins", "spice")).toEqual([["kw", ".subckt"], ["cmt", "$ pins"]]);
    expect(kinds("+ w=1.5u l=60n", "spice")).toEqual([["kw", "+"], ["num", "1.5u"], ["num", "60n"]]);
    expect(whole("  + w=1u", "spice")).toBe("  + w=1u");
  });
  it("know Verilog comments, numbers and words", () => {
    expect(kinds("assign a = 4'b10x0; // done", "verilog")).toEqual([["kw", "assign"], ["num", "4'b10x0"], ["cmt", "// done"]]);
    expect(kinds('initial $display("//x");', "verilog")).toEqual([["kw", "initial"], ["type", "$display"], ["str", '"//x"']]);
  });
  it("lose no character", () => {
    for (const dialect of ["spice", "spectre", "verilog", "lef", "def", "lib", "tcl", "sdc"]) {
      const line = '  x "unclosed $a ; # /* c 1.0e-3 \\ +';
      expect(whole(line, dialect)).toBe(line);
    }
  });
});

describe("the tint of a line", () => {
  it("marks errors and warnings and leaves counts of none", () => {
    for (const line of ["**ERROR: (IMPSP-365): x", "Error   : x [TUI-61]", "ERROR (SPECTRE-16384): x", "Error-[SE] x", "xmvlog: *E,EXP x", "a.c:1:2: error: x", "ValueError: x", "make: *** [all] Error 2"]) {
      expect(severityOf(line), line).toBe("error");
    }
    for (const line of ["**WARN: (X): y", "Warning : y", "WARNING (SPECTRE-1): y", "xmelab: *W,CU y", "CRITICAL WARNING: y"]) {
      expect(severityOf(line), line).toBe("warning");
    }
    for (const line of ["0 errors", "Error: 0", "Errors: 0, Warnings: 0", "0 error(s), 0 warning(s)", "  Iteration |Rhs| factor |step| error", "set_message -severity error"]) {
      expect(severityOf(line), line).toBe(null);
    }
  });
});
