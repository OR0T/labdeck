// Columns of numbers: as a table, as a plot, or as the lines they are.

import { useCallback, useEffect, useState, type ReactNode } from "react";
import { strings } from "../../strings";
import { ask, type Line, type Opened, type Page, type TableShape } from "./api";
import { LineViewer } from "./LineViewer";
import { Plot } from "./Plot";
import { cells, isComment, widths } from "./table";

const t = strings.textFile;

export function TableFile({ path, opened, shape, onEdit }: { path: string; opened: Opened; shape: TableShape; onEdit?: () => void }) {
  const [view, setView] = useState<"table" | "plot" | "source">("table");
  const [wide, setWide] = useState<number[] | null>(null);

  useEffect(() => {
    const stop = new AbortController();
    ask<Page>("lines", path, { at: shape.start, max: 200 }, stop.signal)
      .then((page) => setWide(widths(shape.columns, page.lines.map((l) => l.t), shape.delim)))
      .catch(() => !stop.signal.aborted && setWide(widths(shape.columns, [], shape.delim)));
    return () => stop.abort();
  }, [path, shape]);

  const row = useCallback(
    (line: Line): ReactNode => {
      if (line.o < shape.start || isComment(line.t)) return <span className="tok-cmt">{line.t}</span>;
      return cells(line.t, shape.delim).map((cell, i) => (
        <span key={i} className="tx-cell" style={{ width: `${(wide?.[i] ?? 12) + 2}ch` }} title={cell.length > 24 ? cell : undefined}>
          {cell}
        </span>
      ));
    },
    [shape, wide],
  );

  const tabs = (
    <div className="tb-segmented" role="group" aria-label={t.views}>
      {(["table", "plot", "source"] as const).map((which) => (
        <button key={which} type="button" className="tb-seg tx-tab" aria-pressed={view === which} onClick={() => setView(which)}>
          {t[which]}
        </button>
      ))}
    </div>
  );

  if (view === "plot") return <Plot path={path} size={opened.size} shape={shape} extra={tabs} />;
  if (view === "source") return <LineViewer key="source" path={path} opened={opened} start="start" extra={tabs} onEdit={onEdit} />;
  if (!wide) return <p className="empty-note">{strings.loading}</p>;
  const header = (
    <div className="tx-head" style={{ paddingLeft: "calc(var(--gutter) + max(8px, env(safe-area-inset-left, 0px)) + 10px)" }}>
      {shape.columns.map((name, i) => (
        <span key={i} className="tx-cell" style={{ width: `${wide[i] + 2}ch` }} title={name}>
          {name}
        </span>
      ))}
    </div>
  );
  return <LineViewer key="table" path={path} opened={opened} start="start" render={row} header={header} extra={tabs} onEdit={onEdit} />;
}
