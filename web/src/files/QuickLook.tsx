import { useCallback, useEffect, useRef, useState } from "react";
import { strings } from "../strings";
import { forgetDraft } from "./drafts";
import { FilePreviewBody, ZoomButtons } from "./FilePreviewBody";
import { viewAs } from "./format";
import { FileTypeIcon, Icon } from "./icons";
import { download, openInTab } from "./open";
import { entryPath, safeDisplayName, type FileEntry } from "./types";
import { putAway } from "../shell/seen";
import "./files.css";

const t = strings.files;

export interface QuickLookProps {
  dirPath: string;
  items: FileEntry[];
  index: number;
  onIndexChange: (nextIndex: number) => void;
  /** Opens it on a screen of its own; without it the file is only looked at. */
  onOpenFull?: (path: string) => void;
  onClose: () => void;
  onSaved: () => void;
}

export function QuickLook({
  dirPath,
  items,
  index,
  onIndexChange,
  onOpenFull,
  onClose,
  onSaved,
}: QuickLookProps) {
  const [zoom, setZoom] = useState(1);
  const [dirty, setDirty] = useState(false);

  const entry = items[index];
  const path = entry ? entryPath(dirPath, entry) : "";
  const kind = entry ? viewAs(entry.name) : "text";

  const tryClose = useCallback(() => {
    if (dirty && !window.confirm(t.unsavedConfirm)) return;
    forgetDraft(path);
    onClose();
  }, [dirty, path, onClose]);

  const step = useCallback(
    (delta: number) => {
      if (items.length <= 1) return;
      if (dirty && !window.confirm(t.unsavedConfirm)) return;
      forgetDraft(path);
      const next = (index + delta + items.length) % items.length;
      setZoom(1);
      onIndexChange(next);
    },
    [items.length, index, dirty, path, onIndexChange],
  );

  // Reloading or closing the page would lose the text as well.
  useEffect(() => {
    if (!dirty) return;
    const onBeforeUnload = (e: BeforeUnloadEvent) => {
      e.preventDefault();
      e.returnValue = "";
    };
    window.addEventListener("beforeunload", onBeforeUnload);
    return () => window.removeEventListener("beforeunload", onBeforeUnload);
  }, [dirty]);

  // A text picked by dragging may end outside: the browser calls that a click there.
  const pressedOutside = useRef(false);
  const root = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      // In a window put away or on another desktop, the key is meant for what is shown.
      if (putAway(root.current)) return;
      const target = e.target as HTMLElement | null;
      const inInput = target && (target.tagName === "TEXTAREA" || target.tagName === "INPUT");
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopPropagation();
        tryClose();
        return;
      }
      if (inInput) return;
      if (e.key === " ") {
        e.preventDefault();
        e.stopPropagation();
        tryClose();
      } else if (e.key.startsWith("Arrow") && (target?.tagName === "SELECT" || target?.closest?.(".gds-over, .slides, .tx-tree, .workbook, .arc-list, .npy-box, .nb-cells, .rep-body"))) {
        // What has the focus moves by the arrows itself.
        return;
      } else if (e.key === "ArrowLeft" || e.key === "ArrowUp") {
        e.preventDefault();
        e.stopPropagation();
        step(-1);
      } else if (e.key === "ArrowRight" || e.key === "ArrowDown") {
        e.preventDefault();
        e.stopPropagation();
        step(1);
      }
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [tryClose, step]);

  const closeBtnRef = useCallback((el: HTMLButtonElement | null) => {
    el?.focus();
  }, []);

  if (!entry) return null;

  return (
    <div
      ref={root}
      className="ql-backdrop"
      onMouseDown={(e) => {
        pressedOutside.current = e.target === e.currentTarget;
      }}
      onClick={() => {
        if (pressedOutside.current) tryClose();
      }}
    >
      <div
        className="ql-modal"
        role="dialog"
        aria-modal="true"
        aria-label={`${t.quickLook}: ${entry.name}`}
        onClick={(e) => e.stopPropagation()}
      >
        <header className="ql-head">
          <div className="ql-title">
            <FileTypeIcon entry={entry} size={20} />
            <h2 className="ellipsis">{safeDisplayName(entry.name)}</h2>
            {onOpenFull && (
              <span className="ql-counter num">
                {index + 1} / {items.length}
              </span>
            )}
          </div>
          <div className="ql-actions">
            {items.length > 1 && (
              <div className="tb-segmented">
                <button type="button" className="tb-seg" aria-label={t.prevItem} title={`${t.prevItem} (←)`} onClick={() => step(-1)}>
                  <Icon.chevronLeft />
                </button>
                <button type="button" className="tb-seg" aria-label={t.nextItem} title={`${t.nextItem} (→)`} onClick={() => step(1)}>
                  <Icon.chevronRight />
                </button>
              </div>
            )}
            {kind === "pdf" && <ZoomButtons zoom={zoom} onZoom={setZoom} />}
            {kind === "pdf" && (
              <button type="button" className="tb-btn" onClick={() => void openInTab(path)}>
                {t.newTab}
              </button>
            )}
            {onOpenFull && (
              <button type="button" className="tb-btn" onClick={() => onOpenFull(path)}>
                {t.open}
              </button>
            )}
            <button type="button" className="tb-btn" onClick={() => void download(path).catch(() => undefined)}>
              <Icon.download />
              <span>{t.download}</span>
            </button>
            <button ref={closeBtnRef} type="button" className="tb-btn icon" aria-label={t.closeQuickLook} onClick={tryClose}>
              <Icon.close />
            </button>
          </div>
        </header>
        <div className="ql-body">
          <FilePreviewBody path={path} zoom={zoom} onZoom={setZoom} onDirtyChange={setDirty} onSaved={onSaved} />
        </div>
      </div>
    </div>
  );
}
