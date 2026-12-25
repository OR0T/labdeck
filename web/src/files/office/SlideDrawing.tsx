// One slide at its own size in CSS pixels; whoever shows it scales it.

import { useId, type CSSProperties, type ReactNode } from "react";
import { strings } from "../../strings";
import ChartDrawing from "./ChartDrawing";
import { inline } from "./DocView";
import { OPEN, outline } from "./geometry";
import { fonts, useMedia } from "./media";
import type { Fill, Line, Shape, Slide, SlidePara, TextBox } from "./types";

const t = strings.office;
const PT = 4 / 3;

/** A fill as a CSS background, for boxes that are not drawn as paths. */
function background(fill: Fill | null | undefined, media: (part: string) => string): CSSProperties {
  if (!fill) return {};
  if ("color" in fill) return { backgroundColor: fill.color };
  if ("grad" in fill) {
    const stops = fill.grad.map(([at, color]) => `${color} ${at}%`).join(", ");
    return { backgroundImage: fill.radial ? `radial-gradient(circle, ${stops})` : `linear-gradient(${fill.angle + 90}deg, ${stops})` };
  }
  return { backgroundImage: `url("${media(fill.part)}")`, backgroundSize: "100% 100%" };
}

function Cropped({ image, alt }: { image: NonNullable<Shape["image"]>; alt: string }) {
  const media = useMedia();
  const [l, top, r, b] = image.crop ?? [0, 0, 0, 0];
  const w = 100 / Math.max(0.01, 1 - l - r);
  const h = 100 / Math.max(0.01, 1 - top - b);
  return (
    <div className="slide-picture">
      <img src={media(image.part)} alt={alt} style={{ width: `${w}%`, height: `${h}%`, left: `${-l * w}%`, top: `${-top * h}%`, opacity: image.alpha ?? undefined }} />
    </div>
  );
}

const dashes = (dash: string | null | undefined, w: number) =>
  !dash ? undefined : dash.toLowerCase().includes("dot") && !dash.includes("ash") ? `${w} ${w * 2}` : `${w * 4} ${w * 3}`;

function Geometry({ shape }: { shape: Shape }) {
  const id = useId().replace(/:/g, "");
  const media = useMedia();
  const { w, h, fill, line } = shape;
  if (!fill && !line) return null;
  const width = Math.max(w, 0.01);
  const height = Math.max(h, 0.01);
  const name = shape.geom ?? "rect";
  const open = OPEN.has(name);

  const defs: ReactNode[] = [];
  let paint = "none";
  if (fill && "color" in fill) paint = fill.color;
  else if (fill && "grad" in fill) {
    paint = `url(#${id}g)`;
    const stops = fill.grad.map(([at, color], i) => <stop key={i} offset={`${at}%`} stopColor={color} />);
    defs.push(
      fill.radial ? (
        <radialGradient key="g" id={`${id}g`}>
          {stops}
        </radialGradient>
      ) : (
        <linearGradient key="g" id={`${id}g`} gradientTransform={`rotate(${fill.angle} 0.5 0.5)`}>
          {stops}
        </linearGradient>
      ),
    );
  } else if (fill) {
    paint = `url(#${id}p)`;
    defs.push(
      <pattern key="p" id={`${id}p`} patternUnits="userSpaceOnUse" width={width} height={height}>
        <image href={media(fill.part)} width={width} height={height} preserveAspectRatio="none" />
      </pattern>,
    );
  }
  const end = (kind: string | null | undefined, at: "start" | "end") => {
    if (!kind || !line) return undefined;
    defs.push(
      <marker key={at} id={`${id}${at}`} viewBox="0 0 10 10" refX={8} refY={5} markerWidth={4} markerHeight={4} orient="auto-start-reverse">
        <path d={kind === "oval" ? "M2 5a3 3 0 1 0 6 0a3 3 0 1 0 -6 0" : "M0 0L10 5L0 10Z"} fill={line.color} />
      </marker>,
    );
    return `url(#${id}${at})`;
  };
  const stroke = {
    stroke: line?.color ?? "none",
    strokeWidth: line?.width,
    strokeDasharray: dashes(line?.dash, line?.width ?? 1),
    markerStart: end(line?.head, "start"),
    markerEnd: end(line?.tail, "end"),
  };
  return (
    <svg className="slide-geometry" width={width} height={height} viewBox={`0 0 ${width} ${height}`} aria-hidden="true">
      <defs>{defs}</defs>
      {shape.paths ? (
        shape.paths.map((p, i) => (
          <path
            key={i}
            d={p.d}
            transform={`scale(${p.w ? width / p.w : 1 / 9525} ${p.h ? height / p.h : 1 / 9525})`}
            fill={p.fill ? paint : "none"}
            vectorEffect="non-scaling-stroke"
            {...(p.stroke ? stroke : {})}
          />
        ))
      ) : (
        <path d={outline(name, width, height, shape.adj)} fill={open ? "none" : paint} fillRule="evenodd" {...stroke} />
      )}
    </svg>
  );
}

function Para({ para, box, first }: { para: SlidePara; box: TextBox; first: boolean }) {
  const scale = box.scale ?? 1;
  const size = para.size * PT * scale;
  const space = (v: number | null | undefined) => (!v ? 0 : v > 0 ? v * PT * scale : -v * size * 1.2);
  const lines = (para.line ?? 1) * (1 - (box.reduce ?? 0));
  const indent = para.indent ?? 0;
  const runs = para.runs.map((r) => (r.k === "text" && scale !== 1 ? { ...r, size: (r.size ?? para.size) * scale } : r));
  return (
    <p
      style={{
        textAlign: para.align ?? undefined,
        paddingLeft: para.ml ?? 0,
        textIndent: indent,
        lineHeight: para.linePt ? `${para.linePt * PT * scale}px` : lines * 1.2,
        marginTop: first ? 0 : space(para.before),
        marginBottom: space(para.after),
        fontSize: size,
      }}
    >
      {para.bullet && (
        <span
          className="slide-bullet"
          style={{
            minWidth: indent < 0 ? -indent : size,
            color: para.bullet.color ?? para.runs.find((r) => r.color)?.color,
            fontSize: para.bullet.size * PT * scale,
          }}
        >
          {para.bullet.text}
        </span>
      )}
      {runs.length ? inline(runs, {}) : <br />}
    </p>
  );
}

function Text({ box }: { box: TextBox }) {
  const [l, top, r, b] = box.insets;
  const vertical = box.vert === "vert" || box.vert === "eaVert" || box.vert === "vert270";
  const anchor = box.anchor === "ctr" ? "center" : box.anchor === "b" ? "flex-end" : "flex-start";
  return (
    <div
      className="slide-text"
      style={{
        padding: `${top}px ${r}px ${b}px ${l}px`,
        justifyContent: anchor,
        whiteSpace: box.wrap ? "pre-wrap" : "pre",
        writingMode: vertical ? "vertical-rl" : undefined,
        transform: box.vert === "vert270" ? "rotate(180deg)" : undefined,
        fontFamily: fonts(),
      }}
    >
      <div style={{ columnCount: box.columns ?? undefined }}>
        {box.paras.map((para, i) => (
          <Para key={i} para={para} box={box} first={i === 0} />
        ))}
      </div>
    </div>
  );
}

const border = (line: Line | null | undefined, other: string) =>
  line === undefined ? other : line === null ? "none" : `${Math.max(1, line.width)}px solid ${line.color}`;

function SlideTable({ table }: { table: NonNullable<Shape["table"]> }) {
  const media = useMedia();
  const grid = table.grid ? "1px solid #a6a6a6" : "none";
  return (
    <table className="slide-table" style={{ width: table.widths.reduce((s, w) => s + w, 0) }}>
      <colgroup>
        {table.widths.map((w, i) => (
          <col key={i} style={{ width: w }} />
        ))}
      </colgroup>
      <tbody>
        {table.rows.map((cells, r) => (
          <tr key={r} style={{ height: table.heights[r] }}>
            {cells.map((cell, c) => (
              <td
                key={c}
                colSpan={cell.colspan}
                rowSpan={cell.rowspan}
                style={{
                  ...background(cell.fill, media),
                  borderLeft: border(cell.borders.l, grid),
                  borderRight: border(cell.borders.r, grid),
                  borderTop: border(cell.borders.t, grid),
                  borderBottom: border(cell.borders.b, grid),
                  verticalAlign: cell.text?.anchor === "ctr" ? "middle" : cell.text?.anchor === "b" ? "bottom" : "top",
                }}
              >
                {cell.text && <Text box={cell.text} />}
              </td>
            ))}
          </tr>
        ))}
      </tbody>
    </table>
  );
}

function ShapeDrawing({ shape }: { shape: Shape }) {
  const turn = [shape.rot ? `rotate(${shape.rot}deg)` : "", shape.flipH ? "scaleX(-1)" : "", shape.flipV ? "scaleY(-1)" : ""].join(" ").trim();
  return (
    <div className="slide-shape" style={{ left: shape.x, top: shape.y, width: shape.w, height: shape.h, transform: shape.rot ? `rotate(${shape.rot}deg)` : undefined }}>
      {/* Flips mirror the outline and the picture, never the words. */}
      <div className="slide-flip" style={{ transform: turn.replace(/rotate\([^)]*\)/, "").trim() || undefined }}>
        <Geometry shape={shape} />
        {shape.image && <Cropped image={shape.image} alt={t.picture} />}
      </div>
      {shape.table && <SlideTable table={shape.table} />}
      {shape.chart && <ChartDrawing chart={shape.chart} width={Math.max(40, shape.w)} height={Math.max(40, shape.h)} />}
      {shape.mark && <div className="slide-mark">{t.notDrawn(t.marks[shape.mark] ?? t.marks.object)}</div>}
      {shape.media && <div className="slide-media">{t.media}</div>}
      {shape.text && !shape.table && <Text box={shape.text} />}
    </div>
  );
}

export default function SlideDrawing({ slide, width, height }: { slide: Slide; width: number; height: number }) {
  const media = useMedia();
  return (
    <div className="slide" style={{ width, height, ...background(slide.bg, media) }}>
      {slide.shapes.map((shape, i) => (
        <ShapeDrawing key={i} shape={shape} />
      ))}
    </div>
  );
}
