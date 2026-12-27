// A Jupyter notebook's JSON, of format 4 or 3, as the cells to draw. Anything unexpected in one
// cell or output is left out; a file that is no notebook at all answers null.

export type Output =
  | { kind: "text"; text: string; error: boolean; cut: boolean }
  | { kind: "image"; src: string }
  | { kind: "frame"; html: string }
  | { kind: "other"; type: string };

export interface Cell {
  type: "markdown" | "code" | "raw";
  source: string;
  count: number | null;
  outputs: Output[];
}

export interface Notebook {
  cells: Cell[];
  /** The extension of the code's language, such as ".py". */
  extension: string;
}

/** Characters of one output that are shown. */
const OUTPUT_CUT = 100_000;

type Json = Record<string, unknown>;
const object = (value: unknown): Json => (value && typeof value === "object" && !Array.isArray(value) ? (value as Json) : {});
const list = (value: unknown): unknown[] => (Array.isArray(value) ? value : []);
/** Text is written as one string or as a list of its lines. */
const joined = (value: unknown): string =>
  typeof value === "string" ? value : list(value).filter((v) => typeof v === "string").join("");

const text = (all: string, error = false): Output => ({ kind: "text", text: all.slice(0, OUTPUT_CUT), error, cut: all.length > OUTPUT_CUT });

function picture(type: string, value: unknown): Output | null {
  const data = joined(value).replace(/\s+/g, "");
  return /^[A-Za-z0-9+/]+={0,2}$/.test(data) ? { kind: "image", src: `data:${type};base64,${data}` } : null;
}

/** "<IPython.core.display.HTML object>" says nothing; the HTML beside it does. */
const NAMES_ONLY = /^<[\w.]+(?: object)?(?: at 0x[0-9a-fA-F]+)?>$/;

/** The one way an output of several kinds is shown. */
function rich(data: Json): Output | null {
  for (const type of ["image/png", "image/jpeg"]) {
    const found = type in data ? picture(type, data[type]) : null;
    if (found) return found;
  }
  const plain = joined(data["text/markdown"]) || joined(data["text/plain"]);
  const drawn = joined(data["text/html"]) || joined(data["image/svg+xml"]);
  if (plain && !(drawn && NAMES_ONLY.test(plain.trim()))) return text(plain);
  if (drawn) return { kind: "frame", html: drawn };
  const type = Object.keys(data)[0];
  return type ? { kind: "other", type } : null;
}

/** Format 3 names its kinds by short words. */
const OLD: Record<string, string> = {
  text: "text/plain", html: "text/html", svg: "image/svg+xml", png: "image/png", jpeg: "image/jpeg", javascript: "application/javascript",
};

function output(value: unknown): Output | null {
  const o = object(value);
  switch (o.output_type) {
    case "stream":
      return text(joined(o.text), (o.name ?? o.stream) === "stderr");
    case "error":
    case "pyerr": {
      const trace = list(o.traceback).filter((v) => typeof v === "string").join("\n");
      return text(trace || `${String(o.ename ?? "")}: ${String(o.evalue ?? "")}`, true);
    }
    case "execute_result":
    case "display_data":
    case "pyout": {
      if (o.data) return rich(object(o.data));
      const data: Json = {};
      for (const [short, type] of Object.entries(OLD)) if (short in o) data[type] = o[short];
      return rich(data);
    }
    default:
      return null;
  }
}

function cell(value: unknown): Cell {
  const c = object(value);
  const count = c.execution_count ?? c.prompt_number;
  const source = joined(c.source ?? c.input);
  if (c.cell_type === "code") {
    return {
      type: "code",
      source,
      count: typeof count === "number" ? count : null,
      outputs: list(c.outputs).map(output).filter((o) => o !== null),
    };
  }
  // Format 3 keeps headings apart.
  if (c.cell_type === "heading") {
    const level = Math.min(6, Math.max(1, Number(c.level) || 1));
    return { type: "markdown", source: `${"#".repeat(level)} ${source}`, count: null, outputs: [] };
  }
  return { type: c.cell_type === "markdown" ? "markdown" : "raw", source, count: null, outputs: [] };
}

export function parseNotebook(json: string): Notebook | null {
  let root: Json;
  try {
    root = object(JSON.parse(json));
  } catch {
    return null;
  }
  const cells =
    root.nbformat === 4 ? root.cells : root.nbformat === 3 ? list(root.worksheets).flatMap((w) => list(object(w).cells)) : null;
  if (!Array.isArray(cells)) return null;
  const language = object(object(root.metadata).language_info).file_extension;
  return { cells: cells.map(cell), extension: typeof language === "string" ? language : ".py" };
}
