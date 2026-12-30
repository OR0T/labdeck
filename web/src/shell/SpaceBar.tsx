import { useRef, type KeyboardEvent as ReactKeyboardEvent } from "react";
import { strings } from "../strings";
import { dragShiftFor } from "./spaces";
import { useRowReorder } from "./useRowReorder";

const t = strings.desktop;

interface Props {
  spaces: readonly string[];
  current: number;
  spaceName: (index: number) => string;
  onSelect: (index: number) => void;
  onRename: (index: number) => void;
  onAdd: () => void;
  onMove: (from: number, to: number) => void;
}

/** The desktop names in the top menu bar: click switches, double-click renames, drag or Alt+Arrow reorders. */
export function SpaceBar({ spaces, current, spaceName, onSelect, onRename, onAdd, onMove }: Props) {
  const group = useRef<HTMLSpanElement>(null);
  const buttons = useRef<(HTMLButtonElement | null)[]>([]);

  const { drag, onItemPointerDown, consumeSuppressedClick } = useRowReorder({
    count: spaces.length,
    gap: 2,
    measure: () =>
      spaces.map((_, index) => {
        const rect = buttons.current[index]?.getBoundingClientRect();
        return rect ? { left: rect.left, width: rect.width } : { left: 0, width: 0 };
      }),
    onCommit: onMove,
  });

  const onKeyDown = (index: number, event: ReactKeyboardEvent<HTMLButtonElement>) => {
    if ((!event.altKey && !event.shiftKey) || event.metaKey || event.ctrlKey) return;
    const delta = event.key === "ArrowLeft" ? -1 : event.key === "ArrowRight" ? 1 : 0;
    if (!delta) return;
    const to = index + delta;
    if (to < 0 || to >= spaces.length) return;
    event.preventDefault();
    event.stopPropagation();
    onMove(index, to);
    requestAnimationFrame(() => buttons.current[to]?.focus());
  };

  return (
    <span className="menubar-spaces" ref={group} role="group" aria-label={t.spaces} data-reordering={drag !== null}>
      {spaces.map((name, index) => {
        const dragged = drag?.from === index;
        const shift = drag ? dragShiftFor(index, drag.from, drag.to, drag.step) : 0;
        return (
          <button
            key={index}
            ref={(el) => {
              buttons.current[index] = el;
            }}
            className="menu-name menubar-space"
            data-space-index={index}
            data-dragging={dragged || undefined}
            aria-pressed={index === current}
            aria-label={name ? `${t.space(index + 1)}: ${name}` : t.space(index + 1)}
            title={`${spaceName(index)} ⌃⌥${index + 1}`}
            style={
              dragged
                ? { transform: `translate3d(${drag!.dx}px, 0, 0)`, zIndex: 10 }
                : shift !== 0
                  ? { transform: `translate3d(${shift}px, 0, 0)` }
                  : undefined
            }
            onPointerDown={(event) => {
              // A key typed before the deferred focus check would make a clicked
              // button :focus-visible and keep the keyboard from the terminal.
              if (event.pointerType === "mouse" && event.button === 0) event.preventDefault();
              onItemPointerDown(index, event);
            }}
            onKeyDown={(event) => onKeyDown(index, event)}
            onClick={() => {
              if (consumeSuppressedClick()) return;
              onSelect(index);
            }}
            onDoubleClick={() => onRename(index)}
          >
            {name || index + 1}
          </button>
        );
      })}
      <button className="menu-name bar-icon" aria-label={t.addSpace} title={t.addSpace} onClick={onAdd}>
        +
      </button>
    </span>
  );
}
