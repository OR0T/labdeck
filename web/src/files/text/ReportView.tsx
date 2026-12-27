// The result of an LVS or DRC run: whether it passed, then what failed. The report's own text is a
// button away, and each item leads to its line in it.

import { useEffect, useState, type ReactNode } from "react";
import { strings } from "../../strings";
import { ask, type Opened } from "./api";
import { LineViewer } from "./LineViewer";
import "./report.css";

const t = strings.previews;

interface Report {
  kind: "calibre-lvs" | "calibre-drc" | "calibre-db" | "netgen" | "klayout";
  verdict: "pass" | "fail" | "unknown";
  result: string | null;
  total: number | null;
  items: { title: string; detail: string; count: number | null; depth: number; at: number }[];
  cut: boolean;
  complete: boolean;
  notes: ("black_box" | "no_verdict" | "property" | "skipped")[];
}

export function ReportView({ path, opened, original }: { path: string; opened: Opened; original: ReactNode }) {
  const [report, setReport] = useState<Report | null>(null);
  const [error, setError] = useState("");
  /** The summary, the file as its own viewer shows it, or the file at a line. */
  const [view, setView] = useState<"summary" | "original" | { at: number }>("summary");

  useEffect(() => {
    const stop = new AbortController();
    ask<Report>("/api/files/report", path, {}, stop.signal)
      .then(setReport)
      .catch((e: Error) => !stop.signal.aborted && setError(e.message));
    return () => stop.abort();
  }, [path]);

  return (
    <>
      <div className="fileview-tools">
        <span className="meta">{report ? t.reportKind[report.kind] : ""}</span>
        <span className="spacer" />
        <button type="button" className="btn" onClick={() => setView(view === "summary" ? "original" : "summary")}>
          {view === "summary" ? t.original : t.summary}
        </button>
      </div>
      {view === "original" ? (
        original
      ) : view !== "summary" ? (
        <LineViewer key={view.at} path={path} opened={opened} start="start" at={view.at} />
      ) : error ? (
        <div className="notice bad" role="alert">
          {error}
        </div>
      ) : !report ? (
        <p className="empty-note">{t.checking}</p>
      ) : (
        <div className="rep-body" tabIndex={0} aria-label={t.summary}>
          <div className={`rep-verdict rep-${report.verdict}`} role="status">
            <strong>{t.verdict[report.verdict]}</strong>
            {report.result && <span>{report.result}</span>}
            {report.total !== null && <span className="num">{t.violations(report.total)}</span>}
          </div>
          {!report.complete && <p className="rep-note">{t.incomplete}</p>}
          {report.notes.map((note) => (
            <p key={note} className="rep-note">
              {t.reportNote[note]}
            </p>
          ))}
          {report.cut && <p className="rep-note">{t.itemsCut}</p>}
          <ul className="rep-items">
            {report.items.map((item, i) => (
              <li key={i} style={{ marginLeft: `${Math.min(item.depth, 8) * 16}px` }}>
                <button type="button" className="rep-item" onClick={() => setView({ at: item.at })}>
                  <span className="rep-title">{item.title}</span>
                  {item.count !== null && <span className="rep-count num">{item.count.toLocaleString()}</span>}
                  {item.detail && <span className="rep-detail">{item.detail}</span>}
                </button>
              </li>
            ))}
          </ul>
        </div>
      )}
    </>
  );
}
