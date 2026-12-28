// A line plot of chosen columns on a canvas. The server reads the whole file and keeps the
// low and high of a thousand parts of it, so a spike stays and the page draws little.

import { useEffect, useRef, useState, type ReactNode } from "react";
import { strings } from "../../strings";
import { ask, type SeriesPage, type TableShape } from "./api";
import { axisOf, merge, place, points, tickLabel, ticks, type Buckets } from "./plot";

const t = strings.textFile;
const MOST_Y = 8;

export function Plot({ path, size, shape, extra }: { path: string; size: number; shape: TableShape; extra: ReactNode }) {
  const numeric = shape.columns.map((_, i) => i).filter((i) => shape.numeric[i]);
  const [x, setX] = useState(numeric.length > 1 ? numeric[0] : -1);
  const [ys, setYs] = useState<number[]>(numeric.length > 1 ? [numeric[1]] : numeric.slice(0, 1));
  const [logX, setLogX] = useState(false);
  const [logY, setLogY] = useState(false);
  const [data, setData] = useState<{ buckets: Buckets; rows: number; done: boolean; at: number }>({ buckets: new Map(), rows: 0, done: false, at: 0 });
  const [error, setError] = useState("");
  const canvas = useRef<HTMLCanvasElement>(null);
  const [drawn, setDrawn] = useState(0);

  useEffect(() => {
    const stop = new AbortController();
    const buckets: Buckets = new Map();
    setData({ buckets, rows: 0, done: false, at: 0 });
    setError("");
    if (!ys.length) return;
    (async () => {
      let from = shape.start;
      let row = 0;
      for (;;) {
        const page = await ask<SeriesPage>(
          "series",
          path,
          { from, row, delim: shape.delim, x: x < 0 ? undefined : x, y: ys.join(","), logx: logX },
          stop.signal,
        );
        merge(buckets, page);
        [from, row] = [page.next, page.rows];
        setData({ buckets, rows: row, done: page.done, at: from });
        if (page.done) break;
      }
    })().catch((e: Error) => !stop.signal.aborted && setError(e.message));
    return () => stop.abort();
  }, [path, shape, x, ys, logX]);

  // Drawn again when the box or the theme changes.
  useEffect(() => {
    const again = () => setDrawn((n) => n + 1);
    const theme = new MutationObserver(again);
    theme.observe(document.documentElement, { attributes: true });
    const size = typeof ResizeObserver === "undefined" ? null : new ResizeObserver(again);
    if (canvas.current) size?.observe(canvas.current);
    return () => {
      theme.disconnect();
      size?.disconnect();
    };
  }, []);

  useEffect(() => {
    const el = canvas.current;
    const g = el?.getContext("2d");
    if (!el || !g) return;
    const ratio = window.devicePixelRatio || 1;
    const width = el.clientWidth;
    const height = el.clientHeight;
    el.width = Math.round(width * ratio);
    el.height = Math.round(height * ratio);
    g.setTransform(ratio, 0, 0, ratio, 0, 0);
    g.clearRect(0, 0, width, height);
    const style = getComputedStyle(el);
    const colour = (name: string) => style.getPropertyValue(name).trim();
    const series = ys.map((_, i) => points(data.buckets, i, logY));
    if (!series.some((s) => s.length)) return;
    const xs = axisOf(series.flatMap((s) => s.map((p) => p[0])), logX);
    const yy = axisOf(series.flatMap((s) => s.map((p) => p[1])), logY);
    const left = 70;
    const right = 14;
    const top = 10;
    const bottom = 30;
    const px = (v: number) => left + place(xs, v) * (width - left - right);
    const py = (v: number) => height - bottom - place(yy, v) * (height - top - bottom);
    g.font = `12px ${colour("--font-num") || "monospace"}`;
    g.strokeStyle = colour("--line");
    g.fillStyle = colour("--muted");
    g.lineWidth = 1;
    g.textAlign = "right";
    g.textBaseline = "middle";
    for (const v of ticks(yy)) {
      g.beginPath();
      g.moveTo(left, py(v));
      g.lineTo(width - right, py(v));
      g.stroke();
      g.fillText(tickLabel(v), left - 8, py(v));
    }
    g.textAlign = "center";
    g.textBaseline = "top";
    for (const v of ticks(xs, width < 500 ? 4 : 8)) {
      g.beginPath();
      g.moveTo(px(v), top);
      g.lineTo(px(v), height - bottom);
      g.stroke();
      g.fillText(tickLabel(v), px(v), height - bottom + 8);
    }
    g.lineWidth = 1.5;
    g.lineJoin = "round";
    series.forEach((s, i) => {
      g.strokeStyle = colour(`--plot-${i + 1}`);
      g.beginPath();
      s.forEach(([a, b], n) => (n ? g.lineTo(px(a), py(b)) : g.moveTo(px(a), py(b))));
      g.stroke();
    });
  }, [data, ys, logX, logY, drawn]);

  const empty = data.done && !ys.some((_, i) => points(data.buckets, i, logY).length);

  return (
    <div className="tx">
      <div className="fileview-tools tx-tools">
        {extra}
        <label className="tx-pick">
          {t.xAxis}
          <select value={x} onChange={(e) => setX(Number(e.target.value))}>
            <option value={-1}>{t.rowNumber}</option>
            {numeric.map((i) => (
              <option key={i} value={i}>
                {shape.columns[i]}
              </option>
            ))}
          </select>
        </label>
        <button type="button" className="btn" aria-pressed={logX} onClick={() => setLogX(!logX)}>
          {t.logX}
        </button>
        <button type="button" className="btn" aria-pressed={logY} onClick={() => setLogY(!logY)}>
          {t.logY}
        </button>
        <span className="meta num" role="status">
          {data.done ? t.lines(data.rows) : t.reading(Math.min(99, Math.floor((data.at / Math.max(1, size)) * 100)))}
        </span>
      </div>
      <div className="fileview-tools tx-tools" role="group" aria-label={t.yAxis}>
        <span className="meta">{t.yAxis}</span>
        {numeric.map((i) => {
          const at = ys.indexOf(i);
          return (
            <button
              key={i}
              type="button"
              className="btn"
              aria-pressed={at >= 0}
              disabled={at < 0 && ys.length >= MOST_Y}
              onClick={() => setYs(at >= 0 ? ys.filter((y) => y !== i) : [...ys, i])}
            >
              {at >= 0 && <span className="tx-swatch" style={{ background: `var(--plot-${at + 1})` }} />}
              {shape.columns[i]}
            </button>
          );
        })}
      </div>
      {error && (
        <div className="notice bad" role="alert">
          {error}
        </div>
      )}
      {empty && <p className="empty-note">{t.noPoints}</p>}
      <canvas ref={canvas} className="tx-plot" role="img" aria-label={t.plotLabel(ys.map((i) => shape.columns[i]).join(", "))} />
    </div>
  );
}
