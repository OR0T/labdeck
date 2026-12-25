// A chart drawn simply from the values the file keeps: enough to read it, not as PowerPoint
// styles it.

import type { Chart } from "./types";
import { general } from "./numfmt";

const FALLBACK = ["#4472c4", "#ed7d31", "#a5a5a5", "#ffc000", "#5b9bd5", "#70ad47"];

export function niceTicks(min: number, max: number): number[] {
  if (!(max > min)) max = min + 1;
  const raw = (max - min) / 5;
  const power = 10 ** Math.floor(Math.log10(raw));
  const step = power * ([1, 2, 5, 10].find((m) => m * power >= raw) ?? 10);
  const out: number[] = [];
  for (let v = Math.floor(min / step) * step; out.length < 12; v += step) {
    out.push(Number(v.toPrecision(12)));
    if (v >= max - step * 1e-9) break;
  }
  return out;
}

export default function ChartDrawing({ chart, width, height }: { chart: Chart; width: number; height: number }) {
  const palette = chart.palette.length ? chart.palette : FALLBACK;
  const color = (i: number) => chart.series[i]?.color ?? palette[i % palette.length];
  const font = Math.max(9, Math.min(14, height / 28));
  const pie = chart.type === "pie";
  const count = Math.max(chart.categories.length, ...chart.series.map((s) => s.values.length));
  const names = pie
    ? Array.from({ length: count }, (_, i) => chart.categories[i] ?? String(i + 1))
    : chart.series.map((s, i) => s.name ?? String(i + 1));
  const legend = chart.legend && names.length > 0;
  const top = chart.title ? font * 2.2 : font;
  const bottom = legend ? font * 2.2 : font * 0.6;
  const plot = { x: font * 4, y: top, w: Math.max(10, width - font * 5), h: Math.max(10, height - top - bottom - (pie ? 0 : font * 1.6)) };

  let body;
  if (pie) {
    const values = (chart.series[0]?.values ?? []).map((v) => Math.max(0, v ?? 0));
    const total = values.reduce((s, v) => s + v, 0) || 1;
    const r = Math.min(width, plot.h + font * 1.6) / 2 - 2;
    const [cx, cy] = [width / 2, top + r];
    const at = (turn: number, radius: number) => `${cx + radius * Math.sin(turn * 2 * Math.PI)} ${cy - radius * Math.cos(turn * 2 * Math.PI)}`;
    let from = 0;
    const own = new Map(chart.series[0]?.points ?? []);
    body = values.map((value, i) => {
      const share = value / total;
      const to = from + Math.min(share, 0.9999);
      const large = share > 0.5 ? 1 : 0;
      const hole = chart.hole ? r * 0.55 : 0;
      const d = hole
        ? `M${at(from, r)}A${r} ${r} 0 ${large} 1 ${at(to, r)}L${at(to, hole)}A${hole} ${hole} 0 ${large} 0 ${at(from, hole)}Z`
        : `M${cx} ${cy}L${at(from, r)}A${r} ${r} 0 ${large} 1 ${at(to, r)}Z`;
      from += share;
      return <path key={i} d={d} fill={own.get(i) ?? palette[i % palette.length]} stroke="#fff" />;
    });
  } else {
    const stacked = chart.grouping === "stacked" || chart.grouping === "percentStacked";
    const percent = chart.grouping === "percentStacked";
    const totals = Array.from({ length: count }, (_, i) => chart.series.reduce((s, x) => s + Math.abs(x.values[i] ?? 0), 0) || 1);
    const value = (s: number, i: number) => {
      const v = chart.series[s].values[i] ?? 0;
      return percent ? (v / totals[i]) * 100 : v;
    };
    const running = Array.from({ length: count }, () => 0);
    const bases = chart.series.map((_, s) =>
      Array.from({ length: count }, (__, i) => {
        const base = stacked ? running[i] : 0;
        if (stacked) running[i] += value(s, i);
        return base;
      }),
    );
    const all = chart.series.flatMap((s, si) => s.values.map((_, i) => bases[si][i] + value(si, i)));
    const ticks = niceTicks(Math.min(0, ...all), Math.max(0, ...all));
    const [low, high] = [ticks[0], ticks[ticks.length - 1]];
    const flat = chart.horizontal && chart.type === "bar";
    const along = (v: number) => (flat ? plot.x + ((v - low) / (high - low)) * plot.w : plot.y + plot.h - ((v - low) / (high - low)) * plot.h);
    const slot = (flat ? plot.h : plot.w) / Math.max(1, count);
    const xsAll = chart.series.flatMap((s) => s.xs.filter((v): v is number => v !== null));
    const xTicks = chart.type === "scatter" && xsAll.length ? niceTicks(Math.min(...xsAll), Math.max(...xsAll)) : null;
    const x = (s: number, i: number) =>
      xTicks
        ? plot.x + (((chart.series[s].xs[i] ?? i) - xTicks[0]) / (xTicks[xTicks.length - 1] - xTicks[0])) * plot.w
        : plot.x + slot * (i + 0.5);
    const every = Math.max(1, Math.ceil(count / Math.max(1, (flat ? plot.h : plot.w) / (font * 4))));
    body = (
      <>
        {ticks.map((v) =>
          flat ? (
            <g key={v}>
              <line x1={along(v)} x2={along(v)} y1={plot.y} y2={plot.y + plot.h} stroke="#d9d9d9" />
              <text x={along(v)} y={plot.y + plot.h + font * 1.3} textAnchor="middle">
                {general(v)}
              </text>
            </g>
          ) : (
            <g key={v}>
              <line x1={plot.x} x2={plot.x + plot.w} y1={along(v)} y2={along(v)} stroke="#d9d9d9" />
              <text x={plot.x - 4} y={along(v) + font / 3} textAnchor="end">
                {general(v)}
              </text>
            </g>
          ),
        )}
        {xTicks
          ? xTicks.map((v) => (
              <text key={v} x={plot.x + ((v - xTicks[0]) / (xTicks[xTicks.length - 1] - xTicks[0])) * plot.w} y={plot.y + plot.h + font * 1.3} textAnchor="middle">
                {general(v)}
              </text>
            ))
          : chart.categories.map((name, i) =>
              i % every ? null : flat ? (
                <text key={i} x={plot.x - 4} y={plot.y + slot * (i + 0.5) + font / 3} textAnchor="end">
                  {name.slice(0, 8)}
                </text>
              ) : (
                <text key={i} x={plot.x + slot * (i + 0.5)} y={plot.y + plot.h + font * 1.3} textAnchor="middle">
                  {name.slice(0, 14)}
                </text>
              ),
            )}
        {chart.series.map((series, s) => {
          if (chart.type === "bar") {
            const bar = (slot * 0.7) / (stacked ? 1 : chart.series.length);
            return series.values.map((_, i) => {
              const [a, b] = [along(bases[s][i]), along(bases[s][i] + value(s, i))];
              const offset = slot * i + slot * 0.15 + (stacked ? 0 : bar * s);
              return flat ? (
                <rect key={`${s}-${i}`} x={Math.min(a, b)} y={plot.y + offset} width={Math.abs(b - a)} height={bar} fill={color(s)} />
              ) : (
                <rect key={`${s}-${i}`} x={plot.x + offset} y={Math.min(a, b)} width={bar} height={Math.abs(b - a)} fill={color(s)} />
              );
            });
          }
          const points = series.values.flatMap((v, i) => (v === null ? [] : [[x(s, i), along(bases[s][i] + value(s, i))]]));
          const path = points.map((p) => p.join(" ")).join("L");
          if (chart.type === "area" && points.length) {
            const floor = along(Math.max(0, low));
            return <path key={s} d={`M${points[0][0]} ${floor}L${path}L${points[points.length - 1][0]} ${floor}Z`} fill={color(s)} fillOpacity={0.6} />;
          }
          return (
            <g key={s}>
              {chart.type === "line" && points.length > 0 && <path d={`M${path}`} fill="none" stroke={color(s)} strokeWidth={2} />}
              {points.map((p, i) => (
                <circle key={i} cx={p[0]} cy={p[1]} r={chart.type === "scatter" ? 3.5 : 2} fill={color(s)} />
              ))}
            </g>
          );
        })}
      </>
    );
  }
  return (
    <svg width={width} height={height} viewBox={`0 0 ${width} ${height}`} fontSize={font} fill="#404040" role="img" aria-label={chart.title ?? "chart"}>
      {chart.title && (
        <text x={width / 2} y={font * 1.3} textAnchor="middle" fontWeight={700}>
          {chart.title}
        </text>
      )}
      {body}
      {legend && (
        <g>
          {names.slice(0, 8).map((name, i) => {
            const step = width / Math.min(8, names.length);
            return (
              <g key={i} transform={`translate(${step * i + 4} ${height - font * 0.6})`}>
                <rect y={-font * 0.7} width={font * 0.7} height={font * 0.7} fill={pie ? palette[i % palette.length] : color(i)} />
                <text x={font}>{name.slice(0, Math.max(3, Math.floor(step / font)))}</text>
              </g>
            );
          })}
        </g>
      )}
    </svg>
  );
}
