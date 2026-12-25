import { useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent as ReactKeyboardEvent } from "react";
import { keyed } from "../api";
import { strings } from "../strings";
import { Mark } from "./marks";
import { captureWindowSnapshot, titleOf } from "./spacePreview";
import { dragShiftFor, type StripMetrics } from "./spaces";
import { useRowReorder, type RowDrag } from "./useRowReorder";
import { appOf, spaceOf, type Area, type Win } from "./windows";

const t = strings.desktop;

interface Props {
  spaces: readonly string[];
  windows: readonly Win[];
  current: number;
  area: Area;
  metrics: StripMetrics;
  mountedIds: ReadonlySet<number>;
  wallpaper: { choice: string; version: number };
  spaceName: (index: number) => string;
  onSelect: (index: number) => void;
  onRename: (index: number) => void;
  onRemove: (index: number) => void;
  onAdd: () => void;
  onMove: (from: number, to: number) => void;
  onDragChange: (drag: RowDrag | null) => void;
  onScrollChange: (scrollLeft: number) => void;
}

/** A crisp miniature window placeholder for unloaded windows (or cross-origin current-desktop iframes). */
function WindowStub({ win, area, compact }: { win: Win; area: Area; compact: boolean }) {
  const app = appOf(win.path);
  const title = titleOf(win.path);
  const rect = win.full ? { x: 0, y: 0, w: area.w, h: area.h } : win;
  const left = `${(rect.x / area.w) * 100}%`;
  const top = `${(rect.y / area.h) * 100}%`;
  const width = `${(rect.w / area.w) * 100}%`;
  const height = `${(rect.h / area.h) * 100}%`;
  return (
    <span className="space-win-stub" data-app={app} data-compact={compact || undefined} data-space-preview="stub" style={{ left, top, width, height }}>
      <span className="space-win-stub-bar" aria-hidden="true">
        <span className="space-win-stub-dots">
          <span className="space-win-stub-dot" />
          <span className="space-win-stub-dot" />
          <span className="space-win-stub-dot" />
        </span>
        <span className="space-win-stub-bar-title ellipsis">{title}</span>
      </span>
      <span className="space-win-stub-body">
        <Mark app={app} />
        <span className="space-win-stub-title ellipsis">{title}</span>
      </span>
    </span>
  );
}

/** Scaled static mirror of a same-origin window on the current desktop inside its card. */
function CurrentWindowMirror({ win, area, metrics, compact }: { win: Win; area: Area; metrics: StripMetrics; compact: boolean }) {
  const host = useRef<HTMLSpanElement>(null);
  const [fallback, setFallback] = useState(false);
  const rect = win.full ? { x: 0, y: 0, w: area.w, h: area.h } : win;
  const scale = Math.min(metrics.innerW / Math.max(area.w, 1), metrics.innerH / Math.max(area.h, 1));
  const padX = (metrics.innerW - area.w * scale) / 2;
  const padY = (metrics.innerH - area.h * scale) / 2;

  useLayoutEffect(() => {
    const capture = () => {
      const source = document.querySelector<HTMLElement>(`.win[data-win-id="${win.id}"]`);
      if (!source) {
        setFallback(true);
        return;
      }
      const snap = captureWindowSnapshot(source);
      if (!snap) {
        setFallback(true);
        return;
      }
      setFallback(false);
      const container = host.current;
      if (!container) return;
      container.replaceChildren(snap.root);
      for (const item of snap.scrolls) {
        item.node.scrollTop = item.top;
        item.node.scrollLeft = item.left;
      }
    };
    // Taken in the next frame: a terminal that was covered draws what came meanwhile there.
    const frame = requestAnimationFrame(capture);
    return () => cancelAnimationFrame(frame);
  }, [win.id, win.path, win.w, win.h, win.full, area.w, area.h]);

  if (fallback) return <WindowStub win={win} area={area} compact={compact} />;

  return (
    <span
      className="space-win-snap-wrap"
      data-space-preview="snapshot"
      style={{
        left: padX + rect.x * scale,
        top: padY + rect.y * scale,
        width: rect.w,
        height: rect.h,
        transform: `scale(${scale})`,
      }}
    >
      <span ref={host} className="space-win-snap-host" />
    </span>
  );
}

/**
 * The overview strip of desktops along the top of Mission Control.
 * Cards are larger when space allows, show real window contents (live scaled windows for mounted
 * other desktops, DOM/canvas snapshots for the current desktop, and app-icon+title stubs for
 * unloaded windows), and reorder smoothly by drag, touch press-and-hold, or keyboard.
 */
export function SpacesStrip({
  spaces,
  windows,
  current,
  area,
  metrics,
  mountedIds,
  wallpaper,
  spaceName,
  onSelect,
  onRename,
  onRemove,
  onAdd,
  onMove,
  onDragChange,
  onScrollChange,
}: Props) {
  const stripRef = useRef<HTMLDivElement>(null);
  const cards = useRef<(HTMLDivElement | null)[]>([]);
  const pickButtons = useRef<(HTMLButtonElement | null)[]>([]);

  const { drag, onItemPointerDown, consumeSuppressedClick } = useRowReorder({
    count: spaces.length,
    gap: metrics.gap,
    ignoreSelector: ".space-remove",
    measure: () =>
      spaces.map((_, index) => {
        const rect = cards.current[index]?.getBoundingClientRect();
        return rect ? { left: rect.left, width: rect.width } : { left: metrics.cardX(index), width: metrics.cardW };
      }),
    onCommit: onMove,
    onDragChange,
  });

  useEffect(() => {
    const el = stripRef.current;
    if (!el) return;
    const sync = () => onScrollChange(el.scrollLeft);
    sync();
    el.addEventListener("scroll", sync, { passive: true });
    return () => el.removeEventListener("scroll", sync);
  }, [onScrollChange]);

  const onCardKeyDown = (index: number, event: ReactKeyboardEvent<HTMLButtonElement>) => {
    if ((!event.altKey && !event.shiftKey) || event.metaKey || event.ctrlKey) return;
    const delta = event.key === "ArrowLeft" ? -1 : event.key === "ArrowRight" ? 1 : 0;
    if (!delta) return;
    const to = index + delta;
    if (to < 0 || to >= spaces.length) return;
    event.preventDefault();
    event.stopPropagation();
    onMove(index, to);
    requestAnimationFrame(() => pickButtons.current[to]?.focus());
  };

  const baseZ = windows.length + 2;
  const wallStyle = wallpaper.choice === "image" ? { backgroundImage: `url("${keyed(`/api/wallpaper?v=${wallpaper.version}`)}")` } : undefined;

  return (
    <div
      ref={stripRef}
      className="spaces-strip"
      role="group"
      aria-label={t.spaces}
      data-overflows={metrics.overflows || undefined}
      data-reordering={drag !== null || undefined}
      style={{
        height: metrics.stripH,
        justifyContent: "flex-start",
        paddingTop: metrics.topPad,
        paddingLeft: metrics.startX,
        paddingRight: metrics.overflows ? metrics.sidePad : 0,
        gap: metrics.gap,
      }}
    >
      {spaces.map((_, index) => {
        const isCurrent = index === current;
        const dragged = drag?.from === index;
        const shift = drag ? dragShiftFor(index, drag.from, drag.to, drag.step) : 0;
        const spaceWins = windows.filter((win) => spaceOf(win) === index && !win.min);
        const cardStyle = dragged
          ? { width: metrics.cardW, transform: `translate3d(${drag!.dx}px, 0, 0)`, zIndex: windows.length + 400 }
          : shift !== 0
            ? { width: metrics.cardW, transform: `translate3d(${shift}px, 0, 0)`, zIndex: baseZ }
            : { width: metrics.cardW };

        return (
          <div
            key={index}
            ref={(el) => {
              cards.current[index] = el;
            }}
            className="space-card"
            data-space-card={index}
            data-current={isCurrent}
            data-dragging={dragged || undefined}
            style={cardStyle}
            onPointerDown={(event) => onItemPointerDown(index, event)}
          >
            <button
              ref={(el) => {
                pickButtons.current[index] = el;
              }}
              className="space-pick"
              aria-label={spaces[index] ? `${t.space(index + 1)}: ${spaces[index]}` : t.space(index + 1)}
              style={{ width: metrics.cardW, height: metrics.cardH, zIndex: baseZ }}
              onKeyDown={(event) => onCardKeyDown(index, event)}
              onClick={() => {
                if (consumeSuppressedClick()) return;
                onSelect(index);
              }}
            >
              <span className="space-mini" data-wallpaper={wallpaper.choice} style={wallStyle} aria-hidden="true">
                {spaceWins.map((win) => {
                  const rect = win.full ? { x: 0, y: 0, w: area.w, h: area.h } : win;
                  const compact = (rect.w / area.w) * metrics.innerW < 96 || (rect.h / area.h) * metrics.innerH < 56;
                  if (isCurrent) {
                    return <CurrentWindowMirror key={win.id} win={win} area={area} metrics={metrics} compact={compact} />;
                  }
                  if (mountedIds.has(win.id)) {
                    // The live scaled <section class="win"> sits directly over this card; keep a subtle surface backing underneath.
                    return (
                      <span
                        key={win.id}
                        className="space-win-backing"
                        data-space-preview="live"
                        style={{
                          left: `${(rect.x / area.w) * 100}%`,
                          top: `${(rect.y / area.h) * 100}%`,
                          width: `${(rect.w / area.w) * 100}%`,
                          height: `${(rect.h / area.h) * 100}%`,
                        }}
                      />
                    );
                  }
                  return <WindowStub key={win.id} win={win} area={area} compact={compact} />;
                })}
              </span>
            </button>
            <span
              className="space-label ellipsis"
              style={{ zIndex: windows.length + 200 }}
              onDoubleClick={(event) => {
                event.stopPropagation();
                onRename(index);
              }}
            >
              {spaceName(index)}
            </span>
            {spaces.length > 1 && !drag && (
              <button
                className="space-remove"
                style={{ zIndex: windows.length + 200 }}
                aria-label={`${t.removeSpace}: ${spaceName(index)}`}
                title={t.removeSpace}
                onClick={(event) => {
                  event.stopPropagation();
                  onRemove(index);
                }}
              >
                ×
              </button>
            )}
          </div>
        );
      })}
      <div className="space-card space-card-add" data-space-card="new" style={{ width: metrics.addW }}>
        <button className="space-pick space-add" aria-label={t.addSpace} title={t.addSpace} style={{ width: metrics.addW, height: metrics.cardH, zIndex: baseZ }} onClick={onAdd}>
          +
        </button>
        <span className="space-label ellipsis" style={{ zIndex: windows.length + 200 }}>
          {t.addSpace}
        </span>
      </div>
    </div>
  );
}
