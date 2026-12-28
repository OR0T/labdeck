import { useEffect, useLayoutEffect, useRef, useState, type ChangeEvent, type DragEvent, type FormEvent } from "react";
import { Link } from "react-router-dom";
import { strings } from "../strings";
import { crumbs, folderUrl } from "./format";
import { Icon } from "./icons";
import type { ViewMode } from "./types";

const t = strings.files;

export interface ToolbarProps {
  path: string;
  inTrash: boolean;
  canBack: boolean;
  canForward: boolean;
  canUp: boolean;
  view: ViewMode;
  showHidden: boolean;
  searchQuery: string;
  searching: boolean;
  canUndo: boolean;
  isPhone: boolean;
  isCompact: boolean;
  sidebarOpen: boolean;
  disabled: boolean;
  onBack: () => void;
  onForward: () => void;
  onUp: () => void;
  onNavigate: (path: string) => void;
  onToggleSidebar: () => void;
  onViewChange: (view: ViewMode) => void;
  onToggleHidden: () => void;
  onNewFolder: () => void;
  onUploadPick: (files: File[]) => void;
  onSearchChange: (q: string) => void;
  onSearchCancel: () => void;
  onUndo: () => void;
  onDropToPath?: (destPath: string, event: DragEvent) => void;
  pathEditTrigger?: number;
  searchFocusTrigger?: number;
}

export function Toolbar(props: ToolbarProps) {
  const {
    path,
    inTrash,
    canBack,
    canForward,
    canUp,
    view,
    showHidden,
    searchQuery,
    searching,
    canUndo,
    isPhone,
    isCompact,
    sidebarOpen,
    disabled,
    onBack,
    onForward,
    onUp,
    onNavigate,
    onToggleSidebar,
    onViewChange,
    onToggleHidden,
    onNewFolder,
    onUploadPick,
    onSearchChange,
    onSearchCancel,
    onUndo,
    onDropToPath,
    pathEditTrigger,
    searchFocusTrigger,
  } = props;

  const [editingPath, setEditingPath] = useState(false);
  const [draftPath, setDraftPath] = useState(path);
  const [dropCrumb, setDropCrumb] = useState<string | null>(null);
  const pathInputRef = useRef<HTMLInputElement>(null);
  const crumbsRef = useRef<HTMLElement>(null);
  const searchInputRef = useRef<HTMLInputElement>(null);
  const pickerRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    setDraftPath(path);
    setEditingPath(false);
  }, [path, inTrash]);

  // Keep the deepest (current) folder visible at the right end of the scrollable crumb bar.
  useLayoutEffect(() => {
    const scrollEnd = () => {
      const el = crumbsRef.current;
      if (el) el.scrollLeft = el.scrollWidth;
    };
    scrollEnd();
    const raf = requestAnimationFrame(scrollEnd);
    document.fonts?.ready.then(scrollEnd).catch(() => undefined);
    return () => cancelAnimationFrame(raf);
  }, [path, editingPath, inTrash]);

  useEffect(() => {
    if (pathEditTrigger && pathEditTrigger > 0) {
      setDraftPath(path);
      setEditingPath(true);
    }
    // Only when asked, not in every folder gone to after.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [pathEditTrigger]);

  useEffect(() => {
    if (editingPath) {
      requestAnimationFrame(() => {
        pathInputRef.current?.focus();
        pathInputRef.current?.select();
      });
    }
  }, [editingPath]);

  useEffect(() => {
    if (searchFocusTrigger && searchFocusTrigger > 0) {
      searchInputRef.current?.focus();
      searchInputRef.current?.select();
    }
  }, [searchFocusTrigger]);

  function submitPath(e: FormEvent) {
    e.preventDefault();
    const trimmed = draftPath.trim();
    setEditingPath(false);
    if (trimmed && trimmed.startsWith("/")) {
      onNavigate(trimmed);
    }
  }

  function handleFileInput(e: ChangeEvent<HTMLInputElement>) {
    const files = [...(e.target.files ?? [])];
    e.target.value = "";
    if (files.length > 0) onUploadPick(files);
  }

  const crumbList = crumbs(path);

  return (
    <header className="files-toolbar" aria-label={t.title}>
      <div className="files-toolbar-row">
        <div className="files-nav-group">
          {!isPhone && <h1 className="files-title">{t.title}</h1>}
          {(isPhone || isCompact) && (
            <button
              type="button"
              className="tb-btn icon"
              aria-label={t.places}
              aria-expanded={sidebarOpen}
              onClick={onToggleSidebar}
            >
              <Icon.sidebar />
            </button>
          )}
          <button
            type="button"
            className="tb-btn icon"
            aria-label={t.back}
            title={t.back}
            disabled={!canBack}
            onClick={onBack}
          >
            <Icon.back />
          </button>
          {!isPhone && (
            <button
              type="button"
              className="tb-btn icon"
              aria-label={t.forward}
              title={t.forward}
              disabled={!canForward}
              onClick={onForward}
            >
              <Icon.forward />
            </button>
          )}
          {!isPhone && (
            <button
              type="button"
              className="tb-btn icon"
              aria-label={t.up}
              title={t.up}
              disabled={!canUp || inTrash}
              onClick={onUp}
            >
              <Icon.up />
            </button>
          )}
        </div>

        <div
          className={`files-pathbar${editingPath ? " editing" : ""}`}
          onClick={(e) => {
            if (!editingPath && !inTrash && e.target === e.currentTarget) {
              setDraftPath(path);
              setEditingPath(true);
            }
          }}
        >
          {editingPath ? (
            <form className="files-path-form" onSubmit={submitPath}>
              <input
                ref={pathInputRef}
                type="text"
                className="files-path-input num"
                aria-label={t.pathInput}
                value={draftPath}
                onChange={(e) => setDraftPath(e.target.value)}
                onBlur={() => setEditingPath(false)}
                onKeyDown={(e) => {
                  if (e.key === "Escape") {
                    e.stopPropagation();
                    setEditingPath(false);
                  }
                }}
              />
            </form>
          ) : inTrash ? (
            <nav className="crumbs" aria-label={t.path}>
              <span className="crumb-current">{t.trash}</span>
            </nav>
          ) : (
            <>
              <nav ref={crumbsRef} className="crumbs num" aria-label={t.path}>
                {crumbList.map((crumb, index) => (
                  <span
                    key={crumb.path}
                    className={`crumb-seg${dropCrumb === crumb.path ? " drop-over" : ""}`}
                    onDragOver={(e) => {
                      if (!onDropToPath) return;
                      const types = e.dataTransfer.types;
                      const isInternal = types.includes("application/x-labdeck-paths");
                      const isExternal = types.includes("Files");
                      if (!isInternal && !isExternal) return;
                      if (isInternal && crumb.path === path) return;
                      e.preventDefault();
                      e.dataTransfer.dropEffect = isExternal ? "copy" : "move";
                      setDropCrumb(crumb.path);
                    }}
                    onDragLeave={() => setDropCrumb((cur) => (cur === crumb.path ? null : cur))}
                    onDrop={(e) => {
                      e.preventDefault();
                      setDropCrumb(null);
                      onDropToPath?.(crumb.path, e);
                    }}
                  >
                    {index > 1 && <span className="crumb-sep" aria-hidden="true">/</span>}
                    <Link
                      to={folderUrl(crumb.path)}
                      onClick={(e) => {
                        e.preventDefault();
                        onNavigate(crumb.path);
                      }}
                    >
                      {crumb.name}
                    </Link>
                  </span>
                ))}
              </nav>
              <button
                type="button"
                className="crumb-edit-btn"
                aria-label={t.editPath}
                title={`${t.editPath} (⌘L)`}
                onClick={() => {
                  setDraftPath(path);
                  setEditingPath(true);
                }}
              >
                <Icon.edit />
              </button>
            </>
          )}
        </div>

        <div className="files-toolbar-actions">
          {!isPhone && (
            <div className="files-search-box">
              <span className="files-search-ico">
                <Icon.search />
              </span>
              <input
                ref={searchInputRef}
                type="search"
                className="files-search-input"
                aria-label={t.searchLabel}
                placeholder={t.searchPlaceholder}
                value={searchQuery}
                disabled={inTrash}
                onChange={(e) => onSearchChange(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === "Escape" && searchQuery) {
                    e.stopPropagation();
                    onSearchCancel();
                  }
                }}
              />
              {(searchQuery || searching) && (
                <button
                  type="button"
                  className="files-search-clear"
                  aria-label={searching ? t.searchCancel : t.searchClear}
                  onClick={onSearchCancel}
                >
                  <Icon.close />
                </button>
              )}
            </div>
          )}

          {canUndo && (
            <button type="button" className="tb-btn icon" aria-label={t.undo} title={`${t.undo} (⌘Z)`} onClick={onUndo}>
              <Icon.undo />
            </button>
          )}

          {!isPhone && (
            <>
              <div className="tb-segmented" role="group" aria-label={t.viewList}>
                <button
                  type="button"
                  className="tb-seg"
                  aria-label={t.viewList}
                  aria-pressed={view === "list"}
                  title={t.viewList}
                  onClick={() => onViewChange("list")}
                >
                  <Icon.list />
                </button>
                <button
                  type="button"
                  className="tb-seg"
                  aria-label={t.viewGrid}
                  aria-pressed={view === "grid"}
                  title={t.viewGrid}
                  onClick={() => onViewChange("grid")}
                >
                  <Icon.grid />
                </button>
              </div>

              <button
                type="button"
                className="tb-btn"
                aria-label={t.hidden}
                aria-pressed={showHidden}
                title={t.hidden}
                onClick={onToggleHidden}
              >
                <Icon.eye />
                <span className="tb-label">{t.hidden}</span>
              </button>

              <button
                type="button"
                className="tb-btn icon"
                aria-label={t.newFolder}
                title={t.newFolder}
                disabled={disabled || inTrash}
                onClick={onNewFolder}
              >
                <Icon.newFolder />
              </button>
            </>
          )}

          <button
            type="button"
            className="tb-btn primary"
            aria-label={t.upload}
            disabled={disabled || inTrash}
            onClick={() => pickerRef.current?.click()}
          >
            <Icon.upload />
            {!isPhone && <span>{t.upload}</span>}
          </button>
          <input
            ref={pickerRef}
            className="visually-hidden"
            type="file"
            multiple
            aria-label={t.uploadLabel}
            onChange={handleFileInput}
          />
        </div>
      </div>

      {isPhone && !inTrash && (
        <div className="files-phone-row2">
          <div className="files-phone-search">
            <span className="files-search-ico">
              <Icon.search />
            </span>
            <input
              ref={searchInputRef}
              type="search"
              className="files-search-input"
              aria-label={t.searchLabel}
              placeholder={t.searchPlaceholder}
              value={searchQuery}
              onChange={(e) => onSearchChange(e.target.value)}
            />
            {(searchQuery || searching) && (
              <button
                type="button"
                className="files-search-clear"
                aria-label={searching ? t.searchCancel : t.searchClear}
                onClick={onSearchCancel}
              >
                <Icon.close />
              </button>
            )}
          </div>
          <button
            type="button"
            className="tb-btn icon"
            aria-label={view === "list" ? t.viewGrid : t.viewList}
            aria-pressed={view === "grid"}
            onClick={() => onViewChange(view === "list" ? "grid" : "list")}
          >
            {view === "list" ? <Icon.grid /> : <Icon.list />}
          </button>
          <button
            type="button"
            className="tb-btn icon"
            aria-label={t.hidden}
            aria-pressed={showHidden}
            onClick={onToggleHidden}
          >
            <Icon.eye />
          </button>
          <button
            type="button"
            className="tb-btn icon"
            aria-label={t.newFolder}
            disabled={disabled}
            onClick={onNewFolder}
          >
            <Icon.newFolder />
          </button>
        </div>
      )}
    </header>
  );
}
