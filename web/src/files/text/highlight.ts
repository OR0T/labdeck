// Colours for netlists and libraries, a line at a time, so a file of any size costs only
// what is on the screen.

import type { CodeToken, TokenKind } from "../preview";

const WORDS: Record<string, string> = {
  verilog:
    "module endmodule macromodule primitive endprimitive input output inout wire reg logic bit byte int integer parameter localparam defparam assign always always_ff always_comb always_latch initial begin end if else case casex casez endcase for while generate endgenerate genvar function endfunction task endtask posedge negedge typedef struct enum supply0 supply1 tri interface endinterface package endpackage class endclass import specify endspecify",
  spice: "",
  spectre: "simulator global parameters subckt ends inline include section endsection model options save ic nodeset",
  lef: "MACRO END PIN PORT LAYER RECT POLYGON SITE SIZE CLASS ORIGIN FOREIGN SYMMETRY DIRECTION USE OBS VIA VIARULE UNITS VERSION PROPERTY TYPE PITCH WIDTH SPACING AREA LIBRARY BY",
  def: "DESIGN UNITS DIEAREA ROW TRACKS GCELLGRID COMPONENTS NETS SPECIALNETS PINS VIAS BLOCKAGES REGIONS GROUPS END PLACED FIXED COVER UNPLACED ROUTED NEW NET LAYER DIRECTION USE VERSION",
  lib: "library cell pin bus bundle timing internal_power leakage_power ff latch values index_1 index_2 index_3 direction function capacitance area related_pin timing_sense timing_type cell_rise cell_fall rise_transition fall_transition",
  tcl: "proc set if else elseif for foreach while switch return source expr puts lappend lindex list dict incr catch break continue global upvar namespace package",
  sdc: "set create_clock create_generated_clock get_ports get_pins get_cells get_clocks set_input_delay set_output_delay set_false_path set_multicycle_path set_load set_clock_uncertainty set_max_delay set_min_delay set_driving_cell expr",
};
const SETS = new Map(Object.entries(WORDS).map(([name, words]) => [name, new Set(words.split(" "))]));

/** The most of one line that gets colours. */
const LONGEST = 2000;

export function highlightLine(line: string, dialect: string): CodeToken[] {
  if (line.length > LONGEST) return [{ kind: "plain", text: line }];
  const spice = dialect === "spice";
  const hdl = dialect === "verilog" || dialect === "lib" || dialect === "sdc";
  const trimmed = line.trimStart();
  const wholeComment =
    ((spice || dialect === "spectre") && trimmed.startsWith("*")) ||
    ((dialect === "tcl" || dialect === "sdc" || dialect === "lef" || dialect === "def") && trimmed.startsWith("#")) ||
    ((hdl || dialect === "spectre") && (trimmed.startsWith("/*") || trimmed.startsWith("* ") || trimmed === "*"));
  if (wholeComment) return [{ kind: "cmt", text: line }];

  const words = SETS.get(dialect);
  const tokens: CodeToken[] = [];
  const push = (kind: TokenKind, text: string) => {
    const last = tokens[tokens.length - 1];
    if (last?.kind === kind) last.text += text;
    else tokens.push({ kind, text });
  };
  // Order: comment to the line's end, string, number, word, anything else.
  const comment = [
    hdl || dialect === "spectre" ? String.raw`\/\/.*|\/\*.*?(?:\*\/|$)` : "",
    spice ? String.raw`(?<=^|\s)\$(?=\s|$).*|;.*|\/\/.*` : "",
    dialect === "tcl" ? String.raw`(?<=;\s*)#.*` : "",
  ].filter(Boolean).join("|") || "(?!)";
  const pattern = new RegExp(
    `(${comment})|("(?:[^"\\\\]|\\\\.)*"?)|((?<![\\w.])\\d[\\d_]*(?:\\.\\d+)?(?:[eE][+-]?\\d+)?(?:'[sS]?[bBoOdDhH][0-9a-fA-FxXzZ?_]+|[a-zA-Z]*))|((?<![\\w$])\\.?[A-Za-z_$\`][\\w$]*)|(\\s+|.)`,
    "g",
  );
  let start = 0;
  // A line that continues the one above.
  if (spice && trimmed.startsWith("+")) {
    start = line.indexOf("+") + 1;
    if (start > 1) push("plain", line.slice(0, start - 1));
    push("kw", "+");
  }
  pattern.lastIndex = start;
  for (let found = pattern.exec(line); found; found = pattern.exec(line)) {
    const [text, cmt, str, num, word] = found;
    if (cmt !== undefined) push("cmt", text);
    else if (str !== undefined) push("str", text);
    else if (num !== undefined) push("num", text);
    else if (word !== undefined) {
      if (spice && text.startsWith(".")) push("kw", text);
      else if (words?.has(text)) push("kw", text);
      else if (dialect === "verilog" && (text.startsWith("`") || text.startsWith("$"))) push("type", text);
      else push("plain", text);
    } else push("plain", text);
  }
  return tokens;
}
