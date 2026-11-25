import type { DiffPart } from "../../api";

export interface DiffLine {
  kind: "same" | "del" | "add";
  text: string;
}

// The table below is rows × columns; past this it is cheaper to show old, then new.
const MAX_CELLS = 250_000;

/** A line-by-line comparison by longest common subsequence. */
export function diffLines(before: string, after: string): DiffLine[] {
  const a = before === "" ? [] : before.split("\n");
  const b = after === "" ? [] : after.split("\n");
  if (a.length * b.length > MAX_CELLS) {
    return [...a.map((text): DiffLine => ({ kind: "del", text })), ...b.map((text): DiffLine => ({ kind: "add", text }))];
  }
  const width = b.length + 1;
  const table = new Uint32Array((a.length + 1) * width);
  for (let i = a.length - 1; i >= 0; i--) {
    for (let j = b.length - 1; j >= 0; j--) {
      table[i * width + j] = a[i] === b[j] ? table[(i + 1) * width + j + 1] + 1 : Math.max(table[(i + 1) * width + j], table[i * width + j + 1]);
    }
  }
  const lines: DiffLine[] = [];
  let i = 0;
  let j = 0;
  while (i < a.length && j < b.length) {
    if (a[i] === b[j]) {
      lines.push({ kind: "same", text: a[i] });
      i++;
      j++;
    } else if (table[(i + 1) * width + j] >= table[i * width + j + 1]) {
      lines.push({ kind: "del", text: a[i++] });
    } else {
      lines.push({ kind: "add", text: b[j++] });
    }
  }
  while (i < a.length) lines.push({ kind: "del", text: a[i++] });
  while (j < b.length) lines.push({ kind: "add", text: b[j++] });
  return lines;
}

const SIGN = { same: " ", del: "-", add: "+" };

export function DiffView({ parts }: { parts: DiffPart[] }) {
  return (
    <div className="diff">
      {parts.map((part, index) => (
        <div key={index}>
          <div className="diff-path">{part.path}</div>
          <pre className="diff-body">
            {diffLines(part.old, part.new).map((line, n) => (
              <div key={n} className={`diff-line ${line.kind}`}>
                {SIGN[line.kind]}
                {line.text}
              </div>
            ))}
          </pre>
        </div>
      ))}
    </div>
  );
}
