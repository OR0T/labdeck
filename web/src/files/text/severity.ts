// The same marks the server counts (server/src/api/files/text/severity.rs), to tint the
// lines on the screen. The counts and the jumps are the server's.

export type Severity = "error" | "warning" | null;

export function severityOf(line: string): Severity {
  const t = line.slice(0, 400);
  const lead = String.raw`(?:^|: )\s*(?:\[\d[^\]]*\]\s*|\d[\d\-:/.,TZ+]{7,}\s+(?:-\s+)?)*`;
  const zero = String.raw`(?!\s*[:=]?\s*0\s*(?:$|[,;.)](?!\d)))`;
  const test = (words: string, extra: string) =>
    new RegExp(`${lead}(?:\\*\\*(?:${words})|\\[(?:${words})\\]|(?:${words})(?=\\s*[:!](?![:=])| ?\\(|-\\[)${zero}${extra})`, "i").test(t);
  if (test("error|fatal", "") || new RegExp(`${lead}\\*E,`).test(t) || /(^|: )\s*[\w.]*[A-Z]\w*(Error|Exception):|^\s*make.*\*\*\* |Segmentation fault|fatal error:/.test(t)) return "error";
  if (test("warning|warn", "") || new RegExp(`${lead}\\*W,`).test(t) || /CRITICAL WARNING:|(^|: )\s*\w*Warning:/.test(t)) return "warning";
  return null;
}
