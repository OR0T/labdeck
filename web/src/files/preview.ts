// Pure preview parsers: RFC 4180 CSV/TSV parser and lightweight code syntax tokenizer.

import { extensionOf } from "./format";

export interface CsvData {
  rows: string[][];
  truncated: boolean;
}

const MAX_CSV_ROWS = 5000;

/** Parses CSV or TSV text into rows/columns, handling quoted fields and escaped quotes. */
export function parseCsv(text: string, delimiter: "," | "\t" = ","): CsvData {
  const rows: string[][] = [];
  let row: string[] = [];
  let field = "";
  let inQuotes = false;
  let truncated = false;

  for (let i = 0; i < text.length; i++) {
    const ch = text[i];
    if (inQuotes) {
      if (ch === '"') {
        if (text[i + 1] === '"') {
          field += '"';
          i++;
        } else {
          inQuotes = false;
        }
      } else {
        field += ch;
      }
      continue;
    }

    if (ch === '"' && field === "") {
      inQuotes = true;
    } else if (ch === delimiter) {
      row.push(field);
      field = "";
    } else if (ch === "\r" || ch === "\n") {
      if (ch === "\r" && text[i + 1] === "\n") i++;
      row.push(field);
      field = "";
      if (row.length > 1 || row[0] !== "") {
        rows.push(row);
        if (rows.length >= MAX_CSV_ROWS) {
          truncated = true;
          break;
        }
      }
      row = [];
    } else {
      field += ch;
    }
  }

  if (!truncated && (field !== "" || row.length > 0)) {
    row.push(field);
    rows.push(row);
  }
  return { rows, truncated };
}

export type TokenKind = "plain" | "kw" | "str" | "num" | "cmt" | "type";

export interface CodeToken {
  kind: TokenKind;
  text: string;
}

const LANG_KEYWORDS: Record<string, Set<string>> = {
  c: new Set([
    "if", "else", "for", "while", "do", "switch", "case", "default", "break", "continue", "return", "struct",
    "enum", "union", "typedef", "const", "static", "extern", "inline", "sizeof", "void", "int", "char", "float",
    "double", "long", "short", "unsigned", "signed", "bool", "true", "false", "NULL", "nullptr", "class",
    "namespace", "template", "typename", "public", "private", "protected", "virtual", "override", "auto", "using",
  ]),
  js: new Set([
    "import", "export", "from", "default", "const", "let", "var", "function", "return", "if", "else", "for",
    "while", "do", "switch", "case", "break", "continue", "try", "catch", "finally", "throw", "new", "class",
    "extends", "implements", "interface", "type", "enum", "async", "await", "yield", "true", "false", "null",
    "undefined", "typeof", "instanceof", "in", "of", "as", "readonly", "public", "private",
  ]),
  py: new Set([
    "def", "class", "return", "if", "elif", "else", "for", "while", "break", "continue", "pass", "import", "from",
    "as", "try", "except", "finally", "raise", "with", "yield", "lambda", "async", "await", "and", "or", "not",
    "in", "is", "True", "False", "None", "global", "nonlocal", "assert", "del",
  ]),
  rs: new Set([
    "fn", "let", "mut", "const", "static", "pub", "use", "mod", "struct", "enum", "trait", "impl", "for", "in",
    "while", "loop", "if", "else", "match", "return", "break", "continue", "async", "await", "move", "ref",
    "where", "type", "unsafe", "extern", "crate", "self", "Self", "super", "true", "false", "Some", "None", "Ok", "Err",
  ]),
  sh: new Set([
    "if", "then", "else", "elif", "fi", "for", "while", "until", "do", "done", "case", "esac", "in", "function",
    "return", "exit", "export", "local", "readonly", "set", "unset", "shift", "source", "true", "false",
  ]),
  hdl: new Set([
    "module", "endmodule", "input", "output", "inout", "wire", "reg", "logic", "bit", "byte", "int", "parameter",
    "localparam", "assign", "always", "always_ff", "always_comb", "begin", "end", "if", "else", "case", "endcase",
    "for", "generate", "endgenerate", "function", "endfunction", "posedge", "negedge", "typedef", "struct", "enum",
  ]),
  sql: new Set([
    "SELECT", "FROM", "WHERE", "JOIN", "LEFT", "RIGHT", "INNER", "OUTER", "ON", "GROUP", "BY", "ORDER", "LIMIT",
    "INSERT", "INTO", "VALUES", "UPDATE", "SET", "DELETE", "CREATE", "TABLE", "INDEX", "DROP", "ALTER", "AS",
    "AND", "OR", "NOT", "NULL", "IS", "IN", "DISTINCT", "COUNT", "SUM", "AVG", "MIN", "MAX",
  ]),
};

function langGroup(filename: string): { kw: Set<string>; hashCmt: boolean; slashCmt: boolean; sql?: boolean } | null {
  const ext = extensionOf(filename);
  const lower = filename.toLowerCase();
  if (["ts", "tsx", "js", "jsx", "mjs", "cjs"].includes(ext)) return { kw: LANG_KEYWORDS.js, hashCmt: false, slashCmt: true };
  if (ext === "py") return { kw: LANG_KEYWORDS.py, hashCmt: true, slashCmt: false };
  if (ext === "rs") return { kw: LANG_KEYWORDS.rs, hashCmt: false, slashCmt: true };
  if (["c", "h", "cc", "cpp", "hpp", "go", "java", "kt", "swift", "css", "scss"].includes(ext)) {
    return { kw: LANG_KEYWORDS.c, hashCmt: false, slashCmt: true };
  }
  if (["v", "sv", "vh", "svh"].includes(ext)) return { kw: LANG_KEYWORDS.hdl, hashCmt: false, slashCmt: true };
  if (["sh", "bash", "zsh", "tcl", "yaml", "yml", "toml", "rb", "r", "nix", "cmake"].includes(ext) || lower === "makefile" || lower === "dockerfile") {
    return { kw: LANG_KEYWORDS.sh, hashCmt: true, slashCmt: false };
  }
  if (ext === "sql") return { kw: LANG_KEYWORDS.sql, hashCmt: false, slashCmt: false, sql: true };
  if (ext === "json" || ext === "html" || ext === "htm" || ext === "xml") {
    return { kw: new Set(["true", "false", "null"]), hashCmt: false, slashCmt: false };
  }
  return null;
}

export function isHighlightable(filename: string): boolean {
  return langGroup(filename) !== null;
}

/** Tokenizes code for lightweight syntax highlighting without external dependencies. */
export function tokenizeCode(source: string, filename: string): CodeToken[] {
  const lang = langGroup(filename);
  if (!lang) return [{ kind: "plain", text: source }];

  const tokens: CodeToken[] = [];
  const push = (kind: TokenKind, text: string) => {
    if (!text) return;
    const prev = tokens[tokens.length - 1];
    if (prev && prev.kind === kind) prev.text += text;
    else tokens.push({ kind, text });
  };

  const n = source.length;
  let i = 0;
  while (i < n) {
    const ch = source[i];
    const next = source[i + 1];

    // Line comments
    if ((lang.hashCmt && ch === "#") || (lang.slashCmt && ch === "/" && next === "/") || (lang.sql && ch === "-" && next === "-")) {
      let j = i;
      while (j < n && source[j] !== "\n") j++;
      push("cmt", source.slice(i, j));
      i = j;
      continue;
    }

    // Block comments /* ... */
    if (lang.slashCmt && ch === "/" && next === "*") {
      const end = source.indexOf("*/", i + 2);
      const j = end === -1 ? n : end + 2;
      push("cmt", source.slice(i, j));
      i = j;
      continue;
    }

    // Strings ("...", '...', `...`)
    if (ch === '"' || ch === "'" || ch === "`") {
      let j = i + 1;
      while (j < n && source[j] !== ch) {
        if (source[j] === "\\" && j + 1 < n) j += 2;
        else if (ch !== "`" && source[j] === "\n") break;
        else j++;
      }
      if (j < n && source[j] === ch) j++;
      push("str", source.slice(i, j));
      i = j;
      continue;
    }

    // Numbers
    if ((ch >= "0" && ch <= "9") && (i === 0 || !/[A-Za-z0-9_$]/.test(source[i - 1]))) {
      let j = i;
      if (ch === "0" && (next === "x" || next === "X" || next === "b" || next === "B" || next === "o" || next === "O")) {
        j += 2;
        while (j < n && /[0-9a-fA-F_]/.test(source[j])) j++;
      } else {
        while (j < n && /[0-9._eE+-]/.test(source[j])) {
          if ((source[j] === "+" || source[j] === "-") && source[j - 1] !== "e" && source[j - 1] !== "E") break;
          j++;
        }
      }
      push("num", source.slice(i, j));
      i = j;
      continue;
    }

    // Identifiers / keywords / capitalized types
    if (/[A-Za-z_$]/.test(ch)) {
      let j = i + 1;
      while (j < n && /[A-Za-z0-9_$]/.test(source[j])) j++;
      const word = source.slice(i, j);
      const lookup = lang.sql ? word.toUpperCase() : word;
      if (lang.kw.has(lookup)) {
        push("kw", word);
      } else if (/^[A-Z][A-Za-z0-9_]*$/.test(word) && word.length > 1) {
        push("type", word);
      } else {
        push("plain", word);
      }
      i = j;
      continue;
    }

    push("plain", ch);
    i++;
  }
  return tokens;
}
