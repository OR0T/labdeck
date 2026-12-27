import { useCallback, useRef, useState, type ReactNode } from "react";
import { measured } from "./measured";
import "./tool.css";

const barHeight = measured("--bar-height");

interface Props {
  title: string;
  /** Before the title: the way back. */
  lead?: ReactNode;
  /** Beside the title, muted. */
  note?: ReactNode;
  /** At the end of the bar. */
  actions?: ReactNode;
  /** The parts of a long page, in a list at the left where there is room: each goes to its part. */
  parts?: { id: string; label: string; icon: ReactNode }[];
  /** A list of the screen's own at the left, instead of `parts`. */
  side?: ReactNode;
  className?: string;
  children: ReactNode;
}

/** The frame of a screen that is a tool, as the files screen has it: a bar with the title and what
 *  can be done, a list at the left, and the content over the whole width. */
export function Tool({ title, lead, note, actions, parts, side, className = "", children }: Props) {
  const main = useRef<HTMLDivElement>(null);
  const [at, setAt] = useState(parts?.[0]?.id);

  const part = (id: string) => main.current?.querySelector<HTMLElement>(`[data-part="${id}"]`);
  /** The part whose top went by last; the last one once there is nothing more to scroll. */
  const follow = useCallback(() => {
    const box = main.current;
    if (!box || !parts) return;
    const top = box.getBoundingClientRect().top + (parseFloat(getComputedStyle(box).scrollPaddingTop) || 0) + 24;
    const ended = box.scrollTop > 0 && box.scrollTop + box.clientHeight >= box.scrollHeight - 1;
    const passed = parts.filter(({ id }) => (part(id)?.getBoundingClientRect().top ?? Infinity) <= top);
    setAt((ended ? parts : passed).at(-1)?.id ?? parts[0]?.id);
  }, [parts]);

  return (
    <div className={`tool ${className}`}>
      <header className="tool-bar" ref={barHeight}>
        {lead}
        <h1>{title}</h1>
        {note && <div className="tool-note ellipsis">{note}</div>}
        {actions && <div className="tool-actions">{actions}</div>}
      </header>
      <div className="tool-body">
        {parts && (
          <nav className="tool-side" aria-label={title}>
            {parts.map(({ id, label, icon }) => (
              <button
                key={id}
                type="button"
                className={id === at ? "sb-item active" : "sb-item"}
                aria-current={id === at || undefined}
                onClick={() => {
                  part(id)?.scrollIntoView();
                  setAt(id);
                }}
              >
                {icon}
                <span className="ellipsis">{label}</span>
              </button>
            ))}
          </nav>
        )}
        {side && (
          <nav className="tool-side" aria-label={title}>
            {side}
          </nav>
        )}
        <div className="tool-main" ref={main} onScroll={parts && follow}>
          {children}
        </div>
      </div>
    </div>
  );
}
