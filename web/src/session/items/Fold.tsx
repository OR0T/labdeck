import { createContext, useContext, useState, type ReactNode } from "react";

/**
 * Which folded items are open, by item id. The list only keeps the rows near
 * the screen alive, so this outlives a row that scrolls away and comes back.
 */
export const FoldContext = createContext<Map<string, boolean> | null>(null);

export function useFold(id: string | undefined): [boolean, () => void] {
  const store = useContext(FoldContext);
  const [open, setOpen] = useState(() => (id && store?.get(id)) || false);
  return [
    open,
    () => {
      if (id) store?.set(id, !open);
      setOpen(!open);
    },
  ];
}

export function FoldButton({ open, onToggle, label, children }: { open: boolean; onToggle: () => void; label?: string; children: ReactNode }) {
  return (
    <button className="fold" aria-expanded={open} aria-label={label} onClick={onToggle}>
      <span className="fold-mark" aria-hidden="true">
        {open ? "▾" : "▸"}
      </span>
      {children}
    </button>
  );
}
