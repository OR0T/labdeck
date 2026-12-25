// JSON as a folding tree, and JSON Lines as a list of records, each of which opens as one.

import { useVirtualizer } from "@tanstack/react-virtual";
import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { strings } from "../../strings";
import { ask, rawText, type Line, type Opened, type Page } from "./api";
import { idOf, reveal, rows, search, STEP, type Path, type Row } from "./json";
import { LineViewer } from "./LineViewer";

const t = strings.textFile;
const TEXT_CUT = 400;

function shownValue(row: Row): ReactNode {
  if (row.count !== null) {
    const [a, b] = Array.isArray(row.value) ? ["[", "]"] : ["{", "}"];
    return <span className="meta">{`${a}${row.open ? "" : ` ${t.items(row.count)} ${b}`}`}</span>;
  }
  const value = row.value;
  if (typeof value === "string") {
    const cut = value.length > TEXT_CUT ? `${value.slice(0, TEXT_CUT)}…` : value;
    return <span className="tok-str">{JSON.stringify(cut)}</span>;
  }
  return <span className={typeof value === "number" ? "tok-num" : "tok-kw"}>{String(value)}</span>;
}

export function JsonTree({ value, extra }: { value: unknown; extra?: ReactNode }) {
  const [open, setOpen] = useState<Set<string>>(() => new Set([idOf([])]));
  const [shown, setShown] = useState<Map<string, number>>(() => new Map());
  const [query, setQuery] = useState("");
  const [found, setFound] = useState<{ paths: Path[]; at: number; q: string } | null>(null);
  const box = useRef<HTMLDivElement>(null);
  const list = useMemo(() => rows(value, open, shown), [value, open, shown]);
  const virtual = useVirtualizer({ count: list.length, getScrollElement: () => box.current, estimateSize: () => (window.matchMedia?.("(pointer: coarse)").matches ? 44 : 28), overscan: 20 });
  const current = found && found.paths.length ? idOf(found.paths[found.at]) : "";

  useEffect(() => {
    setOpen(new Set([idOf([])]));
    setShown(new Map());
    setFound(null);
  }, [value]);

  function find(step: number) {
    if (!query) return;
    const paths = found?.q === query ? found.paths : search(value, query);
    const at = found?.q === query && paths.length ? (found.at + step + paths.length) % paths.length : 0;
    setFound({ paths, at, q: query });
    if (!paths.length) return;
    const nextOpen = new Set(open);
    const nextShown = new Map(shown);
    reveal(value, paths[at], nextOpen, nextShown);
    setOpen(nextOpen);
    setShown(nextShown);
  }

  useEffect(() => {
    const at = list.findIndex((row) => row.id === current);
    if (at >= 0) virtual.scrollToIndex(at, { align: "center" });
  }, [current]);

  const toggle = useCallback(
    (row: Row) => {
      if (row.more) {
        const parent = idOf(row.path);
        setShown(new Map(shown).set(parent, (shown.get(parent) ?? STEP) + STEP));
      } else if (row.count) {
        const next = new Set(open);
        if (!next.delete(row.id)) next.add(row.id);
        setOpen(next);
      }
    },
    [open, shown],
  );

  return (
    <div className="tx">
      <div className="fileview-tools tx-tools tx-findbar">
        {extra}
        <input
          className="tx-input tx-find"
          type="search"
          value={query}
          placeholder={t.findPlaceholder}
          aria-label={t.find}
          autoCapitalize="off"
          autoCorrect="off"
          spellCheck={false}
          onChange={(e) => setQuery(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter" && !e.nativeEvent.isComposing) find(e.shiftKey ? -1 : 1);
          }}
        />
        <button type="button" className="btn" aria-label={t.previous} title={t.previous} disabled={!query} onClick={() => find(-1)}>
          ↑
        </button>
        <button type="button" className="btn" aria-label={t.next} title={t.next} disabled={!query} onClick={() => find(1)}>
          ↓
        </button>
        {found && (
          <span className="meta num" role="status">
            {found.paths.length ? `${found.at + 1} / ${found.paths.length}` : t.notFound}
          </span>
        )}
      </div>
      <div ref={box} className="tx-tree num" role="tree" tabIndex={0}>
        <div style={{ height: virtual.getTotalSize(), position: "relative" }}>
          {virtual.getVirtualItems().map((item) => {
            const row = list[item.index];
            return (
              <div
                key={row.id}
                role="treeitem"
                aria-expanded={row.count ? row.open : undefined}
                aria-level={row.depth + 1}
                className={`tx-node${row.id === current ? " tx-hit" : ""}`}
                style={{ transform: `translateY(${item.start}px)`, paddingLeft: `${Math.min(row.depth, 40) * 14 + 10}px` }}
              >
                <button type="button" disabled={!row.count && !row.more} onClick={() => toggle(row)}>
                  <span className="tx-twist" aria-hidden="true">
                    {row.count ? (row.open ? "▾" : "▸") : ""}
                  </span>
                  {row.more ? (
                    t.more(Math.min(row.more, STEP))
                  ) : (
                    <>
                      {row.key !== null && <span className="tx-key">{typeof row.key === "number" ? row.key : row.key.slice(0, TEXT_CUT)}: </span>}
                      {shownValue(row)}
                    </>
                  )}
                </button>
              </div>
            );
          })}
        </div>
      </div>
    </div>
  );
}

export function JsonFile({ path, opened, onEdit }: { path: string; opened: Opened; onEdit?: () => void }) {
  const [state, setState] = useState<{ value: unknown } | { broken: boolean; message: string } | null>(null);
  const [source, setSource] = useState(false);

  useEffect(() => {
    if (source) return;
    const stop = new AbortController();
    rawText(path, stop.signal)
      .then((text) => {
        try {
          setState({ value: JSON.parse(text) });
        } catch {
          // Also a RangeError from nesting deeper than the browser takes.
          setState({ broken: true, message: t.jsonBroken });
        }
      })
      .catch((e: Error) => !stop.signal.aborted && setState({ broken: false, message: e.message }));
    return () => stop.abort();
  }, [path, source]);

  const tabs = (
    <div className="tb-segmented" role="group" aria-label={t.views}>
      <button type="button" className="tb-seg tx-tab" aria-pressed={!source} onClick={() => setSource(false)}>
        {t.tree}
      </button>
      <button type="button" className="tb-seg tx-tab" aria-pressed={source} onClick={() => setSource(true)}>
        {t.source}
      </button>
    </div>
  );
  if (source) return <LineViewer path={path} opened={opened} start="start" extra={tabs} onEdit={onEdit} />;
  if (!state) return <p className="empty-note">{strings.loading}</p>;
  if ("value" in state) return <JsonTree value={state.value} extra={tabs} />;
  return (
    <>
      <div className="notice">{state.message}</div>
      <LineViewer path={path} opened={opened} start="start" onEdit={onEdit} />
    </>
  );
}

export function Records({ path, opened, onEdit }: { path: string; opened: Opened; onEdit?: () => void }) {
  const [record, setRecord] = useState<{ n?: number; value?: unknown; message?: string } | null>(null);

  /** The pick or closing last asked for: an answer for an earlier one is dropped. */
  const latest = useRef(0);

  async function pick(line: Line) {
    const mine = ++latest.current;
    try {
      const page = await ask<Page>("lines", path, { at: line.o, whole: true });
      const whole = page.lines[0];
      if (mine !== latest.current || !whole) return;
      if (whole.more) return setRecord({ n: line.n, message: t.recordTooBig });
      try {
        setRecord({ n: line.n, value: JSON.parse(whole.t) });
      } catch {
        setRecord({ n: line.n, message: t.jsonBroken });
      }
    } catch (e) {
      if (mine === latest.current) setRecord({ n: line.n, message: (e as Error).message });
    }
  }

  return (
    <div className="tx-records">
      <LineViewer path={path} opened={opened} start="start" onPick={(line) => void pick(line)} onEdit={onEdit} />
      {record && (
        <section className="tx-record" aria-label={t.record(record.n)}>
          <div className="tx-record-head">
            <strong>{t.record(record.n)}</strong>
            <button type="button" className="btn" aria-label={t.close} onClick={() => (latest.current++, setRecord(null))}>
              ×
            </button>
          </div>
          {record.message ? (
            <p className="notice">{record.message}</p>
          ) : (
            <JsonTree value={record.value} />
          )}
        </section>
      )}
    </div>
  );
}
