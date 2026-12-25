// Only the lines on the screen are drawn. The line at the top stays where it is while lines
// come and go above it, and a wrapped line is as tall as it turns out to be.

import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type CSSProperties, type KeyboardEvent, type ReactNode } from "react";
import type { Line } from "./api";

export const ROW = 20;
const OVER = 30;

export interface Target {
  o: number;
  /** Changes when the same line is asked for again. */
  tick: number;
}

export interface LinesProps {
  lines: Line[];
  wrap: boolean;
  /** Stay at the newest line while the view is there. */
  stick: boolean;
  target: Target | null;
  render: (line: Line) => ReactNode;
  rowClass?: (line: Line) => string;
  header?: ReactNode;
  /** The view came close to an end of what is held. */
  onNeed: (side: "before" | "after") => void;
  onView: (top: Line, atBottom: boolean) => void;
  onPick?: (line: Line) => void;
}

/** The index of the line at `y`: the last whose top is not below it. */
function at(tops: number[], y: number): number {
  let low = 0;
  let high = tops.length - 1;
  while (low < high) {
    const middle = (low + high + 1) >> 1;
    if (tops[middle] <= y) low = middle;
    else high = middle - 1;
  }
  return low;
}

export function Lines({ lines, wrap, stick, target, render, rowClass, header, onNeed, onView, onPick }: LinesProps) {
  const scroller = useRef<HTMLDivElement>(null);
  const inner = useRef<HTMLDivElement>(null);
  const probe = useRef<HTMLSpanElement>(null);
  const heights = useRef(new Map<number, number>());
  const anchor = useRef<{ o: number; delta: number } | null>(null);
  const bottom = useRef(true);
  const done = useRef<number | null>(null);
  /** Not laid out, as in a window put away or on another desktop: nothing is read off the scroller then. */
  const away = useRef(false);
  const [returns, setReturns] = useState(0);
  const [view, setView] = useState({ top: 0, height: 800, width: 800 });
  const [measured, setMeasured] = useState(0);
  const [char, setChar] = useState(7.5);

  const digits = String(lines[lines.length - 1]?.n ?? "").length || 4;
  const longest = useMemo(() => lines.reduce((most, l) => Math.max(most, l.t.length), 0), [lines]);
  const columns = Math.max(8, Math.floor(view.width / char) - digits - 3);

  const tops = useMemo(() => {
    const out = new Array<number>(lines.length + 1);
    out[0] = 0;
    for (let i = 0; i < lines.length; i++) {
      const line = lines[i];
      const guess = wrap ? ROW * Math.max(1, Math.ceil(line.t.length / columns)) : ROW;
      out[i + 1] = out[i] + (wrap ? (heights.current.get(line.o) ?? guess) : ROW);
    }
    return out;
  }, [lines, wrap, columns, measured]);

  useEffect(() => {
    heights.current.clear();
    setMeasured((n) => n + 1);
  }, [wrap, view.width]);

  useEffect(() => {
    const el = scroller.current;
    if (!el) return;
    const size = () => {
      if (!el.clientHeight) {
        away.current = true;
        return;
      }
      // The browser forgot how far it was scrolled: the place held is taken up again.
      if (away.current) setReturns((n) => n + 1);
      away.current = false;
      setView((v) => ({ ...v, height: el.clientHeight || 800, width: el.clientWidth || 800 }));
      const wide = probe.current?.getBoundingClientRect().width;
      if (wide) setChar(wide / 40);
    };
    size();
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(size);
    observer.observe(el);
    return () => observer.disconnect();
  }, []);

  const indexOf = useCallback(
    (o: number) => {
      let low = 0;
      let high = lines.length - 1;
      while (low < high) {
        const middle = (low + high) >> 1;
        if (lines[middle].o < o) low = middle + 1;
        else high = middle;
      }
      return low;
    },
    [lines],
  );

  const report = useCallback(() => {
    const el = scroller.current;
    if (!el || !el.clientHeight || !lines.length) return;
    const above = inner.current?.offsetTop ?? 0;
    const y = el.scrollTop - above;
    const i = Math.min(at(tops, y), lines.length - 1);
    anchor.current = { o: lines[i].o, delta: y - tops[i] };
    bottom.current = el.scrollHeight - el.scrollTop - el.clientHeight < 8;
    onView(lines[i], bottom.current);
    if (el.scrollTop < 2 * el.clientHeight) onNeed("before");
    if (el.scrollHeight - el.scrollTop - 3 * el.clientHeight < 0) onNeed("after");
  }, [lines, tops, onNeed, onView]);

  useLayoutEffect(() => {
    const el = scroller.current;
    if (!el || !el.clientHeight || !lines.length) return;
    if (wrap) {
      let changed = false;
      for (const row of inner.current?.querySelectorAll<HTMLElement>("[data-o]") ?? []) {
        const o = Number(row.dataset.o);
        const height = row.offsetHeight;
        if (height && heights.current.get(o) !== height) {
          heights.current.set(o, height);
          changed = true;
        }
      }
      if (changed) setMeasured((n) => n + 1);
    }
    const above = inner.current?.offsetTop ?? 0;
    let to: number | null = null;
    if (target && done.current !== target.tick && lines.some((l) => l.o === target.o)) {
      done.current = target.tick;
      to = above + tops[indexOf(target.o)] - el.clientHeight / 3;
      bottom.current = false;
    } else if (stick && bottom.current) {
      to = el.scrollHeight;
    } else if (anchor.current) {
      const i = indexOf(anchor.current.o);
      if (lines[i]?.o === anchor.current.o) to = above + tops[i] + anchor.current.delta;
    }
    if (to !== null && Math.abs(el.scrollTop - to) > 1) el.scrollTop = to;
    if (Math.abs(el.scrollTop - view.top) > ROW * (OVER / 2)) setView((v) => ({ ...v, top: el.scrollTop }));
    report();
  }, [lines, tops, wrap, stick, target, indexOf, returns]);

  const first = lines.length ? Math.max(0, at(tops, view.top) - OVER) : 0;
  const last = lines.length ? Math.min(lines.length, at(tops, view.top + view.height) + OVER) : 0;

  return (
    <div
      ref={scroller}
      className={`tx-lines num${wrap ? " wrap" : ""}`}
      data-testid="file-text"
      tabIndex={0}
      onScroll={(e) => {
        const top = e.currentTarget.scrollTop;
        if (Math.abs(top - view.top) > (ROW * OVER) / 2) setView((v) => ({ ...v, top }));
        report();
      }}
    >
      <span ref={probe} className="tx-probe" aria-hidden="true">
        0000000000000000000000000000000000000000
      </span>
      <div
        className="tx-sheet"
        style={{ "--gutter": `${digits}ch`, ...(wrap ? {} : { minWidth: `${Math.min(longest, 4200) + digits + 6}ch` }) } as CSSProperties}
      >
        {header}
        <div ref={inner} style={{ paddingTop: tops[first] ?? 0, paddingBottom: (tops[lines.length] ?? 0) - (tops[last] ?? 0) }}>
          {lines.slice(first, last).map((line) => (
            <div
              key={line.o}
              data-o={line.o}
              className={`tx-row ${rowClass?.(line) ?? ""}`}
              onClick={onPick && (() => onPick(line))}
              {...(onPick && {
                tabIndex: 0,
                role: "button",
                onKeyDown: (e: KeyboardEvent) => {
                  if (e.key !== "Enter" && e.key !== " ") return;
                  e.preventDefault();
                  onPick(line);
                },
              })}
            >
              <span className="tx-no" style={{ width: `${digits}ch` }} data-n={line.n ?? ""} />
              <span className="tx-text">
                {render(line)}
                {line.more ? <span className="tx-more"> … +{line.more.toLocaleString()} B</span> : null}
                {"\n"}
              </span>
            </div>
          ))}
        </div>
      </div>
    </div>
  );
}
