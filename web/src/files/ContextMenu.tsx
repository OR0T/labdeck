import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { strings } from "../strings";
import { ActionSheet } from "../ui/Dialog";
import { putAway } from "../shell/seen";

export interface MenuItem {
  id: string;
  label: string;
  shortcut?: string;
  danger?: boolean;
  disabled?: boolean;
  dividerBefore?: boolean;
  onSelect: () => void;
}

export interface ContextMenuProps {
  x: number;
  y: number;
  items: MenuItem[];
  isPhone: boolean;
  onClose: () => void;
}

export function ContextMenu({ x, y, items, isPhone, onClose }: ContextMenuProps) {
  const menuRef = useRef<HTMLDivElement>(null);
  const [pos, setPos] = useState({ left: x, top: y });

  useLayoutEffect(() => {
    if (isPhone || !menuRef.current) return;
    const rect = menuRef.current.getBoundingClientRect();
    const pad = 8;
    const left = Math.max(pad, Math.min(x, window.innerWidth - rect.width - pad));
    const top = Math.max(pad, Math.min(y, window.innerHeight - rect.height - pad));
    setPos({ left, top });
  }, [x, y, isPhone, items.length]);

  useEffect(() => {
    if (isPhone) return;
    const onKey = (e: KeyboardEvent) => {
      if (putAway(menuRef.current)) return;
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopPropagation();
        onClose();
        return;
      }
      const buttons = [...(menuRef.current?.querySelectorAll<HTMLButtonElement>("button:not(:disabled)") ?? [])];
      if (buttons.length === 0) return;
      const cur = buttons.indexOf(document.activeElement as HTMLButtonElement);
      if (e.key === "ArrowDown") {
        e.preventDefault();
        buttons[(cur + 1 + buttons.length) % buttons.length].focus();
      } else if (e.key === "ArrowUp") {
        e.preventDefault();
        buttons[(cur - 1 + buttons.length) % buttons.length].focus();
      }
    };
    const onDown = (e: MouseEvent) => {
      if (menuRef.current && !menuRef.current.contains(e.target as Node)) onClose();
    };
    window.addEventListener("keydown", onKey, true);
    window.addEventListener("mousedown", onDown, true);
    return () => {
      window.removeEventListener("keydown", onKey, true);
      window.removeEventListener("mousedown", onDown, true);
    };
  }, [isPhone, onClose]);

  if (isPhone) {
    return (
      <ActionSheet label={strings.files.contextMenu} onClose={onClose}>
        {items.map((item) => (
          <button
            key={item.id}
            type="button"
            className={`sheet-btn${item.danger ? " danger" : ""}`}
            disabled={item.disabled}
            onClick={() => {
              onClose();
              item.onSelect();
            }}
          >
            {item.label}
          </button>
        ))}
        <button type="button" className="sheet-btn muted" onClick={onClose}>
          {strings.common.cancel}
        </button>
      </ActionSheet>
    );
  }

  return (
    <div
      ref={menuRef}
      className="files-ctxmenu"
      role="menu"
      aria-label={strings.files.contextMenu}
      style={{ left: `${pos.left}px`, top: `${pos.top}px` }}
    >
      {items.map((item) => (
        <div key={item.id}>
          {item.dividerBefore && <div className="ctx-divider" role="separator" />}
          <button
            type="button"
            role="menuitem"
            className={`ctx-item${item.danger ? " danger" : ""}`}
            disabled={item.disabled}
            onClick={() => {
              onClose();
              item.onSelect();
            }}
          >
            <span>{item.label}</span>
            {item.shortcut && <kbd className="ctx-kbd num">{item.shortcut}</kbd>}
          </button>
        </div>
      ))}
    </div>
  );
}
