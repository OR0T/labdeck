import { useState, type DragEvent } from "react";
import { strings } from "../strings";
import { baseName } from "./format";
import { Icon } from "./icons";
import type { Bookmark } from "./types";

const t = strings.files;

export interface SidebarProps {
  homePath: string;
  currentPath: string;
  inTrash: boolean;
  trashCount: number;
  bookmarks: Bookmark[];
  recent: string[];
  onNavigate: (path: string) => void;
  onOpenTrash: () => void;
  onAddBookmark: () => void;
  onRemoveBookmark: (path: string) => void;
  onDropToPath?: (destPath: string, event: DragEvent) => void;
  onDropToTrash?: (event: DragEvent) => void;
}

export function Sidebar({
  homePath,
  currentPath,
  inTrash,
  trashCount,
  bookmarks,
  recent,
  onNavigate,
  onOpenTrash,
  onAddBookmark,
  onRemoveBookmark,
  onDropToPath,
  onDropToTrash,
}: SidebarProps) {
  const [dropTarget, setDropTarget] = useState<string | null>(null);
  const alreadyBookmarked = !inTrash && bookmarks.some((b) => b.path === currentPath);

  const dropHandlers = (target: string, handler?: (e: DragEvent) => void, destPath?: string) =>
    handler
      ? {
          onDragOver: (e: DragEvent) => {
            const types = e.dataTransfer.types;
            const isInternal = types.includes("application/x-labdeck-paths");
            const isExternal = types.includes("Files");
            if (!isInternal && !isExternal) return;
            if (isInternal && destPath && destPath === currentPath) return;
            if (target === "__trash__" && !isInternal) return;
            e.preventDefault();
            e.dataTransfer.dropEffect = isExternal ? "copy" : "move";
            setDropTarget(target);
          },
          onDragLeave: () => setDropTarget((cur) => (cur === target ? null : cur)),
          onDrop: (e: DragEvent) => {
            e.preventDefault();
            setDropTarget(null);
            handler(e);
          },
        }
      : {};

  return (
    <aside className="files-sidebar" aria-label={t.sidebar}>
      <section className="sb-section">
        <h2 className="sb-heading">{t.places}</h2>
        <button
          type="button"
          className={`sb-item${!inTrash && currentPath === homePath ? " active" : ""}${dropTarget === "__home__" ? " drop-over" : ""}`}
          onClick={() => onNavigate(homePath)}
          {...dropHandlers("__home__", onDropToPath ? (e) => onDropToPath(homePath, e) : undefined, homePath)}
        >
          <Icon.home />
          <span className="ellipsis">{t.home}</span>
        </button>
        <button
          type="button"
          className={`sb-item${inTrash ? " active" : ""}${dropTarget === "__trash__" ? " drop-over" : ""}`}
          onClick={onOpenTrash}
          {...dropHandlers("__trash__", onDropToTrash)}
        >
          <Icon.trash />
          <span className="ellipsis">{t.trash}</span>
          {trashCount > 0 && <span className="sb-badge num">{trashCount}</span>}
        </button>
      </section>

      <section className="sb-section">
        <div className="sb-heading-row">
          <h2 className="sb-heading">{t.bookmarks}</h2>
          {!inTrash && (
            <button
              type="button"
              className="sb-add"
              aria-label={t.addBookmark}
              title={t.addBookmark}
              disabled={alreadyBookmarked}
              onClick={onAddBookmark}
            >
              <Icon.plus />
            </button>
          )}
        </div>
        {bookmarks.length === 0 ? (
          <p className="sb-empty">{t.noBookmarks}</p>
        ) : (
          bookmarks.map((bm) => (
            <div
              key={bm.path}
              className={`sb-item-row${!inTrash && currentPath === bm.path ? " active" : ""}${dropTarget === bm.path ? " drop-over" : ""}`}
              {...dropHandlers(bm.path, onDropToPath ? (e) => onDropToPath(bm.path, e) : undefined, bm.path)}
            >
              <button type="button" className="sb-item-main" title={bm.path} onClick={() => onNavigate(bm.path)}>
                <Icon.star />
                <span className="ellipsis">{bm.label}</span>
              </button>
              <button
                type="button"
                className="sb-remove"
                aria-label={`${t.removeBookmark}: ${bm.label}`}
                onClick={() => onRemoveBookmark(bm.path)}
              >
                <Icon.close />
              </button>
            </div>
          ))
        )}
      </section>

      <section className="sb-section">
        <h2 className="sb-heading">{t.recent}</h2>
        {recent.length === 0 ? (
          <p className="sb-empty">{t.noRecent}</p>
        ) : (
          recent.map((folder) => (
            <button
              key={folder}
              type="button"
              className={`sb-item${!inTrash && currentPath === folder ? " active" : ""}${dropTarget === `r:${folder}` ? " drop-over" : ""}`}
              title={folder}
              onClick={() => onNavigate(folder)}
              {...dropHandlers(`r:${folder}`, onDropToPath ? (e) => onDropToPath(folder, e) : undefined, folder)}
            >
              <Icon.clock />
              <span className="ellipsis">{baseName(folder) || "/"}</span>
            </button>
          ))
        )}
      </section>
    </aside>
  );
}
