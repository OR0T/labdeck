// A workbook: a tab for each sheet, and of the sheet only the cells on the screen.

import { useCallback, useEffect, useMemo, useRef, useState, type CSSProperties } from "react";
import { api, ApiError } from "../../api";
import { strings } from "../../strings";
import { fonts } from "./media";
import { columnName, formatCell } from "./numfmt";
import { axis, type Axis } from "./axis";
import type { BookModel, Border, CellStyle, SheetCell, SheetMeta } from "./types";

const t = strings.office;
const CHUNK = 200;
const HEAD_HEIGHT = 24;
const ROW_HEIGHT = 20;
const COL_WIDTH = 64;
/** Empty rows and columns after the last used, so the sheet does not end at its last value. */
const SPARE = 4;

type Rows = Map<number, SheetCell[]>;

/** Rows of one state of the file. */
interface Held {
  stamp: string;
  rows: Rows;
  /** A text was too long to be sent whole. */
  cut: boolean;
}

interface Answer {
  rows: [number, SheetCell[]][];
  /** Where to ask on, when not all the rows asked for fitted in the answer. */
  next: number | null;
  cut: boolean;
}

const nothing = (stamp: string): Held => ({ stamp, rows: new Map(), cut: false });

/** `changed` reads the sheets again after the file was saved, and says whether it could. */
function useRows(path: string, sheet: number, stamp: string, changed: () => Promise<boolean>) {
  const [held, setHeld] = useState(() => nothing(stamp));
  const [failed, setFailed] = useState(false);
  const asked = useRef({ stamp, chunks: new Set<number>() });
  /** The state of the file on the screen; an answer about another comes too late. */
  const shown = useRef<string | null>(null);
  useEffect(() => {
    shown.current = stamp;
    return () => {
      shown.current = null;
    };
  }, [stamp]);
  const want = useCallback(
    (from: number, to: number) => {
      if (asked.current.stamp !== stamp) asked.current = { stamp, chunks: new Set() };
      const { chunks } = asked.current;
      const ask = async (chunk: number) => {
        const end = (chunk + 1) * CHUNK;
        try {
          for (let next: number | null = chunk * CHUNK; next !== null && next < end; ) {
            const address = `/api/files/office/rows?path=${encodeURIComponent(path)}&sheet=${sheet}&from=${next}&count=${end - next}&v=${stamp}`;
            const answer: Answer = await api.get<Answer>(address);
            if (shown.current !== stamp) return;
            setHeld((before) => {
              const { rows, cut } = before.stamp === stamp ? before : nothing(stamp);
              return { stamp, rows: new Map([...rows, ...answer.rows]), cut: cut || answer.cut };
            });
            next = answer.next;
          }
          setFailed(false);
        } catch (error) {
          chunks.delete(chunk);
          if (shown.current !== stamp) return;
          if (error instanceof ApiError && error.code === "changed" && (await changed())) return;
          setFailed(true);
        }
      };
      for (let chunk = Math.floor(from / CHUNK); chunk <= Math.floor(to / CHUNK); chunk++) {
        if (chunks.has(chunk)) continue;
        chunks.add(chunk);
        void ask(chunk);
      }
    },
    [path, sheet, stamp, changed],
  );
  const { rows, cut } = useMemo(() => (held.stamp === stamp ? held : nothing(stamp)), [held, stamp]);
  return { rows, cut, want, failed };
}

interface Picked {
  row: number;
  col: number;
  cell?: SheetCell;
}

function cellStyle(style: CellStyle | undefined, kind: SheetCell[2]): CSSProperties {
  const out: CSSProperties = {};
  const fallback = kind === "n" ? "right" : kind === "b" || kind === "e" ? "center" : "left";
  const align = style?.align === "center" || style?.align === "centerContinuous" ? "center" : style?.align === "right" ? "right" : style?.align === "left" ? "left" : fallback;
  out.justifyContent = align === "right" ? "flex-end" : align === "center" ? "center" : "flex-start";
  out.textAlign = align;
  out.alignItems = style?.valign === "top" ? "flex-start" : style?.valign === "center" ? "center" : "flex-end";
  if (!style) return out;
  if (style.wrap) out.whiteSpace = "pre-wrap";
  if (style.indent) out.paddingInlineStart = 4 + style.indent * 9;
  if (style.b) out.fontWeight = 700;
  if (style.i) out.fontStyle = "italic";
  const lines = [style.u && "underline", style.s && "line-through"].filter(Boolean);
  if (lines.length) out.textDecoration = lines.join(" ");
  if (style.size) out.fontSize = (style.size * 4) / 3;
  if (style.color) out.color = style.color;
  if (style.bg) out.backgroundColor = style.bg;
  if (style.font) out.fontFamily = fonts(style.font);
  const line = (b: Border) => `${b[0]}px ${b[2]} ${b[1] ?? "#000"}`;
  if (style.left) out.borderLeft = line(style.left);
  if (style.right) out.borderRight = line(style.right);
  if (style.top) out.borderTop = line(style.top);
  if (style.bottom) out.borderBottom = line(style.bottom);
  return out;
}

function Grid({ path, book, sheet, meta, changed }: { path: string; book: BookModel; sheet: number; meta: SheetMeta; changed: () => Promise<boolean> }) {
  const { rows, cut, want, failed } = useRows(path, sheet, book.stamp, changed);
  const [view, setView] = useState({ top: 0, left: 0, width: 1024, height: 768 });
  const [picked, setPicked] = useState<Picked | null>(null);
  const box = useRef<HTMLDivElement>(null);

  const frozenRows = meta.frozen?.[0] ?? 0;
  const frozenCols = meta.frozen?.[1] ?? 0;
  const rowCount = (meta.rows ?? 0) + SPARE;
  const colCount = Math.max((meta.cols ?? 0) + SPARE, 12);
  const down: Axis = useMemo(() => axis(rowCount, meta.rowHeight ?? ROW_HEIGHT, (meta.heights ?? []).map(([row, px]) => [row, row, px])), [meta, rowCount]);
  const across: Axis = useMemo(() => axis(colCount, meta.colWidth ?? COL_WIDTH, meta.widths ?? []), [meta, colCount]);
  const headWidth = Math.max(36, String(rowCount).length * 8 + 16);

  const measure = useCallback(() => {
    const el = box.current;
    if (el) setView({ top: el.scrollTop, left: el.scrollLeft, width: el.clientWidth || 1024, height: el.clientHeight || 768 });
  }, []);
  useEffect(() => {
    measure();
    if (!box.current || typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(measure);
    observer.observe(box.current);
    return () => observer.disconnect();
  }, [measure]);

  // The part of the sheet on the screen, past what is frozen, and a little around it.
  const firstRow = Math.max(frozenRows, down.at(down.start(frozenRows) + view.top) - 8);
  const lastRow = Math.min(rowCount - 1, down.at(view.top + view.height) + 8);
  const firstCol = Math.max(frozenCols, across.at(across.start(frozenCols) + view.left) - 3);
  const lastCol = Math.min(colCount - 1, across.at(view.left + view.width) + 3);

  useEffect(() => {
    if (frozenRows) want(0, frozenRows - 1);
    want(firstRow, lastRow);
  }, [want, firstRow, lastRow, frozenRows]);

  const merges = meta.merges ?? [];
  const drawings = meta.drawings ?? [];
  const styles = book.styles;

  /** The cells of a block of rows and columns, placed from `originX`, `originY`. */
  function cells(fromRow: number, toRow: number, fromCol: number, toCol: number, originX: number, originY: number) {
    if (toRow < fromRow || toCol < fromCol) return null;
    const covered = new Set<string>();
    const big = merges.filter(([r1, c1, r2, c2]) => r1 <= toRow && r2 >= fromRow && c1 <= toCol && c2 >= fromCol);
    for (const [r1, c1, r2, c2] of big) {
      for (let r = Math.max(r1, fromRow); r <= Math.min(r2, toRow); r++) {
        for (let c = Math.max(c1, fromCol); c <= Math.min(c2, toCol); c++) covered.add(`${r}:${c}`);
      }
    }
    // A merge that crosses a frozen edge is drawn on both sides of it, and read out once.
    const owns = (row: number, col: number) => row < frozenRows === toRow < frozenRows && col < frozenCols === toCol < frozenCols;
    const one = (row: number, col: number, cell: SheetCell | undefined, width: number, height: number, key: string, merged: boolean) => {
      if (width <= 0 || height <= 0) return null;
      const style = cell ? styles[cell[1]] : undefined;
      const kind = cell?.[2] ?? "z";
      let text = "";
      let color: string | undefined;
      if (cell && cell[3] !== null) {
        if (kind === "e" || kind === "f") text = String(cell[3]);
        else ({ text, color } = formatCell(cell[3], style?.fmt, book.date1904));
      }
      const css = cellStyle(style, kind);
      if (color) css.color = color;
      const selected = picked?.row === row && picked.col === col;
      return (
        <div
          key={key}
          role="gridcell"
          aria-hidden={owns(row, col) ? undefined : true}
          aria-rowindex={row + 1}
          aria-colindex={col + 1}
          aria-selected={selected}
          className={`workbook-cell${merged ? " merged" : ""}${css.whiteSpace ? "" : " one-line"}`}
          style={{ ...css, left: across.start(col) - originX, top: down.start(row) - originY, width, height }}
          onClick={() => setPicked({ row, col, cell })}
        >
          <span>{text}</span>
        </div>
      );
    };
    const out = [];
    for (let row = fromRow; row <= toRow; row++) {
      const height = down.size(row);
      if (!height) continue;
      const held = new Map((rows.get(row) ?? []).map((c) => [c[0], c]));
      for (let col = fromCol; col <= toCol; col++) {
        if (covered.has(`${row}:${col}`)) continue;
        const cell = held.get(col);
        let width = across.size(col);
        if (!cell && meta.noGrid) continue;
        // Words run on into the empty cells beside them, as they do in Excel.
        const style = cell ? styles[cell[1]] : undefined;
        if (cell && cell[2] === "s" && !style?.wrap && (!style?.align || style.align === "left" || style.align === "general")) {
          const need = String(cell[3]).length * 8;
          for (let next = col + 1; next < colCount && width < need; next++) {
            const other = held.get(next);
            if ((other && other[2] !== "z") || covered.has(`${row}:${next}`)) break;
            width += across.size(next);
          }
        }
        out.push(one(row, col, cell, width, height, `${row}:${col}`, width > across.size(col)));
      }
    }
    for (const [r1, c1, r2, c2] of big) {
      const cell = rows.get(r1)?.find((c) => c[0] === c1);
      out.push(one(r1, c1, cell, across.start(c2 + 1) - across.start(c1), down.start(r2 + 1) - down.start(r1), `m${r1}:${c1}`, true));
    }
    for (const [row, col, kind] of drawings) {
      if (row < fromRow || row > toRow || col < fromCol || col > toCol) continue;
      out.push(
        <div key={`d${row}:${col}`} className="workbook-drawing" style={{ left: across.start(col) - originX, top: down.start(row) - originY }}>
          {t.notDrawn(t.marks[kind] ?? t.marks.object)}
        </div>,
      );
    }
    return out;
  }

  const fixedWidth = across.start(frozenCols);
  const fixedHeight = down.start(frozenRows);
  const colHeads = (from: number, to: number, origin: number) =>
    Array.from({ length: Math.max(0, to - from + 1) }, (_, i) => from + i).map((col) =>
      across.size(col) ? (
        <div key={col} className="workbook-head" role="columnheader" style={{ left: across.start(col) - origin, top: 0, width: across.size(col), height: HEAD_HEIGHT }}>
          {columnName(col)}
        </div>
      ) : null,
    );
  const rowHeads = (from: number, to: number, origin: number) =>
    Array.from({ length: Math.max(0, to - from + 1) }, (_, i) => from + i).map((row) =>
      down.size(row) ? (
        <div key={row} className="workbook-head" role="rowheader" style={{ left: 0, top: down.start(row) - origin, width: headWidth, height: down.size(row) }}>
          {row + 1}
        </div>
      ) : null,
    );

  const corner = { width: headWidth + fixedWidth, height: HEAD_HEIGHT + fixedHeight };
  const full = { width: headWidth + across.total, height: HEAD_HEIGHT + down.total };
  // What is frozen is cut at the frozen edge.
  const clip = (height: number): CSSProperties => ({ left: headWidth, top: HEAD_HEIGHT, width: fixedWidth, height, overflow: "hidden" });
  const raw = picked?.cell?.[3];

  return (
    <>
      <div className="workbook-bar">
        {picked ? (
          <>
            <strong className="num">{`${columnName(picked.col)}${picked.row + 1}`}</strong>
            <output aria-label={t.cell}>{raw === null || raw === undefined ? "" : String(raw)}</output>
          </>
        ) : (
          <span className="workbook-hint">{t.noCells}</span>
        )}
      </div>
      {failed && (
        <div className="notice bad" role="alert">
          {strings.files.cannotRead}
        </div>
      )}
      {cut && <p className="workbook-note">{t.truncated}</p>}
      <div ref={box} className={`workbook-scroll${meta.noGrid ? " no-grid" : ""}`} onScroll={measure} tabIndex={0} role="grid" aria-label={t.sheet(meta.name)} aria-rowcount={rowCount} aria-colcount={colCount}>
        <div className="workbook-content" style={full}>
          <div className="workbook-corner" style={corner}>
            <div className="workbook-head" style={{ left: 0, top: 0, width: headWidth, height: HEAD_HEIGHT }} />
            <div className="workbook-layer" style={{ left: headWidth, top: 0 }}>
              {colHeads(0, frozenCols - 1, 0)}
            </div>
            <div className="workbook-layer" style={{ left: 0, top: HEAD_HEIGHT }}>
              {rowHeads(0, frozenRows - 1, 0)}
            </div>
            <div className="workbook-layer" style={clip(fixedHeight)}>
              {cells(0, frozenRows - 1, 0, frozenCols - 1, 0, 0)}
            </div>
          </div>
          {/* Frozen rows stay at the top and frozen columns at the left while the rest scrolls. */}
          <div className="workbook-top" style={{ width: full.width, height: corner.height, marginTop: -corner.height }}>
            <div className="workbook-layer" style={{ left: headWidth, top: 0 }}>
              {colHeads(firstCol, lastCol, 0)}
            </div>
            <div className="workbook-layer" style={{ left: headWidth, top: HEAD_HEIGHT }}>
              {cells(0, frozenRows - 1, firstCol, lastCol, 0, 0)}
            </div>
          </div>
          <div className="workbook-left" style={{ width: corner.width, height: full.height, marginTop: -corner.height }}>
            <div className="workbook-layer" style={{ left: 0, top: HEAD_HEIGHT }}>
              {rowHeads(firstRow, lastRow, 0)}
            </div>
            <div className="workbook-layer" style={clip(down.total)}>
              {cells(firstRow, lastRow, 0, frozenCols - 1, 0, 0)}
            </div>
          </div>
          <div className="workbook-layer" style={{ left: headWidth, top: HEAD_HEIGHT }}>
            {cells(firstRow, lastRow, firstCol, lastCol, 0, 0)}
          </div>
        </div>
      </div>
    </>
  );
}

export default function SheetView({ path, book: opened }: { path: string; book: BookModel }) {
  // A workbook saved while it is open is read again, its sheets and styles with its rows.
  const [book, setBook] = useState(opened);
  const reading = useRef<Promise<boolean> | null>(null);
  const changed = useCallback(() => {
    reading.current ??= api
      .get<BookModel>(`/api/files/office?path=${encodeURIComponent(path)}`)
      .then((now) => {
        setBook(now);
        return true;
      })
      .catch(() => false)
      .finally(() => (reading.current = null));
    return reading.current;
  }, [path]);
  const firstShown = Math.max(0, book.sheets.findIndex((s) => !s.hidden));
  const [chosen, setAt] = useState(firstShown);
  const at = Math.min(chosen, book.sheets.length - 1);
  const meta = book.sheets[at];
  return (
    <div className="workbook">
      {meta.mark ? <p className="empty-note">{t.chartSheet}</p> : <Grid key={`${path}:${at}`} path={path} book={book} sheet={at} meta={meta} changed={changed} />}
      {book !== opened && book.truncated && <p className="workbook-note">{t.truncated}</p>}
      {meta.conditional && <p className="workbook-note">{t.conditional}</p>}
      <div className="workbook-tabs" role="tablist" aria-label={t.sheets}>
        {book.sheets.map((s, i) => (
          <button
            key={i}
            type="button"
            role="tab"
            aria-selected={i === at}
            tabIndex={i === at ? 0 : -1}
            onClick={() => setAt(i)}
            onKeyDown={(e) => {
              const step = e.key === "ArrowRight" ? 1 : e.key === "ArrowLeft" ? -1 : 0;
              if (!step) return;
              e.preventDefault();
              const next = (i + step + book.sheets.length) % book.sheets.length;
              setAt(next);
              (e.currentTarget.parentElement?.children[next] as HTMLElement | undefined)?.focus();
            }}
          >
            {s.name}
            {s.hidden ? ` (${t.hiddenSheet})` : ""}
          </button>
        ))}
      </div>
    </div>
  );
}
