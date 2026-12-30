import {
  useEffect,
  useMemo,
  useRef,
  useState,
  type DragEvent,
  type MouseEvent,
  type PointerEvent as ReactPointerEvent,
} from "react";
import { useVirtualizer } from "@tanstack/react-virtual";
import { keyed } from "../api";
import { strings } from "../strings";
import { contentUrl, fileKindLabel, fileSize, formatMode, formatModified, isImageName } from "./format";
import { FileTypeIcon, Icon } from "./icons";
import {
  entryKey,
  entryPath,
  safeDisplayName,
  type ColumnWidths,
  type FileEntry,
  type SortDir,
  type SortField,
  type ViewMode,
} from "./types";

const t = strings.files;

export interface FileListProps {
  dirPath: string;
  entries: FileEntry[];
  view: ViewMode;
  isPhone: boolean;
  isTouch: boolean;
  selectMode: boolean;
  sortField: SortField;
  sortDir: SortDir;
  columns: ColumnWidths;
  selected: Set<string>;
  focusedKey: string | null;
  cutPaths: Set<string>;
  renamingKey: string | null;
  onSortChange: (field: SortField) => void;
  onColumnsChange: (cols: ColumnWidths) => void;
  onRowClick: (entry: FileEntry, index: number, e: MouseEvent, pointerType: string) => void;
  onRowDoubleClick: (entry: FileEntry) => void;
  onRowContextMenu: (entry: FileEntry, x: number, y: number) => void;
  onRowLongPress: (entry: FileEntry) => void;
  onEmptyContextMenu: (x: number, y: number) => void;
  onMarqueeSelect: (keys: Set<string>) => void;
  onCommitRename: (entry: FileEntry, newName: string) => void;
  onCancelRename: () => void;
  onRowDragStart: (entry: FileEntry, e: DragEvent) => void;
  onRowDragEnd?: () => void;
  onFolderDrop: (folderEntry: FileEntry, e: DragEvent) => void;
  draggingPaths?: Set<string>;
  scrollRef?: React.RefObject<HTMLDivElement | null>;
}

const LONG_PRESS_MS = 480;
const LONG_PRESS_SLOP = 10;

export function FileList(props: FileListProps) {
  const {
    dirPath,
    entries,
    view,
    isPhone,
    isTouch,
    selectMode,
    sortField,
    sortDir,
    columns,
    selected,
    focusedKey,
    cutPaths,
    renamingKey,
    onSortChange,
    onColumnsChange,
    onRowClick,
    onRowDoubleClick,
    onRowContextMenu,
    onRowLongPress,
    onEmptyContextMenu,
    onMarqueeSelect,
    onCommitRename,
    onCancelRename,
    onRowDragStart,
    onRowDragEnd,
    onFolderDrop,
    draggingPaths,
    scrollRef: externalScrollRef,
  } = props;

  function canAcceptDrop(folderFullPath: string, e: DragEvent): boolean {
    const types = e.dataTransfer.types;
    const isInternal = types.includes("application/x-labdeck-paths");
    const isExternal = types.includes("Files");
    if (!isInternal && !isExternal) return false;
    if (isInternal && draggingPaths?.has(folderFullPath)) return false;
    return true;
  }

  const internalScrollRef = useRef<HTMLDivElement>(null);
  const scrollRef = externalScrollRef ?? internalScrollRef;
  const [containerWidth, setContainerWidth] = useState(960);
  const [dropFolderKey, setDropFolderKey] = useState<string | null>(null);
  const [renameDraft, setRenameDraft] = useState("");
  const renameInputRef = useRef<HTMLInputElement>(null);

  // Marquee drag box state (desktop mouse drag on blank space)
  const [marquee, setMarquee] = useState<{ x0: number; y0: number; x1: number; y1: number } | null>(null);

  // Track container width for responsive columns and grid tile count
  useEffect(() => {
    const el = scrollRef.current;
    if (!el || typeof ResizeObserver === "undefined") return;
    const update = () => {
      const w = el.clientWidth;
      if (w > 0) setContainerWidth(w);
    };
    update();
    const ro = new ResizeObserver(update);
    ro.observe(el);
    return () => ro.disconnect();
  }, [scrollRef]);

  // Focus & select stem of filename when entering inline rename
  useEffect(() => {
    if (!renamingKey) return;
    const entry = entries.find((e) => entryKey(e) === renamingKey);
    if (!entry) return;
    setRenameDraft(entry.name);
    requestAnimationFrame(() => {
      const input = renameInputRef.current;
      if (!input) return;
      input.focus();
      const dot = entry.kind === "file" ? entry.name.lastIndexOf(".") : -1;
      input.setSelectionRange(0, dot > 0 ? dot : entry.name.length);
    });
    // Not at a change of the list: the name being typed would be lost.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [renamingKey]);

  // Column visibility based on available width
  const showPerms = !isPhone && containerWidth >= 760;
  const showKind = !isPhone && containerWidth >= 600;
  const showModified = !isPhone && containerWidth >= 460;
  const showSize = !isPhone;

  // Row height: 52px on phone (>=44px touch targets), 44px on touch tablet, 38px on desktop
  const listRowHeight = isPhone ? 52 : isTouch ? 44 : 38;
  const gridCols = useMemo(() => {
    const tileMin = isPhone ? 108 : 138;
    return Math.max(2, Math.floor((containerWidth - 24) / tileMin));
  }, [containerWidth, isPhone]);
  const gridRowHeight = isPhone ? 132 : 148;
  const gridRowCount = Math.ceil(entries.length / gridCols);

  const rowVirtualizer = useVirtualizer({
    count: view === "list" ? entries.length : gridRowCount,
    getScrollElement: () => scrollRef.current,
    estimateSize: () => (view === "list" ? listRowHeight : gridRowHeight),
    overscan: 12,
  });

  // Ensure focused item stays scrolled into view on keyboard nav
  useEffect(() => {
    if (!focusedKey) return;
    const idx = entries.findIndex((e) => entryKey(e) === focusedKey);
    if (idx < 0) return;
    const rowIdx = view === "list" ? idx : Math.floor(idx / gridCols);
    rowVirtualizer.scrollToIndex(rowIdx, { align: "auto" });
    // Not at a change of the list: the reader may have scrolled on.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [focusedKey, view, gridCols, sortField, sortDir, rowVirtualizer]);

  // Column resize drag handler
  function startResize(col: keyof ColumnWidths, e: ReactPointerEvent) {
    e.preventDefault();
    e.stopPropagation();
    const startX = e.clientX;
    const startW = columns[col];
    const onMove = (ev: PointerEvent) => {
      // Columns sit on the right side: dragging left makes the column wider, right makes it narrower
      const next = Math.max(64, Math.min(260, Math.round(startW - (ev.clientX - startX))));
      onColumnsChange({ ...columns, [col]: next });
    };
    const onUp = () => {
      window.removeEventListener("pointermove", onMove);
      window.removeEventListener("pointerup", onUp);
    };
    window.addEventListener("pointermove", onMove);
    window.addEventListener("pointerup", onUp);
  }

  // Long press detection for touch devices + actual pointer type tracking (touch vs mouse/trackpad)
  const lpTimer = useRef<ReturnType<typeof setTimeout> | null>(null);
  const lpStart = useRef({ x: 0, y: 0 });
  const lpFired = useRef(false);
  const lastPointerType = useRef<string>("mouse");
  const cancelLp = () => {
    if (lpTimer.current) clearTimeout(lpTimer.current);
    lpTimer.current = null;
  };

  function pointerHandlers(entry: FileEntry) {
    return {
      onPointerDown(e: ReactPointerEvent) {
        lastPointerType.current = e.pointerType || "mouse";
        if (e.pointerType !== "touch") return;
        lpFired.current = false;
        lpStart.current = { x: e.clientX, y: e.clientY };
        cancelLp();
        lpTimer.current = setTimeout(() => {
          lpFired.current = true;
          onRowLongPress(entry);
        }, LONG_PRESS_MS);
      },
      onPointerMove(e: ReactPointerEvent) {
        if (e.pointerType !== "touch") return;
        if (Math.hypot(e.clientX - lpStart.current.x, e.clientY - lpStart.current.y) > LONG_PRESS_SLOP) cancelLp();
      },
      onPointerUp: cancelLp,
      onPointerCancel: cancelLp,
    };
  }

  // Marquee selection on empty canvas mouse-down
  function handleCanvasMouseDown(e: MouseEvent<HTMLDivElement>) {
    if (e.button !== 0 || isPhone) return;
    const target = e.target as HTMLElement;
    if (target.closest("[data-testid='file-row']") || target.closest(".files-cols") || target.closest("input, button")) {
      return;
    }
    const scroller = scrollRef.current;
    if (!scroller) return;
    const rect = scroller.getBoundingClientRect();
    // The scrollbar: what is chosen stays.
    if (e.clientX >= rect.left + scroller.clientWidth || e.clientY >= rect.top + scroller.clientHeight) return;
    const x0 = e.clientX - rect.left + scroller.scrollLeft;
    const y0 = e.clientY - rect.top + scroller.scrollTop;
    let moved = false;

    const onMove = (ev: globalThis.MouseEvent) => {
      const x1 = ev.clientX - rect.left + scroller.scrollLeft;
      const y1 = ev.clientY - rect.top + scroller.scrollTop;
      if (!moved && Math.hypot(x1 - x0, y1 - y0) < 6) return;
      moved = true;
      setMarquee({ x0, y0, x1, y1 });
      const left = Math.min(x0, x1);
      const right = Math.max(x0, x1);
      const top = Math.min(y0, y1);
      const bottom = Math.max(y0, y1);
      const picked = new Set<string>();
      const nodes = scroller.querySelectorAll<HTMLElement>("[data-testid='file-row']");
      nodes.forEach((node) => {
        const nr = node.getBoundingClientRect();
        const nl = nr.left - rect.left + scroller.scrollLeft;
        const nt = nr.top - rect.top + scroller.scrollTop;
        const nRight = nl + nr.width;
        const nBottom = nt + nr.height;
        if (nl < right && nRight > left && nt < bottom && nBottom > top) {
          const k = node.dataset.entryKey;
          if (k) picked.add(k);
        }
      });
      onMarqueeSelect(picked);
    };
    const onUp = () => {
      window.removeEventListener("mousemove", onMove);
      window.removeEventListener("mouseup", onUp);
      if (!moved) onMarqueeSelect(new Set());
      setMarquee(null);
    };
    window.addEventListener("mousemove", onMove);
    window.addEventListener("mouseup", onUp);
  }

  const sortArrow = (field: SortField) =>
    sortField === field ? <span className="sort-arrow" aria-hidden="true">{sortDir === "asc" ? "▲" : "▼"}</span> : null;

  const colStyle = {
    "--col-size": `${columns.size}px`,
    "--col-modified": `${columns.modified}px`,
    "--col-kind": `${columns.kind}px`,
    "--col-perms": `${columns.permissions}px`,
  } as React.CSSProperties;

  const renderInlineName = (entry: FileEntry, key: string) => {
    if (renamingKey === key) {
      return (
        <input
          ref={renameInputRef}
          type="text"
          className="rename-input"
          aria-label={t.rename}
          value={renameDraft}
          onClick={(e) => e.stopPropagation()}
          onDoubleClick={(e) => e.stopPropagation()}
          onChange={(e) => setRenameDraft(e.target.value)}
          onBlur={() => {
            const trimmed = renameDraft.trim();
            if (trimmed && trimmed !== entry.name) onCommitRename(entry, trimmed);
            else onCancelRename();
          }}
          onKeyDown={(e) => {
            e.stopPropagation();
            if (e.key === "Enter") {
              e.preventDefault();
              const trimmed = renameDraft.trim();
              if (trimmed && trimmed !== entry.name) onCommitRename(entry, trimmed);
              else onCancelRename();
            } else if (e.key === "Escape") {
              e.preventDefault();
              onCancelRename();
            }
          }}
        />
      );
    }
    return <span className="file-name ellipsis">{safeDisplayName(entry.name)}</span>;
  };

  return (
    <div
      ref={scrollRef}
      className={`files-canvas ${view}`}
      style={colStyle}
      role={view === "list" ? "grid" : "listbox"}
      aria-label={t.title}
      aria-multiselectable="true"
      onMouseDown={handleCanvasMouseDown}
      onContextMenu={(e) => {
        if ((e.target as HTMLElement).closest("[data-testid='file-row']")) return;
        e.preventDefault();
        onEmptyContextMenu(e.clientX, e.clientY);
      }}
    >
      {view === "list" && !isPhone && (
        <div className="files-cols" role="row">
          <div className="col-head col-name" role="columnheader" aria-sort={sortField === "name" ? (sortDir === "asc" ? "ascending" : "descending") : "none"}>
            <button type="button" className="col-sort" onClick={() => onSortChange("name")}>
              <span>{t.colName}</span>
              {sortArrow("name")}
            </button>
          </div>
          {showSize && (
            <div className="col-head col-size" role="columnheader" aria-sort={sortField === "size" ? (sortDir === "asc" ? "ascending" : "descending") : "none"}>
              <div
                className="col-resizer"
                role="separator"
                aria-orientation="vertical"
                aria-label={t.resizeColumn(t.colSize)}
                onPointerDown={(e) => startResize("size", e)}
              />
              <button type="button" className="col-sort right" onClick={() => onSortChange("size")}>
                <span>{t.colSize}</span>
                {sortArrow("size")}
              </button>
            </div>
          )}
          {showModified && (
            <div className="col-head col-modified" role="columnheader" aria-sort={sortField === "modified" ? (sortDir === "asc" ? "ascending" : "descending") : "none"}>
              <div
                className="col-resizer"
                role="separator"
                aria-orientation="vertical"
                aria-label={t.resizeColumn(t.colModified)}
                onPointerDown={(e) => startResize("modified", e)}
              />
              <button type="button" className="col-sort" onClick={() => onSortChange("modified")}>
                <span>{t.colModified}</span>
                {sortArrow("modified")}
              </button>
            </div>
          )}
          {showKind && (
            <div className="col-head col-kind" role="columnheader" aria-sort={sortField === "kind" ? (sortDir === "asc" ? "ascending" : "descending") : "none"}>
              <div
                className="col-resizer"
                role="separator"
                aria-orientation="vertical"
                aria-label={t.resizeColumn(t.colKind)}
                onPointerDown={(e) => startResize("kind", e)}
              />
              <button type="button" className="col-sort" onClick={() => onSortChange("kind")}>
                <span>{t.colKind}</span>
                {sortArrow("kind")}
              </button>
            </div>
          )}
          {showPerms && (
            <div className="col-head col-perms" role="columnheader" aria-sort={sortField === "permissions" ? (sortDir === "asc" ? "ascending" : "descending") : "none"}>
              <div
                className="col-resizer"
                role="separator"
                aria-orientation="vertical"
                aria-label={t.resizeColumn(t.colPermissions)}
                onPointerDown={(e) => startResize("permissions", e)}
              />
              <button type="button" className="col-sort" onClick={() => onSortChange("permissions")}>
                <span>{t.colPermissions}</span>
                {sortArrow("permissions")}
              </button>
            </div>
          )}
        </div>
      )}

      {entries.length === 0 ? (
        <p className="empty-note">{t.empty}</p>
      ) : (
        <div
          className="files-virtual"
          style={{ height: `${rowVirtualizer.getTotalSize()}px`, position: "relative" }}
        >
          {rowVirtualizer.getVirtualItems().map((vRow) => {
            if (view === "list") {
              const entry = entries[vRow.index];
              const key = entryKey(entry);
              const fullPath = entryPath(dirPath, entry);
              const isSelected = selected.has(key);
              const isFocused = focusedKey === key;
              const isCut = cutPaths.has(fullPath);
              const isDrop = dropFolderKey === key;

              const rowVoiceOver =
                entry.kind === "file"
                  ? `${safeDisplayName(entry.name)}, ${fileKindLabel(entry)}, ${fileSize(entry.size)}`
                  : `${safeDisplayName(entry.name)}, ${fileKindLabel(entry)}`;

              return (
                <div
                  key={key}
                  data-testid="file-row"
                  data-entry-key={key}
                  data-selected={isSelected ? "true" : undefined}
                  role="row"
                  aria-label={rowVoiceOver}
                  aria-selected={isSelected}
                  tabIndex={isFocused ? 0 : -1}
                  draggable={!isPhone && renamingKey !== key}
                  className={`file-row${isSelected ? " selected" : ""}${isFocused ? " focused" : ""}${isCut ? " cut" : ""}${isDrop ? " drop-over" : ""}${entry.hidden ? " is-hidden" : ""}${entry.kind === "other" ? " is-other" : ""}`}
                  style={{
                    position: "absolute",
                    top: 0,
                    left: 0,
                    width: "100%",
                    height: `${vRow.size}px`,
                    transform: `translateY(${vRow.start}px)`,
                  }}
                  onClick={(e) => {
                    if (lpFired.current) {
                      lpFired.current = false;
                      return;
                    }
                    onRowClick(entry, vRow.index, e, lastPointerType.current);
                  }}
                  onDoubleClick={() => {
                    if (renamingKey !== key) onRowDoubleClick(entry);
                  }}
                  onContextMenu={(e) => {
                    e.preventDefault();
                    e.stopPropagation();
                    onRowContextMenu(entry, e.clientX, e.clientY);
                  }}
                  onDragStart={(e) => onRowDragStart(entry, e)}
                  onDragEnd={() => {
                    setDropFolderKey(null);
                    onRowDragEnd?.();
                  }}
                  onDragOver={(e) => {
                    if (entry.kind !== "dir" || !canAcceptDrop(fullPath, e)) return;
                    e.preventDefault();
                    e.stopPropagation();
                    e.dataTransfer.dropEffect = e.dataTransfer.types.includes("Files") ? "copy" : "move";
                    setDropFolderKey(key);
                  }}
                  onDragLeave={() => setDropFolderKey((cur) => (cur === key ? null : cur))}
                  onDrop={(e) => {
                    if (entry.kind !== "dir" || !canAcceptDrop(fullPath, e)) return;
                    e.preventDefault();
                    e.stopPropagation();
                    setDropFolderKey(null);
                    onFolderDrop(entry, e);
                  }}
                  {...pointerHandlers(entry)}
                >
                  <div className="cell col-name" role="gridcell">
                    {isPhone && selectMode && (
                      <span className={`row-check${isSelected ? " checked" : ""}`} aria-hidden="true">
                        {isSelected ? "✓" : ""}
                      </span>
                    )}
                    <FileTypeIcon entry={entry} size={isPhone ? 22 : 18} />
                    {renderInlineName(entry, key)}
                    {isPhone && (
                      <span className="phone-meta num">
                        {entry.kind === "file" ? fileSize(entry.size) : ""}
                      </span>
                    )}
                    {isPhone && !selectMode && (
                      <button
                        type="button"
                        className="phone-row-more"
                        aria-label={`${safeDisplayName(entry.name)} ${t.moreActions}`}
                        onClick={(e) => {
                          e.stopPropagation();
                          onRowContextMenu(entry, 0, 0);
                        }}
                      >
                        <Icon.more />
                      </button>
                    )}
                  </div>
                  {showSize && (
                    <div className="cell col-size num" role="gridcell">
                      {entry.kind === "file" ? fileSize(entry.size) : "—"}
                    </div>
                  )}
                  {showModified && (
                    <div className="cell col-modified num" role="gridcell">
                      {formatModified(entry.modified)}
                    </div>
                  )}
                  {showKind && (
                    <div className="cell col-kind ellipsis" role="gridcell">
                      {fileKindLabel(entry)}
                    </div>
                  )}
                  {showPerms && (
                    <div className="cell col-perms num" role="gridcell">
                      {formatMode(entry.mode)}
                    </div>
                  )}
                </div>
              );
            }

            // Grid view row containing up to `gridCols` tiles
            const startIdx = vRow.index * gridCols;
            const slice = entries.slice(startIdx, startIdx + gridCols);
            return (
              <div
                key={`g-${vRow.index}`}
                className="grid-row"
                style={{
                  position: "absolute",
                  top: 0,
                  left: 0,
                  width: "100%",
                  height: `${vRow.size}px`,
                  transform: `translateY(${vRow.start}px)`,
                  gridTemplateColumns: `repeat(${gridCols}, minmax(0, 1fr))`,
                }}
              >
                {slice.map((entry, offset) => {
                  const idx = startIdx + offset;
                  const key = entryKey(entry);
                  const fullPath = entryPath(dirPath, entry);
                  const isSelected = selected.has(key);
                  const isFocused = focusedKey === key;
                  const isCut = cutPaths.has(fullPath);
                  const isDrop = dropFolderKey === key;
                  const thumb = entry.kind === "file" && isImageName(entry.name) ? keyed(contentUrl(fullPath)) : null;

                  const cardVoiceOver =
                    entry.kind === "file"
                      ? `${safeDisplayName(entry.name)}, ${fileKindLabel(entry)}, ${fileSize(entry.size)}`
                      : `${safeDisplayName(entry.name)}, ${fileKindLabel(entry)}`;

                  return (
                    <div
                      key={key}
                      data-testid="file-row"
                      data-entry-key={key}
                      data-selected={isSelected ? "true" : undefined}
                      role="option"
                      aria-label={cardVoiceOver}
                      aria-selected={isSelected}
                      tabIndex={isFocused ? 0 : -1}
                      draggable={!isPhone && renamingKey !== key}
                      className={`grid-card${isSelected ? " selected" : ""}${isFocused ? " focused" : ""}${isCut ? " cut" : ""}${isDrop ? " drop-over" : ""}${entry.hidden ? " is-hidden" : ""}`}
                      onClick={(e) => {
                        if (lpFired.current) {
                          lpFired.current = false;
                          return;
                        }
                        onRowClick(entry, idx, e, lastPointerType.current);
                      }}
                      onDoubleClick={() => {
                        if (renamingKey !== key) onRowDoubleClick(entry);
                      }}
                      onContextMenu={(e) => {
                        e.preventDefault();
                        e.stopPropagation();
                        onRowContextMenu(entry, e.clientX, e.clientY);
                      }}
                      onDragStart={(e) => onRowDragStart(entry, e)}
                      onDragEnd={() => {
                        setDropFolderKey(null);
                        onRowDragEnd?.();
                      }}
                      onDragOver={(e) => {
                        if (entry.kind !== "dir" || !canAcceptDrop(fullPath, e)) return;
                        e.preventDefault();
                        e.stopPropagation();
                        e.dataTransfer.dropEffect = e.dataTransfer.types.includes("Files") ? "copy" : "move";
                        setDropFolderKey(key);
                      }}
                      onDragLeave={() => setDropFolderKey((cur) => (cur === key ? null : cur))}
                      onDrop={(e) => {
                        if (entry.kind !== "dir" || !canAcceptDrop(fullPath, e)) return;
                        e.preventDefault();
                        e.stopPropagation();
                        setDropFolderKey(null);
                        onFolderDrop(entry, e);
                      }}
                      {...pointerHandlers(entry)}
                    >
                      <div className="grid-thumb">
                        {thumb ? (
                          <img src={thumb} alt="" loading="lazy" decoding="async" />
                        ) : (
                          <FileTypeIcon entry={entry} size={40} />
                        )}
                      </div>
                      <div className="grid-label">{renderInlineName(entry, key)}</div>
                    </div>
                  );
                })}
              </div>
            );
          })}
        </div>
      )}

      {marquee && (
        <div
          className="files-marquee"
          aria-hidden="true"
          style={{
            left: `${Math.min(marquee.x0, marquee.x1)}px`,
            top: `${Math.min(marquee.y0, marquee.y1)}px`,
            width: `${Math.abs(marquee.x1 - marquee.x0)}px`,
            height: `${Math.abs(marquee.y1 - marquee.y0)}px`,
          }}
        />
      )}
    </div>
  );
}
