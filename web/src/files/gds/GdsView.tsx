// The layout viewer of the file screen: a GDSII file's cells and layers, and the picture.

import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { strings } from "../../strings";
import { baseName } from "../format";
import { getInfo, type CellInfo, type Info, type LayerInfo } from "./api";
import { Engine, type Settings, type Tool } from "./engine";
import { isOasisName } from "./name";
import { lengthText } from "./viewport";
import "./gds.css";

const t = strings.gds;
const ALL_DEPTH = 1000;
const LISTED = 300;

/** The layer's fill pattern and frame, as the picture draws them. */
function swatch(layer: LayerInfo): string {
  const canvas = document.createElement("canvas");
  canvas.width = canvas.height = 20;
  const pen = canvas.getContext("2d");
  if (!pen) return "";
  pen.fillStyle = layer.fill;
  for (let y = 0; y < 20; y++) {
    for (let x = 0; x < 20; x++) if ((layer.pattern[y] >>> x) & 1) pen.fillRect(x, y, 1, 1);
  }
  pen.strokeStyle = layer.frame;
  pen.lineWidth = 2;
  pen.strokeRect(1, 1, 18, 18);
  return canvas.toDataURL();
}

const label = (l: LayerInfo) => (l.name ? `${l.name} · ${l.layer}/${l.datatype}` : `${l.layer}/${l.datatype}`);

function Layers({ info, hidden, onHidden }: { info: Info; hidden: Set<number>; onHidden: (next: Set<number>) => void }) {
  const [find, setFind] = useState("");
  const swatches = useMemo(() => new Map(info.layers.map((l) => [l.index, swatch(l)])), [info]);
  // The layer drawn last lies on top, so it is listed first.
  const shown = [...info.layers].reverse().filter((l) => label(l).toLowerCase().includes(find.toLowerCase()));
  return (
    <>
      <div className="gds-panel-tools">
        <input className="gds-find" type="search" aria-label={t.findLayer} placeholder={t.findLayer} value={find} onChange={(e) => setFind(e.target.value)} />
        <button type="button" className="btn" onClick={() => onHidden(new Set())}>
          {t.showAll}
        </button>
      </div>
      <ul className="gds-list">
        {shown.map((l) => (
          <li key={l.index}>
            <button
              type="button"
              className="gds-row"
              aria-pressed={!hidden.has(l.index)}
              onClick={() => {
                const next = new Set(hidden);
                if (!next.delete(l.index)) next.add(l.index);
                onHidden(next);
              }}
            >
              <img src={swatches.get(l.index)} alt="" width={20} height={20} />
              <span className="ellipsis">{label(l)}</span>
            </button>
            <button
              type="button"
              className="gds-only"
              aria-label={t.onlyLayer(label(l))}
              onClick={() => onHidden(new Set(info.layers.map((o) => o.index).filter((i) => i !== l.index)))}
            >
              {t.only}
            </button>
          </li>
        ))}
        {!shown.length && <li className="gds-note">{t.noMatch}</li>}
      </ul>
    </>
  );
}

function sizeText(cell: CellInfo, unit: number) {
  if (!cell.bbox) return cell.missing ? t.missing : "";
  const [x0, y0, x1, y1] = cell.bbox;
  return `${lengthText((x1 - x0) * unit)} × ${lengthText((y1 - y0) * unit)}`;
}

function Cells({ info, cell, onCell }: { info: Info; cell: number; onCell: (index: number) => void }) {
  const [find, setFind] = useState("");
  const [all, setAll] = useState(false);
  const sorted = useMemo(
    () => info.cells.map((c, index) => ({ c, index })).sort((a, b) => a.c.name.localeCompare(b.c.name)),
    [info],
  );
  const matching = sorted.filter(
    ({ c }) => (all || find !== "" || c.top) && c.name.toLowerCase().includes(find.toLowerCase()),
  );
  return (
    <>
      <div className="gds-panel-tools">
        <input className="gds-find" type="search" aria-label={t.findCell} placeholder={t.findCell} value={find} onChange={(e) => setFind(e.target.value)} />
        {[false, true].map((every) => (
          <button key={String(every)} type="button" className="btn" aria-pressed={all === every} onClick={() => setAll(every)}>
            {every ? t.allCells : t.topCells}
          </button>
        ))}
      </div>
      <ul className="gds-list">
        {matching.slice(0, LISTED).map(({ c, index }) => (
          <li key={index}>
            <button type="button" className="gds-row cell" aria-current={index === cell} onClick={() => onCell(index)}>
              <span className="ellipsis">{c.name}</span>
              <span className="num gds-size">{sizeText(c, info.metres_per_dbu)}</span>
            </button>
          </li>
        ))}
        {matching.length > LISTED && <li className="gds-note">{t.more(matching.length - LISTED)}</li>}
        {!matching.length && <li className="gds-note">{t.noMatch}</li>}
      </ul>
    </>
  );
}

type Panel = "cells" | "layers" | null;

function Layout({ path, info, onChanged }: { path: string; info: Info; onChanged: (cellName: string) => void }) {
  const stage = useRef<HTMLDivElement>(null);
  const over = useRef<HTMLCanvasElement>(null);
  const readout = useRef<HTMLDivElement>(null);
  const root = useRef<HTMLDivElement>(null);
  const engine = useRef<Engine | null>(null);
  const [cell, setCell] = useState(info.main ?? 0);
  const [depth, setDepth] = useState(ALL_DEPTH);
  const [hidden, setHidden] = useState(() => new Set(info.layers.filter((l) => !l.visible).map((l) => l.index)));
  const [tool, setTool] = useState<Tool>("pan");
  const [narrow, setNarrow] = useState(false);
  const [panel, setPanel] = useState<Panel>(null);
  const [partial, setPartial] = useState(false);
  const [drawn, setDrawn] = useState(0);
  const [rulers, setRulers] = useState(0);
  const [error, setError] = useState("");
  const [noGl, setNoGl] = useState(false);
  const settings: Settings = { cell, depth, hidden, tool };
  const latest = useRef(settings);
  latest.current = settings;
  const changed = useRef(onChanged);
  changed.current = onChanged;

  // Beside the picture where there is room, in a sheet over it where there is not.
  useEffect(() => {
    const el = root.current!;
    let first = true;
    const measure = () => {
      const small = el.clientWidth < 760;
      setNarrow(small);
      if (first && el.clientWidth) {
        first = false;
        // A library opens on its list of cells, a design on its layers.
        if (!small) setPanel(info.cells.filter((c) => c.top).length > 1 ? "cells" : "layers");
      }
    };
    const watch = new ResizeObserver(measure);
    watch.observe(el);
    measure();
    return () => watch.disconnect();
  }, [info]);

  useEffect(() => {
    // A canvas of its own each time: leaving gives its context back, and a canvas keeps the one it had.
    const shapes = document.createElement("canvas");
    shapes.setAttribute("aria-hidden", "true");
    stage.current!.prepend(shapes);
    const made = Engine.create(
      { stage: stage.current!, shapes, over: over.current!, readout: readout.current! },
      path,
      info,
      latest.current,
      {
        partial: setPartial,
        drawn: () => setDrawn((n) => n + 1),
        failed: (message) => setError(message || t.failed),
        changed: () => changed.current(info.cells[latest.current.cell]?.name ?? ""),
        rulers: setRulers,
      },
    );
    engine.current = made;
    if (!made) setNoGl(true);
    return () => {
      made?.dispose();
      shapes.remove();
      engine.current = null;
    };
  }, [path, info]);

  useEffect(() => {
    setError("");
    engine.current?.set(latest.current);
  }, [cell, depth, hidden, tool]);

  const height = info.cells[cell]?.height ?? 0;
  const toggle = (name: Panel) => setPanel((was) => (was === name ? null : name));
  const choose = (name: Tool) => setTool((was) => (was === name ? "pan" : name));
  const pick = useCallback(
    (index: number) => {
      setCell(index);
      setDepth(ALL_DEPTH);
      if (narrow) setPanel(null);
    },
    [narrow],
  );
  const body = panel === "cells" ? <Cells info={info} cell={cell} onCell={pick} /> : panel === "layers" ? <Layers info={info} hidden={hidden} onHidden={setHidden} /> : null;
  const title = panel === "cells" ? t.cells : t.layers;

  return (
    <div className="gds" ref={root} data-drawn={drawn}>
      <div className="gds-bar" role="toolbar" aria-label={t.toolbar}>
        <button type="button" className="btn" aria-pressed={panel === "cells"} onClick={() => toggle("cells")}>
          {t.cells}
        </button>
        <button type="button" className="btn" aria-pressed={panel === "layers"} onClick={() => toggle("layers")}>
          {t.layers}
        </button>
        <label className="gds-depth">
          {t.depth}
          <select value={depth >= height ? ALL_DEPTH : depth} onChange={(e) => setDepth(Number(e.target.value))}>
            {Array.from({ length: height }, (_, i) => (
              <option key={i} value={i}>
                {i === 0 ? t.depthZero : i}
              </option>
            ))}
            <option value={ALL_DEPTH}>{t.depthAll}</option>
          </select>
        </label>
        <button type="button" className="btn" onClick={() => engine.current?.fit()}>
          {t.fit}
        </button>
        <button type="button" className="btn gds-step" aria-label={t.zoomOut} onClick={() => engine.current?.zoom(1 / 1.6)}>
          −
        </button>
        <button type="button" className="btn gds-step" aria-label={t.zoomIn} onClick={() => engine.current?.zoom(1.6)}>
          +
        </button>
        <button type="button" className="btn" aria-pressed={tool === "box"} onClick={() => choose("box")}>
          {t.box}
        </button>
        <button type="button" className="btn" aria-pressed={tool === "ruler"} onClick={() => choose("ruler")}>
          {t.ruler}
        </button>
        {rulers > 0 && (
          <button type="button" className="btn" onClick={() => engine.current?.clearRulers()}>
            {t.clear}
          </button>
        )}
        <span className="gds-cell ellipsis">{info.cells[cell]?.name}</span>
      </div>
      {error && (
        <div className="notice bad" role="alert">
          {error}
        </div>
      )}
      {noGl && (
        <div className="notice bad" role="alert">
          {t.noGl}
        </div>
      )}
      <div className="gds-body">
        <div className="gds-stage" ref={stage}>
          <canvas ref={over} className={`gds-over ${tool}`} tabIndex={0} role="img" aria-label={t.canvas} />
          <div className="gds-readout num" ref={readout} />
          {partial && (
            <div className="gds-partial" role="status">
              {t.partial}
            </div>
          )}
        </div>
        {body && !narrow && (
          <aside className="gds-panel" aria-label={title}>
            {body}
          </aside>
        )}
      </div>
      {body && narrow && (
        <div className="veil bottom" onClick={() => setPanel(null)}>
          <div className="gds-sheet" role="dialog" aria-label={title} onClick={(e) => e.stopPropagation()}>
            <div className="gds-sheet-head">
              <h2>{title}</h2>
              <button type="button" className="btn" onClick={() => setPanel(null)}>
                {t.close}
              </button>
            </div>
            {body}
          </div>
        </div>
      )}
    </div>
  );
}

export default function GdsView({ path }: { path: string }) {
  const [info, setInfo] = useState<Info | null>(null);
  const [error, setError] = useState("");
  const [again, setAgain] = useState(0);
  const wanted = useRef("");
  const oasis = isOasisName(baseName(path));

  useEffect(() => {
    if (oasis) return;
    let alive = true;
    setError("");
    getInfo(path).then(
      (found) => {
        if (!alive) return;
        // A file read again opens on the cell that was open.
        const same = found.cells.findIndex((c) => c.name === wanted.current);
        setInfo(same >= 0 ? { ...found, main: same } : found);
      },
      (e: unknown) => alive && setError(e instanceof Error && e.message ? e.message : t.failed),
    );
    return () => {
      alive = false;
    };
  }, [path, oasis, again]);

  if (oasis) return <p className="empty-note">{t.oasis}</p>;
  if (error) {
    return (
      <div className="notice bad" role="alert">
        {error}
      </div>
    );
  }
  if (!info) return <p className="empty-note">{t.reading}</p>;
  if (!info.cells.length) return <p className="empty-note">{t.empty}</p>;
  return (
    <Layout
      key={info.stamp}
      path={path}
      info={info}
      onChanged={(name) => {
        wanted.current = name;
        setAgain((n) => n + 1);
      }}
    />
  );
}
