import { useEffect, useRef, type ReactNode } from "react";
import { putAway } from "../shell/seen";
import "./dialog.css";

/** A box in the middle of the screen that must be answered or dismissed. */
export function Dialog({ title, onClose, children }: { title: string; onClose: () => void; children: ReactNode }) {
  const veil = useRef<HTMLDivElement>(null);
  /** The press began beside the box: text marked in it may be let go of out there. */
  const beside = useRef(false);
  useEffect(() => {
    const key = (event: KeyboardEvent) => {
      // In a window put away or on another desktop, the key is meant for what is shown.
      if (event.key === "Escape" && !putAway(veil.current)) onClose();
    };
    window.addEventListener("keydown", key);
    return () => window.removeEventListener("keydown", key);
  }, [onClose]);
  return (
    <div ref={veil} className="veil" onMouseDown={(e) => (beside.current = e.target === e.currentTarget)} onClick={() => beside.current && onClose()}>
      <div className="dialog" role="dialog" aria-modal="true" aria-label={title} onClick={(e) => e.stopPropagation()}>
        <h2>{title}</h2>
        {children}
      </div>
    </div>
  );
}

/** A short list of actions that slides up from the bottom. */
export function ActionSheet({ label, onClose, children }: { label: string; onClose: () => void; children: ReactNode }) {
  return (
    <div className="veil bottom" onClick={onClose}>
      <div className="sheet" role="group" aria-label={label} onClick={(e) => e.stopPropagation()}>
        {children}
      </div>
    </div>
  );
}
