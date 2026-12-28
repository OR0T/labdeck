import { useEffect, useRef, useState } from "react";
import { api, idPath, type Pane, type TmuxWindow } from "../api";
import { strings } from "../strings";
import { PaneScreen, type PaneHandle } from "./PaneScreen";
import { TermTools, useTermTools } from "./TermTools";
import { numbersWanted, useTmuxKeys } from "./useTmuxKeys";
import "./terminal.css";

const t = strings.terminal;
/** How long the pane numbers stay when nothing is picked. */
const NUMBERS_MS = 3000;

/**
 * A split window as tmux lays it out: every pane at its own place and size, the window
 * resized to the space here. The keys below go to the pane that was touched last.
 */
export default function WindowTiles({ window, onTmux }: { window: TmuxWindow; onTmux?: (did: "ran" | "panes") => void }) {
  const space = useRef<HTMLDivElement>(null);
  const screens = useRef(new Map<string, PaneHandle | null>());
  const [cell, setCell] = useState<{ w: number; h: number } | null>(null);
  const [picked, setPicked] = useState<string | null>(null);
  const [ctrl, setCtrl] = useState(false);
  const tools = useTermTools();
  const armed = useRef(ctrl);
  armed.current = ctrl;

  // While tmux has one pane zoomed, that pane is the window.
  const panes = window.zoomed ? window.panes.filter((pane) => pane.active) : window.panes;
  const active = panes.find((pane) => pane.id === picked) ?? panes.find((pane) => pane.active) ?? panes[0];
  // One pane sizes the window for all of them.
  const lead = panes[0].id;
  // Until a cell has been measured the panes are placed by their share of the window.

  // The numbers tmux shows after its prefix and q, drawn here; picking one is tmux's select-pane.
  const [numbers, setNumbers] = useState(numbersWanted);
  // After tmux ran a command the keyboard goes where tmux's own active pane is.
  const follow = useRef(false);
  /** The pane that gets the keyboard as soon as its screen is up: one tmux has just made. */
  const awaited = useRef<string | null>(null);
  const tmux = useTmuxKeys(
    () => active.id,
    (did) => {
      if (did === "panes") setNumbers(true);
      else {
        follow.current = true;
        setPicked(null);
      }
      onTmux?.(did);
    },
  );
  useEffect(() => {
    if (!numbers) return;
    const timer = setTimeout(() => setNumbers(false), NUMBERS_MS);
    return () => clearTimeout(timer);
  }, [numbers]);
  useEffect(() => {
    if (!follow.current) return;
    follow.current = false;
    awaited.current = active.id;
    screens.current.get(active.id)?.focus();
  }, [active.id]);
  const choose = (pane: Pane) => {
    setNumbers(false);
    setPicked(pane.id);
    screens.current.get(pane.id)?.focus();
    void api.post(`/api/panes/${idPath(pane.id)}/select`).catch(() => undefined);
  };
  const showing = useRef({ numbers, panes, choose });
  showing.current = { numbers, panes, choose };
  /** While the numbers show, a digit picks its pane and any other key puts them away. */
  const onKey = (name: string) => {
    const now = showing.current;
    if (!now.numbers) return tmux.keys.key(name);
    const pane = now.panes.find((one) => String(one.index) === name);
    if (pane) now.choose(pane);
    else setNumbers(false);
    return true;
  };
  /** The lines between panes: the one at the right of a pane and the one under it, where another pane follows. */
  const lines = cell
    ? panes.flatMap((pane) => [
        ...(pane.left + pane.width < window.width ? [{ pane, across: true }] : []),
        ...(pane.top + pane.height < window.height ? [{ pane, across: false }] : []),
      ])
    : [];
  /** Follows the pointer in whole cells; when it is let go tmux gives the pane that size. */
  const dragLine = (event: React.PointerEvent<HTMLDivElement>, pane: Pane, across: boolean) => {
    if (event.button !== 0 || !cell) return;
    event.preventDefault();
    const grip = event.currentTarget;
    grip.setPointerCapture(event.pointerId);
    const [from, size] = across ? [event.clientX, cell.w] : [event.clientY, cell.h];
    const cells = (moved: PointerEvent) => Math.round(((across ? moved.clientX : moved.clientY) - from) / size);
    const onMove = (moved: PointerEvent) => {
      grip.style.transform = across ? `translateX(${cells(moved) * size}px)` : `translateY(${cells(moved) * size}px)`;
    };
    const onEnd = (ended: PointerEvent) => {
      grip.removeEventListener("pointermove", onMove);
      grip.removeEventListener("pointerup", onEnd);
      grip.removeEventListener("pointercancel", onEnd);
      grip.style.transform = "";
      const wanted = (across ? pane.width : pane.height) + cells(ended);
      if (ended.type !== "pointerup" || cells(ended) === 0 || wanted < 1) return;
      void api.post(`/api/panes/${idPath(pane.id)}/size`, across ? { width: wanted } : { height: wanted }).catch(() => undefined);
    };
    grip.addEventListener("pointermove", onMove);
    grip.addEventListener("pointerup", onEnd);
    grip.addEventListener("pointercancel", onEnd);
  };
  const place = (cells: number, of: number, size: number | undefined) => (size ? `${cells * size}px` : `${(cells / Math.max(of, 1)) * 100}%`);

  return (
    <div className="term" data-testid="tiles" data-window={window.id} data-cols={window.width} data-rows={window.height}>
      <div className="tiles">
        <div className="tiles-space" ref={space} style={cell ? ({ "--cell-w": `${cell.w}px`, "--cell-h": `${cell.h}px` } as React.CSSProperties) : undefined}>
          {panes.map((pane) => (
            <div
              key={pane.id}
              className="tile"
              data-testid="tile"
              data-pane={pane.id}
              data-active={pane.id === active.id}
              style={{ left: place(pane.left, window.width, cell?.w), top: place(pane.top, window.height, cell?.h) }}
              onPointerDown={() => setPicked(pane.id)}
            >
              <PaneScreen
                pane={pane.id}
                agent={pane.agent?.kind === "claude"}
                mode="tile"
                current={pane.id === active.id}
                handle={(handle) => {
                  screens.current.set(pane.id, handle);
                }}
                ctrl={() => armed.current}
                ctrlUsed={() => setCtrl(false)}
                onActive={() => {
                  awaited.current = null;
                  setPicked(pane.id);
                }}
                onReady={() => {
                  if (awaited.current === pane.id) screens.current.get(pane.id)?.focus();
                }}
                onKey={onKey}
                keyArmed={() => showing.current.numbers || tmux.keys.armed()}
                fitTo={pane.id === lead ? () => space.current : undefined}
                onCell={pane.id === lead ? (w, h) => setCell((old) => (old && old.w === w && old.h === h ? old : { w, h })) : undefined}
              />
              {numbers && (
                <button className="pane-number" data-testid="pane-number" aria-label={t.paneNumber(pane.index)} onClick={() => choose(pane)}>
                  {pane.index}
                </button>
              )}
            </div>
          ))}
          {cell &&
            lines.map(({ pane, across }) => (
              <div
                key={`${pane.id}${across ? "x" : "y"}`}
                className="tile-line"
                role="separator"
                aria-label={t.paneLine}
                aria-orientation={across ? "vertical" : "horizontal"}
                style={
                  across
                    ? { left: (pane.left + pane.width) * cell.w, top: pane.top * cell.h, width: cell.w, height: pane.height * cell.h }
                    : { left: pane.left * cell.w, top: (pane.top + pane.height) * cell.h, width: pane.width * cell.w, height: cell.h }
                }
                onPointerDown={(event) => dragLine(event, pane, across)}
              />
            ))}
        </div>
        {tmux.mark}
      </div>
      {tools && (
        <TermTools screen={() => screens.current.get(active.id) ?? null} ctrl={ctrl} onCtrl={setCtrl} tmux={{ ...tmux, keys: { ...tmux.keys, key: onKey, armed: () => showing.current.numbers || tmux.keys.armed() } }} />
      )}
    </div>
  );
}
