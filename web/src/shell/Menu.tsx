import { useEffect, useRef, type ReactNode } from "react";

export interface Entry {
  label: string;
  /** The key that does the same, as it is shown. */
  keys?: string;
  /** Nothing to choose: a line that only tells. */
  run?: () => void;
  checked?: boolean;
  /** A line above this one. */
  rule?: boolean;
}

interface Props {
  name: string;
  open: boolean;
  /** Opens this menu, or closes it when it is the open one. */
  onOpen: (open: boolean) => void;
  /** Another menu is open: this one opens when the pointer comes over it. */
  follow: boolean;
  entries: Entry[];
  side?: "left" | "right";
  children?: ReactNode;
}

/** One menu of the menu bar: its name, and under it what can be chosen. */
export function Menu({ name, open, onOpen, follow, entries, side = "left", children }: Props) {
  const root = useRef<HTMLSpanElement>(null);
  useEffect(() => {
    if (!open) return;
    const away = (event: PointerEvent) => !root.current?.contains(event.target as Node) && onOpen(false);
    const key = (event: KeyboardEvent) => event.key === "Escape" && onOpen(false);
    document.addEventListener("pointerdown", away, true);
    window.addEventListener("keydown", key);
    return () => {
      document.removeEventListener("pointerdown", away, true);
      window.removeEventListener("keydown", key);
    };
  }, [open, onOpen]);
  return (
    <span className="menu" ref={root}>
      <button className="menu-name" aria-haspopup="menu" aria-expanded={open} aria-label={name} onClick={() => onOpen(!open)} onPointerEnter={() => follow && onOpen(true)}>
        {children ?? name}
      </button>
      {open && (
        <div className="menu-list" role="menu" aria-label={name} data-side={side}>
          {entries.map((entry, index) =>
            entry.run ? (
              <button
                key={index}
                role="menuitem"
                aria-label={entry.label}
                data-rule={entry.rule}
                onClick={() => {
                  onOpen(false);
                  entry.run!();
                }}
              >
                <i aria-hidden="true">{entry.checked ? "✓" : ""}</i>
                <span className="ellipsis">{entry.label}</span>
                {entry.keys && <kbd>{entry.keys}</kbd>}
              </button>
            ) : (
              <div key={index} className="menu-note" data-rule={entry.rule}>
                {entry.label}
              </div>
            ),
          )}
        </div>
      )}
    </span>
  );
}
