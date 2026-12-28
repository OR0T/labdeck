import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type DragEvent, type MouseEvent } from "react";
import { Navigate, useNavigate, useSearchParams } from "react-router-dom";
import { ApiError } from "../api";
import { readPref, writePref } from "../prefs";
import { useRoomForWindows, useWide } from "../shell/useWide";
import { strings } from "../strings";
import { ActionSheet, Dialog } from "../ui/Dialog";
import {
  copyItems,
  deletePermanent,
  downloadZip,
  duplicateItems,
  emptyTrash,
  listFolder,
  listTrash,
  mkdir,
  moveItems,
  renameItem,
  restoreTrash,
  streamSearch,
  touch,
  trashItems,
  watchFolder,
} from "./api";
import { ContextMenu, type MenuItem } from "./ContextMenu";
import { FileList } from "./FileList";
import { baseName, fileSize, folderOf, folderUrl, join, sortEntries, viewUrl } from "./format";
import { FileTypeIcon } from "./icons";
import { InfoDialog } from "./InfoDialog";
import { download } from "./open";
import {
  addBookmark,
  readBookmarks,
  readColumns,
  readRecent,
  readSort,
  readViewMode,
  recordRecent,
  removeBookmark,
  writeColumns,
  writeSort,
  writeViewMode,
} from "./places";
import { applyClickSelection, findByPrefix, keysOf, moveSelectionFocus } from "./selection";
import { Sidebar } from "./Sidebar";
import { StatusBar } from "./StatusBar";
import { Toolbar } from "./Toolbar";
import { QuickLook } from "./QuickLook";
import { copyText } from "../session/copy";
import { extractDroppedFiles, keepBothPath, uploadOne, type DroppedFile, type UploadHandle } from "./transfers";
import { TransfersPanel } from "./TransfersPanel";
import { putAway } from "../shell/seen";
import {
  entryKey,
  entryPath,
  safeDisplayName,
  type Bookmark,
  type ClipboardState,
  type ColumnWidths,
  type ConflictChoice,
  type FileEntry,
  type Listing,
  type SearchHit,
  type SortDir,
  type SortField,
  type TransferItem,
  type TrashItem,
  type UndoAction,
  type ViewMode,
} from "./types";
import "../screens/screens.css";
import "../ui/tool.css";
import "./files.css";

const t = strings.files;
type Upload = TransferItem & { file: File };
/** Two disks may have a trashed file of one id. */
const trashKey = (item: TrashItem) => `${item.trash_dir}/${item.id}`;
const DRAG_MIME = "application/x-labdeck-paths";
const DRAG_MOVE_THRESHOLD_PX = 24;

export default function Files() {
  const [params] = useSearchParams();
  const navigate = useNavigate();
  const asked = params.get("path");
  const isTrashRoute = params.get("trash") === "1";

  const hasRoom = useRoomForWindows();
  const isWide = useWide();
  const isPhone = !hasRoom;
  const isCompact = hasRoom && !isWide;
  const isTouch = typeof window !== "undefined" && window.matchMedia?.("(pointer: coarse)").matches;

  const [listing, setListing] = useState<Listing | null>(null);
  const [trashItemsList, setTrashItemsList] = useState<TrashItem[]>([]);
  const [error, setError] = useState("");
  const [statusNote, setStatusNote] = useState("");
  const [showHidden, setShowHidden] = useState(() => readPref("files.hidden", false));
  const [view, setView] = useState<ViewMode>(readViewMode);
  const [{ field: sortField, dir: sortDir }, setSort] = useState(readSort);
  const [columns, setColumns] = useState<ColumnWidths>(readColumns);
  const [bookmarks, setBookmarks] = useState<Bookmark[]>(readBookmarks);
  const [recent, setRecent] = useState<string[]>(readRecent);
  const [sidebarOpen, setSidebarOpen] = useState(false);

  // Navigation history
  const [history, setHistory] = useState<{ stack: string[]; index: number }>({ stack: [], index: -1 });
  const [pathEditTrigger, setPathEditTrigger] = useState(0);
  const [searchFocusTrigger, setSearchFocusTrigger] = useState(0);

  // Search state
  const [searchQuery, setSearchQuery] = useState("");
  const [searchHits, setSearchHits] = useState<SearchHit[]>([]);
  const [searching, setSearching] = useState(false);
  const [searchDoneInfo, setSearchDoneInfo] = useState<{ count: number; truncated: boolean } | null>(null);
  const searchAbort = useRef<(() => void) | null>(null);

  // Selection, clipboard, undo, inline rename
  const [selected, setSelected] = useState<Set<string>>(() => new Set());
  const [anchorKey, setAnchorKey] = useState<string | null>(null);
  const [focusedKey, setFocusedKey] = useState<string | null>(null);
  const [selectMode, setSelectMode] = useState(false);
  const [trashSelected, setTrashSelected] = useState<Set<string>>(() => new Set());
  const [clipboard, setClipboard] = useState<ClipboardState | null>(null);
  const [lastUndo, setLastUndo] = useState<UndoAction | null>(null);
  const [undoBannerText, setUndoBannerText] = useState<string | null>(null);
  const undoBannerTimer = useRef<ReturnType<typeof setTimeout> | null>(null);
  const [renamingKey, setRenamingKey] = useState<string | null>(null);
  const [draggingPaths, setDraggingPaths] = useState<Set<string>>(() => new Set());
  const dragOriginRef = useRef<{ x: number; y: number; paths: string[]; hasDir: boolean } | null>(null);

  // Context menu & dialogs
  const [ctxMenu, setCtxMenu] = useState<{ x: number; y: number; entry: FileEntry | null } | null>(null);
  const [quickLookKey, setQuickLookKey] = useState<string | null>(null);
  const [infoPath, setInfoPath] = useState<string | null>(null);
  const [createDialog, setCreateDialog] = useState<{ kind: "folder" | "file"; name: string } | null>(null);
  const [emptyTrashConfirm, setEmptyTrashConfirm] = useState(false);
  const [permanentConfirm, setPermanentConfirm] = useState<string[] | null>(null);
  const [overwriteConfirm, setOverwriteConfirm] = useState<{ label: string; run: () => Promise<void> } | null>(null);
  const [dragMoveConfirm, setDragMoveConfirm] = useState<{
    summary: string;
    destName: string;
    run: () => Promise<void>;
  } | null>(null);
  const [mergeFolderConfirm, setMergeFolderConfirm] = useState<{
    names: string[];
    run: () => void;
  } | null>(null);

  // Transfers queue, panel, drag overlay, and conflict prompt
  const [transfers, setTransfers] = useState<TransferItem[]>([]);
  const [transfersOpen, setTransfersOpen] = useState(false);
  const [externalDragOver, setExternalDragOver] = useState(false);
  const [uploadConflict, setUploadConflict] = useState<{
    name: string;
    alsoNames: string[];
    alsoMore: number;
    answer: (choice: ConflictChoice | "cancel", applyAll: boolean) => void;
  } | null>(null);
  const [conflictApplyAll, setConflictApplyAll] = useState(false);
  const activeHandles = useRef<Map<string, UploadHandle>>(new Map());
  const cancelledIds = useRef<Set<string>>(new Set());
  const transferId = useRef(0);
  const dragCounter = useRef(0);
  /** The question on the screen about a file that is there already: two uploads ask one after the other. */
  const conflictTurn = useRef<Promise<unknown>>(Promise.resolve());
  /** Once the screen is left nobody can answer: the file is skipped and the rest goes on. */
  const left = useRef(false);
  const skipConflict = useRef<(() => void) | null>(null);
  useEffect(() => {
    left.current = false;
    return () => {
      left.current = true;
      skipConflict.current?.();
    };
  }, []);

  const shellRef = useRef<HTMLDivElement>(null);
  const typeAhead = useRef<{ buf: string; timer: ReturnType<typeof setTimeout> | null }>({ buf: "", timer: null });

  const remembered = !isTrashRoute && asked === null ? readPref<string | null>("files.last", null) : null;

  const flashNote = useCallback((note: string) => {
    setStatusNote(note);
    setTimeout(() => setStatusNote((cur) => (cur === note ? "" : cur)), 3500);
  }, []);

  const showUndoBanner = useCallback((text: string) => {
    setUndoBannerText(text);
    if (undoBannerTimer.current) clearTimeout(undoBannerTimer.current);
    undoBannerTimer.current = setTimeout(() => setUndoBannerText(null), 10000);
  }, []);

  const refreshTrashCount = useCallback(() => {
    listTrash()
      .then((res) => setTrashItemsList(res.items))
      .catch(() => undefined);
  }, []);

  const question = useRef(0);
  const loadShown = useCallback(
    (keepError = false) => {
      if (remembered) return;
      const mine = ++question.current;
      if (isTrashRoute) {
        listTrash().then(
          (res) => {
            if (mine !== question.current) return;
            setTrashItemsList(res.items);
            setTrashSelected(new Set());
            if (!keepError) setError("");
          },
          (e) => {
            if (mine !== question.current) return;
            setError(e instanceof ApiError ? e.message : String(e));
          },
        );
        return;
      }
      listFolder(asked).then(
        (found) => {
          if (mine !== question.current) return;
          setListing(found);
          setSelected((prev) => {
            const valid = new Set(found.entries.map(entryKey));
            const kept = new Set<string>();
            for (const k of prev) if (valid.has(k)) kept.add(k);
            return kept;
          });
          if (!keepError) setError("");
          writePref("files.last", found.path);
          setRecent(recordRecent(found.path));
          setHistory((prev) => {
            if (prev.stack[prev.index] === found.path) return prev;
            const trimmed = prev.stack.slice(0, prev.index + 1);
            trimmed.push(found.path);
            return { stack: trimmed, index: trimmed.length - 1 };
          });
        },
        (e) => {
          if (mine !== question.current) return;
          // Out of reach for a moment: what is on the screen stays.
          if (!(keepError && e instanceof ApiError && e.status === 0)) setListing(null);
          setError(e instanceof ApiError ? e.message : String(e));
        },
      );
    },
    [asked, remembered, isTrashRoute],
  );

  // What ends after another folder was opened (a move, an upload) reads the one now shown.
  const latest = useRef(loadShown);
  latest.current = loadShown;
  const load = useCallback((keepError = false) => latest.current(keepError), []);

  useEffect(() => loadShown(), [loadShown]);
  useEffect(() => refreshTrashCount(), [refreshTrashCount]);

  // Clear selection when directory path actually changes
  useLayoutEffect(() => {
    setSelected(new Set());
    setAnchorKey(null);
    setFocusedKey(null);
    setRenamingKey(null);
    setSelectMode(false);
    setCtxMenu(null);
    setQuickLookKey(null);
    // Also when the new folder comes: until then the old one shows, and can be picked from.
  }, [asked, listing?.path, isTrashRoute]);

  // Cheap auto-refresh when folder changes on disk
  useEffect(() => {
    if (isTrashRoute || !listing?.path) return;
    let timer: ReturnType<typeof setTimeout> | null = null;
    let missed = false;
    const look = () => {
      missed = document.visibilityState === "hidden";
      if (missed) return;
      if (timer) clearTimeout(timer);
      timer = setTimeout(() => load(true), 150);
    };
    const onShown = () => {
      if (missed) look();
    };
    const stop = watchFolder(listing.path, look);
    document.addEventListener("visibilitychange", onShown);
    return () => {
      if (timer) clearTimeout(timer);
      stop();
      document.removeEventListener("visibilitychange", onShown);
    };
  }, [listing?.path, isTrashRoute, load]);

  // Streamed search
  useEffect(() => {
    searchAbort.current?.();
    searchAbort.current = null;
    const q = searchQuery.trim();
    if (!q || isTrashRoute || !listing?.path) {
      setSearchHits([]);
      setSearching(false);
      setSearchDoneInfo(null);
      return;
    }
    setSearchHits([]);
    setSearching(true);
    setSearchDoneInfo(null);
    const debounce = setTimeout(() => {
      searchAbort.current = streamSearch(listing.path, q, showHidden, {
        onHit: (hit) => setSearchHits((prev) => [...prev, hit]),
        onDone: (info) => {
          setSearching(false);
          setSearchDoneInfo(info);
        },
        onError: (msg) => {
          setSearching(false);
          setError(msg);
        },
      });
    }, 180);
    return () => {
      clearTimeout(debounce);
      searchAbort.current?.();
    };
  }, [searchQuery, listing?.path, showHidden, isTrashRoute]);

  const shownEntries = useMemo(() => {
    const raw = listing?.entries.filter((e) => showHidden || !e.hidden) ?? [];
    return sortEntries(raw, sortField, sortDir);
  }, [listing?.entries, showHidden, sortField, sortDir]);

  const entryKeys = useMemo(() => keysOf(shownEntries), [shownEntries]);
  const anchorIndex = useMemo(() => (anchorKey === null ? null : entryKeys.indexOf(anchorKey)), [entryKeys, anchorKey]);

  const previewableEntries = useMemo(
    () => shownEntries.filter((e) => e.kind === "file"),
    [shownEntries],
  );

  const openQuickLook = useCallback(
    (entry: FileEntry) => {
      if (entry.kind === "file") setQuickLookKey(entryKey(entry));
    },
    [],
  );
  // By its name: files that come and go move the others up and down the list.
  const quickLookIndex = useMemo(
    () => (quickLookKey === null ? -1 : previewableEntries.findIndex((e) => entryKey(e) === quickLookKey)),
    [previewableEntries, quickLookKey],
  );

  const selectedEntries = useMemo(
    () => shownEntries.filter((e) => selected.has(entryKey(e))),
    [shownEntries, selected],
  );

  const selectedBytes = useMemo(() => {
    let total = 0;
    for (const e of selectedEntries) {
      if (e.kind === "file") total += e.size;
    }
    return total;
  }, [selectedEntries]);

  const cutPaths = useMemo(
    () => new Set(clipboard?.mode === "cut" ? clipboard.items : []),
    [clipboard],
  );

  const currentPath = listing?.path ?? asked ?? "/";
  const homePath = listing?.home ?? "/";

  const navigateTo = useCallback(
    (targetPath: string) => {
      setSearchQuery("");
      setSidebarOpen(false);
      setCtxMenu(null);
      navigate(folderUrl(targetPath));
    },
    [navigate],
  );

  const openTrashView = useCallback(() => {
    setSearchQuery("");
    setSidebarOpen(false);
    setCtxMenu(null);
    navigate("/files?trash=1");
  }, [navigate]);

  const goBack = useCallback(() => {
    if (isTrashRoute && history.index >= 0) {
      navigate(folderUrl(history.stack[history.index]));
      return;
    }
    if (history.index <= 0) return;
    const nextIdx = history.index - 1;
    setHistory((prev) => ({ ...prev, index: nextIdx }));
    navigate(folderUrl(history.stack[nextIdx]));
  }, [history, isTrashRoute, navigate]);

  const goForward = useCallback(() => {
    if (history.index >= history.stack.length - 1) return;
    const nextIdx = history.index + 1;
    setHistory((prev) => ({ ...prev, index: nextIdx }));
    navigate(folderUrl(history.stack[nextIdx]));
  }, [history, navigate]);

  const goUp = useCallback(() => {
    if (listing?.parent) navigateTo(listing.parent);
  }, [listing?.parent, navigateTo]);

  const openEntry = useCallback(
    (entry: FileEntry) => {
      if (!listing || entry.kind === "other") return;
      const p = entryPath(listing.path, entry);
      if (entry.kind === "dir") navigateTo(p);
      else navigate(viewUrl(p));
    },
    [listing, navigate, navigateTo],
  );

  const selectedPaths = useCallback(
    (fallbackEntry?: FileEntry | null): string[] => {
      if (!listing) return [];
      if (fallbackEntry && !selected.has(entryKey(fallbackEntry))) {
        return [entryPath(listing.path, fallbackEntry)];
      }
      if (selectedEntries.length > 0) {
        return selectedEntries.map((e) => entryPath(listing.path, e));
      }
      if (fallbackEntry) return [entryPath(listing.path, fallbackEntry)];
      return [];
    },
    [listing, selected, selectedEntries],
  );

  const doTrash = useCallback(
    async (paths: string[]) => {
      if (paths.length === 0) return;
      setError("");
      try {
        const res = await trashItems(paths);
        setLastUndo({
          kind: "trash",
          items: res.trashed.map((x) => ({ id: x.trash_id, trashDir: x.trash_dir, from: x.from, stamp: x.stamp })),
        });
        showUndoBanner(t.trashedNotice(res.trashed.length));
        setSelected(new Set());
        load();
        refreshTrashCount();
      } catch (e) {
        if (e instanceof ApiError && e.code === "trash_unavailable") {
          setPermanentConfirm(paths);
        } else {
          setError(e instanceof ApiError ? e.message : String(e));
        }
      }
    },
    [load, refreshTrashCount, showUndoBanner],
  );

  const doPermanentDelete = useCallback(
    async (paths: string[]) => {
      setPermanentConfirm(null);
      setError("");
      try {
        await deletePermanent(paths);
        setSelected(new Set());
        load();
      } catch (e) {
        setError(e instanceof ApiError ? e.message : String(e));
      }
    },
    [load],
  );

  const doMove = useCallback(
    async (items: string[], destDir: string, overwrite = false) => {
      if (items.length === 0) return;
      setError("");
      try {
        const res = await moveItems(items, destDir, overwrite);
        if (res.moved.length > 0) {
          const destName = baseName(destDir) || "/";
          setLastUndo({
            kind: "move",
            items: res.moved.map((m) => ({ from: m.from_raw ?? m.from, to: m.to_raw ?? m.to, stamp: m.stamp })),
            destName,
          });
          showUndoBanner(t.movedNotice(res.moved.length, destName));
        }
        // Others that were cut still wait to be pasted.
        setClipboard((c) => (c?.mode === "cut" && c.items.some((item) => items.includes(item)) ? null : c));
        setSelected(new Set());
        load();
      } catch (e) {
        if (e instanceof ApiError && e.status === 409 && e.code === "exists" && !overwrite) {
          const label = e.conflicts && e.conflicts.length > 0 ? e.conflicts.join(", ") : baseName(items[0]);
          setOverwriteConfirm({
            label,
            run: () => doMove(items, destDir, true),
          });
        } else {
          setError(e instanceof ApiError ? e.message : String(e));
        }
      }
    },
    [load, showUndoBanner],
  );

  const doCopy = useCallback(
    async (items: string[], destDir: string, overwrite = false) => {
      if (items.length === 0) return;
      setError("");
      try {
        await copyItems(items, destDir, overwrite);
        load();
      } catch (e) {
        if (e instanceof ApiError && e.status === 409 && e.code === "exists" && !overwrite) {
          const label = e.conflicts && e.conflicts.length > 0 ? e.conflicts.join(", ") : baseName(items[0]);
          setOverwriteConfirm({
            label,
            run: () => doCopy(items, destDir, true),
          });
        } else {
          setError(e instanceof ApiError ? e.message : String(e));
        }
      }
    },
    [load],
  );

  const doRename = useCallback(
    async (entry: FileEntry, newName: string, overwrite = false) => {
      if (!listing) return;
      const oldPath = entryPath(listing.path, entry);
      setRenamingKey(null);
      setError("");
      try {
        const res = await renameItem(oldPath, newName, overwrite);
        setLastUndo({
          kind: "rename",
          oldPath,
          newPath: res.raw ?? res.path,
          oldName: entry.name,
          newName,
          stamp: res.stamp,
        });
        showUndoBanner(t.renamedNotice(newName));
        load();
      } catch (e) {
        if (e instanceof ApiError && e.status === 409 && e.code === "exists" && !overwrite) {
          setOverwriteConfirm({
            label: newName,
            run: () => doRename(entry, newName, true),
          });
        } else {
          setError(e instanceof ApiError ? e.message : String(e));
        }
      }
    },
    [listing, load, showUndoBanner],
  );

  const doDuplicate = useCallback(
    async (paths: string[]) => {
      if (paths.length === 0) return;
      setError("");
      try {
        await duplicateItems(paths);
        load();
      } catch (e) {
        setError(e instanceof ApiError ? e.message : String(e));
      }
    },
    [load],
  );

  const doPaste = useCallback(async () => {
    if (!clipboard || !listing) return;
    if (clipboard.mode === "cut") {
      await doMove(clipboard.items, listing.path);
    } else {
      await doCopy(clipboard.items, listing.path);
    }
  }, [clipboard, listing, doMove, doCopy]);

  const doUndo = useCallback(async () => {
    if (!lastUndo) return;
    setError("");
    const action = lastUndo;
    try {
      if (action.kind === "rename") {
        await renameItem(action.newPath, action.oldName, false, action.stamp);
        flashNote(t.undoRename(action.oldName));
      } else if (action.kind === "move") {
        // Group by original folder so multi-item undo checks all stamps atomically
        const byFolder = new Map<string, { to: string; stamp?: string }[]>();
        for (const item of action.items) {
          const dest = folderOf(item.from);
          const list = byFolder.get(dest) ?? [];
          list.push({ to: item.to, stamp: item.stamp });
          byFolder.set(dest, list);
        }
        for (const [dest, group] of byFolder) {
          const stamps = group.every((g) => g.stamp) ? group.map((g) => g.stamp!) : undefined;
          await moveItems(
            group.map((g) => g.to),
            dest,
            false,
            stamps,
          );
        }
        flashNote(t.undoMove(action.items.length));
      } else if (action.kind === "trash") {
        await restoreTrash(
          action.items.map((i) => ({ id: i.id, trash_dir: i.trashDir, expected_stamp: i.stamp })),
          false,
        );
        flashNote(t.undoTrash(action.items.length));
        refreshTrashCount();
      }
      setLastUndo(null);
      setUndoBannerText(null);
      load();
    } catch (e) {
      setError(e instanceof ApiError ? e.message : String(e));
    }
  }, [lastUndo, flashNote, load, refreshTrashCount]);

  const doDownload = useCallback(
    async (entriesToGet: FileEntry[]) => {
      if (!listing || entriesToGet.length === 0) return;
      try {
        if (entriesToGet.length === 1 && entriesToGet[0].kind === "file") {
          await download(entryPath(listing.path, entriesToGet[0]));
        } else {
          const paths = entriesToGet.map((e) => entryPath(listing.path, e));
          const zipName =
            entriesToGet.length === 1
              ? `${entriesToGet[0].name}.zip`
              : `${baseName(listing.path) || "files"}.zip`;
          await downloadZip(paths, zipName);
        }
      } catch (e) {
        setError(e instanceof ApiError ? e.message : String(e));
      }
    },
    [listing],
  );

  const doCopyPath = useCallback(
    async (paths: string[]) => {
      const text = paths.join("\n");
      flashNote((await copyText(text)) ? t.pathCopied : text);
    },
    [flashNote],
  );

  // Global keyboard shortcuts inside the file browser
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (isTrashRoute || putAway(shellRef.current)) return;
      const target = e.target as HTMLElement | null;
      if (
        target &&
        (target.tagName === "INPUT" || target.tagName === "TEXTAREA" || target.isContentEditable)
      ) {
        return;
      }
      if (createDialog || infoPath || quickLookIndex >= 0 || emptyTrashConfirm || permanentConfirm || overwriteConfirm || dragMoveConfirm || mergeFolderConfirm || uploadConflict || ctxMenu) {
        return;
      }
      if (shellRef.current && target && !shellRef.current.contains(target) && target !== document.body) {
        return;
      }

      // On a button the keyboard was taken to, these press it.
      if ((e.key === "Enter" || e.key === " ") && target?.closest("button, a, select, summary")) return;

      const mod = e.metaKey || e.ctrlKey;
      const curIdx = focusedKey ? entryKeys.indexOf(focusedKey) : -1;

      if (mod && e.key.toLowerCase() === "l") {
        e.preventDefault();
        setPathEditTrigger((n) => n + 1);
        return;
      }
      if (mod && e.key.toLowerCase() === "f") {
        e.preventDefault();
        setSearchFocusTrigger((n) => n + 1);
        return;
      }
      // Search results stand over the list: what is picked in it is not on the screen.
      if (searchQuery.trim() && !(mod && ["v", "z", "arrowup"].includes(e.key.toLowerCase()))) return;
      if (mod && e.key.toLowerCase() === "a") {
        e.preventDefault();
        setSelected(new Set(entryKeys));
        if (entryKeys.length > 0 && !focusedKey) setFocusedKey(entryKeys[0]);
        return;
      }
      if (mod && e.key.toLowerCase() === "c") {
        const paths = selectedPaths();
        if (paths.length > 0 && listing) {
          e.preventDefault();
          setClipboard({ mode: "copy", items: paths, fromDir: listing.path });
          flashNote(`${t.copy} (${paths.length})`);
        }
        return;
      }
      if (mod && e.key.toLowerCase() === "x") {
        const paths = selectedPaths();
        if (paths.length > 0 && listing) {
          e.preventDefault();
          setClipboard({ mode: "cut", items: paths, fromDir: listing.path });
          flashNote(`${t.cut} (${paths.length})`);
        }
        return;
      }
      if (mod && e.key.toLowerCase() === "v") {
        if (clipboard) {
          e.preventDefault();
          void doPaste();
        }
        return;
      }
      if (mod && e.key.toLowerCase() === "z" && !e.shiftKey) {
        if (lastUndo) {
          e.preventDefault();
          void doUndo();
        }
        return;
      }
      if (mod && e.key.toLowerCase() === "i") {
        const paths = selectedPaths();
        if (paths.length > 0) {
          e.preventDefault();
          setInfoPath(paths[0]);
        }
        return;
      }
      if ((mod && e.key === "Backspace") || e.key === "Delete") {
        const paths = selectedPaths();
        if (paths.length > 0) {
          e.preventDefault();
          void doTrash(paths);
        }
        return;
      }
      if (mod && e.key === "ArrowUp") {
        e.preventDefault();
        goUp();
        return;
      }
      if (e.key === "F2") {
        const targetEntry = (curIdx >= 0 ? shownEntries[curIdx] : selectedEntries[0]) ?? null;
        if (targetEntry) {
          e.preventDefault();
          setRenamingKey(entryKey(targetEntry));
        }
        return;
      }
      if (e.key === "Enter") {
        const targetEntry = (curIdx >= 0 ? shownEntries[curIdx] : selectedEntries[0]) ?? null;
        if (targetEntry) {
          e.preventDefault();
          openEntry(targetEntry);
        }
        return;
      }
      if (e.key === " ") {
        const targetEntry = (curIdx >= 0 ? shownEntries[curIdx] : selectedEntries[0]) ?? null;
        if (targetEntry && targetEntry.kind === "file") {
          e.preventDefault();
          openQuickLook(targetEntry);
        }
        return;
      }
      // The keys go to the list from here on: Enter is for what is picked, no longer for a button pressed before.
      const toList = () => target?.closest("button, a, select, summary") && target.blur();
      if (e.key === "ArrowDown" || e.key === "ArrowUp" || (view === "grid" && (e.key === "ArrowLeft" || e.key === "ArrowRight"))) {
        e.preventDefault();
        const delta =
          e.key === "ArrowDown" ? 1 :
          e.key === "ArrowUp" ? -1 :
          e.key === "ArrowRight" ? 1 : -1;
        const next = moveSelectionFocus(entryKeys, curIdx, delta, e.shiftKey, selected, anchorIndex);
        if (next) {
          toList();
          setSelected(next.selected);
          setAnchorKey(entryKeys[next.anchor]);
          setFocusedKey(next.focused);
        }
        return;
      }
      if (e.key === "Home" && entryKeys.length > 0) {
        e.preventDefault();
        toList();
        setSelected(new Set([entryKeys[0]]));
        setAnchorKey(entryKeys[0]);
        setFocusedKey(entryKeys[0]);
        return;
      }
      if (e.key === "End" && entryKeys.length > 0) {
        e.preventDefault();
        toList();
        const last = entryKeys.length - 1;
        setSelected(new Set([entryKeys[last]]));
        setAnchorKey(entryKeys[last]);
        setFocusedKey(entryKeys[last]);
        return;
      }
      if (e.key === "Escape") {
        setSelected(new Set());
        setSelectMode(false);
        return;
      }
      // Type-to-find for single printable characters
      if (!mod && !e.altKey && e.key.length === 1 && e.key !== " ") {
        const ta = typeAhead.current;
        if (ta.timer) clearTimeout(ta.timer);
        ta.buf += e.key;
        ta.timer = setTimeout(() => {
          ta.buf = "";
        }, 700);
        const idx = findByPrefix(shownEntries, ta.buf, curIdx >= 0 ? curIdx : 0);
        if (idx >= 0) {
          toList();
          const k = entryKeys[idx];
          setSelected(new Set([k]));
          setAnchorKey(k);
          setFocusedKey(k);
        }
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [
    isTrashRoute,
    createDialog,
    infoPath,
    quickLookIndex,
    searchQuery,
    emptyTrashConfirm,
    permanentConfirm,
    overwriteConfirm,
    dragMoveConfirm,
    mergeFolderConfirm,
    uploadConflict,
    ctxMenu,
    focusedKey,
    entryKeys,
    shownEntries,
    selectedEntries,
    selected,
    anchorIndex,
    view,
    listing,
    clipboard,
    lastUndo,
    selectedPaths,
    flashNote,
    doPaste,
    doUndo,
    doTrash,
    goUp,
    openEntry,
    openQuickLook,
  ]);

  // Leaving the page ends what is still on its way up.
  const uploading = transfers.some((x) => x.status === "uploading" || x.status === "queued");
  useEffect(() => {
    if (!uploading) return;
    const ask = (e: BeforeUnloadEvent) => {
      e.preventDefault();
      e.returnValue = "";
    };
    window.addEventListener("beforeunload", ask);
    return () => window.removeEventListener("beforeunload", ask);
  }, [uploading]);

  if (remembered) return <Navigate to={folderUrl(remembered)} replace />;

  function toggleHidden() {
    writePref("files.hidden", !showHidden);
    setShowHidden(!showHidden);
  }

  function changeView(next: ViewMode) {
    writeViewMode(next);
    setView(next);
  }

  function changeSort(field: SortField) {
    const nextDir: SortDir = sortField === field && sortDir === "asc" ? "desc" : "asc";
    writeSort(field, nextDir);
    setSort({ field, dir: nextDir });
  }

  function changeColumns(cols: ColumnWidths) {
    setColumns(cols);
    writeColumns(cols);
  }

  function handleRowClick(entry: FileEntry, index: number, e: MouseEvent, pointerType: string) {
    const key = entryKey(entry);
    if (isPhone) {
      if (selectMode) {
        setSelected((prev) => {
          const next = new Set(prev);
          if (next.has(key)) next.delete(key);
          else next.add(key);
          return next;
        });
        return;
      }
      openEntry(entry);
      return;
    }
    if (pointerType === "touch" && !e.metaKey && !e.ctrlKey && !e.shiftKey && !selectMode) {
      openEntry(entry);
      return;
    }
    const res = applyClickSelection(entryKeys, selected, anchorIndex, index, {
      shift: e.shiftKey,
      meta: e.metaKey,
      ctrl: e.ctrlKey,
    });
    setSelected(res.selected);
    setAnchorKey(entryKeys[res.anchor]);
    setFocusedKey(res.focused);
  }

  function handleRowDragStart(entry: FileEntry, e: DragEvent) {
    if (!listing) return;
    const key = entryKey(entry);
    let draggedEntries: FileEntry[];
    if (selected.has(key) && selectedEntries.length > 0) {
      draggedEntries = selectedEntries;
    } else {
      setSelected(new Set([key]));
      setFocusedKey(key);
      draggedEntries = [entry];
    }
    const paths = draggedEntries.map((x) => entryPath(listing.path, x));
    const hasDir = draggedEntries.some((x) => x.kind === "dir");
    dragOriginRef.current = { x: e.clientX, y: e.clientY, paths, hasDir };
    setDraggingPaths(new Set(paths));
    e.dataTransfer.setData(DRAG_MIME, JSON.stringify(paths));
    e.dataTransfer.effectAllowed = "move";
  }

  function handleRowDragEnd() {
    dragOriginRef.current = null;
    setDraggingPaths(new Set());
  }

  function updateTransfer(id: string, patch: Partial<TransferItem>) {
    setTransfers((prev) => prev.map((it) => (it.id === id ? { ...it, ...patch } : it)));
  }

  async function findKnownConflicts(id: string, remaining: TransferItem[]): Promise<TransferItem[]> {
    const candidates = new Map<string, Set<string>>();
    for (const rem of remaining) {
      const dir = folderOf(rem.destPath);
      if (!candidates.has(dir)) candidates.set(dir, new Set());
      candidates.get(dir)!.add(baseName(rem.destPath));
    }
    // Folder drops can cover thousands of directories. Share the iterator across four
    // workers, retaining only matching names and preserving upload order in the dialog.
    const dirs = candidates.entries();
    const known = new Set<string>();
    async function checkDirs() {
      for (const [dir, names] of dirs) {
        if (cancelledIds.current.has(id)) return;
        try {
          const folder = listing?.path === dir ? listing : await listFolder(dir);
          for (const entry of folder.entries) {
            if (names.has(entry.name)) known.add(join(dir, entry.name));
          }
        } catch {
          // An unknown path still gets its own prompt on a later 409.
        }
      }
    }
    await Promise.all(Array.from({ length: Math.min(4, candidates.size) }, checkDirs));
    return remaining.filter((rem) => !cancelledIds.current.has(rem.id) && known.has(rem.destPath));
  }

  // Independent drops may run at the same time. Only their conflict prompts take turns.
  function queueTransfers(items: Upload[]) {
    if (items.length === 0) return;
    setTransfersOpen(true);
    void runTransferBatch(items).finally(() => {
      for (const item of items) cancelledIds.current.delete(item.id);
    });
  }

  async function runTransferBatch(items: Upload[]) {
    setError("");
    let batchChoice: ConflictChoice | null = null;
    // "Apply to remaining" for Replace is strictly limited to conflicts the user saw in the prompt.
    let approvedReplacePaths: Set<string> | null = null;
    let hadError = false;
    let anyDone = false;

    for (let i = 0; i < items.length; i++) {
      const item = items[i];
      if (cancelledIds.current.has(item.id)) {
        updateTransfer(item.id, { status: "cancelled", speedBps: 0 });
        continue;
      }
      updateTransfer(item.id, { status: "uploading", loaded: 0, speedBps: 0, error: undefined });

      const sendTo = async (destPath: string, overwrite: boolean) => {
        try {
          const handle = uploadOne(destPath, item.file, { overwrite, mkdirs: item.mkdirs }, (loaded, _total, speedBps) => {
            updateTransfer(item.id, { loaded, speedBps });
          });
          activeHandles.current.set(item.id, handle);
          return await handle.promise;
        } catch {
          // Synchronous XHR setup or send failures must not strand the rest of the queue.
          return { status: 0, message: t.uploadFailed, aborted: false };
        } finally {
          activeHandles.current.delete(item.id);
        }
      };

      let result = await sendTo(item.destPath, false);
      if (result.aborted || cancelledIds.current.has(item.id)) {
        updateTransfer(item.id, { status: "cancelled", speedBps: 0 });
        continue;
      }

      if (result.status === 409) {
        let choice: ConflictChoice | "cancel";
        const canReuseBatchChoice =
          batchChoice !== null &&
          (batchChoice !== "replace" || approvedReplacePaths?.has(item.destPath));

        if (canReuseBatchChoice) {
          choice = batchChoice!;
        } else {
          const rest = items.slice(i + 1).filter((r) => !cancelledIds.current.has(r.id));
          const knownRestConflicts = rest.length > 0 ? await findKnownConflicts(item.id, rest) : [];
          if (cancelledIds.current.has(item.id)) continue;
          const alsoNames = knownRestConflicts.slice(0, 5).map((x) => safeDisplayName(x.displayName));
          const alsoMore = Math.max(0, knownRestConflicts.length - alsoNames.length);

          const ask = conflictTurn.current.then(() => {
            setConflictApplyAll(false);
            return new Promise<{ choice: ConflictChoice | "cancel"; applyAll: boolean }>((resolve) => {
              skipConflict.current = () => resolve({ choice: "skip", applyAll: false });
              if (left.current || cancelledIds.current.has(item.id)) return skipConflict.current();
              setUploadConflict({
                name: safeDisplayName(item.displayName),
                alsoNames,
                alsoMore,
                answer: (c, applyAll) => {
                  setUploadConflict(null);
                  resolve({ choice: c, applyAll });
                },
              });
            });
          });
          conflictTurn.current = ask;
          const picked = await ask;
          choice = picked.choice;
          if (picked.applyAll && choice !== "cancel") {
            batchChoice = choice;
            if (choice === "replace") {
              approvedReplacePaths = new Set(knownRestConflicts.map((x) => x.destPath));
            }
          }
        }

        if (cancelledIds.current.has(item.id)) continue;
        if (choice === "skip" || choice === "cancel") {
          updateTransfer(item.id, choice === "cancel"
            ? { status: "cancelled", speedBps: 0 }
            : { status: "skipped", speedBps: 0, file: undefined });
          continue;
        }
        if (choice === "replace") {
          result = await sendTo(item.destPath, true);
        } else if (choice === "keep") {
          for (let attempt = 1; attempt <= 50; attempt++) {
            const alt = keepBothPath(item.destPath, attempt);
            result = await sendTo(alt, false);
            if (result.status !== 409) {
              if (result.status === 201) updateTransfer(item.id, { destPath: alt, displayName: baseName(alt) });
              break;
            }
          }
        }
      }

      if (result.aborted || cancelledIds.current.has(item.id)) {
        updateTransfer(item.id, { status: "cancelled", speedBps: 0 });
      } else if (result.status === 201) {
        anyDone = true;
        updateTransfer(item.id, { status: "done", loaded: item.size, speedBps: 0, file: undefined });
      } else {
        hadError = true;
        const msg = result.message || t.uploadFailed;
        updateTransfer(item.id, { status: "error", speedBps: 0, error: msg });
        setError(msg);
      }
    }

    if (anyDone) load(hadError);
  }

  function startTransferBatch(destDir: string, dropped: DroppedFile[]) {
    const batch: Upload[] = dropped.map((d) => {
      const cleanRel = d.relPath.replace(/^\/+/, "");
      const destPath = join(destDir, cleanRel);
      return {
        id: String(++transferId.current),
        file: d.file,
        destPath,
        displayName: cleanRel,
        mkdirs: cleanRel.includes("/"),
        size: d.file.size,
        loaded: 0,
        speedBps: 0,
        status: "queued",
      };
    });
    setTransfers((prev) => [...batch, ...prev]);
    queueTransfers(batch);
  }

  function takeDropped(destDir: string, data: DataTransfer) {
    const missed: string[] = [];
    void extractDroppedFiles(data, (name) => missed.push(safeDisplayName(name))).then((dropped) => {
      if (missed.length) setError(t.unreadable(missed));
      void enqueueDropped(destDir, dropped);
    });
  }

  async function enqueueDropped(destDir: string, dropped: DroppedFile[]) {
    if (dropped.length === 0) return;
    // Never silently merge a dropped folder into an already-existing folder without asking.
    const topFolders = new Set<string>();
    for (const d of dropped) {
      const cleanRel = d.relPath.replace(/^\/+/, "");
      const slash = cleanRel.indexOf("/");
      if (slash > 0) topFolders.add(cleanRel.slice(0, slash));
    }
    if (topFolders.size > 0) {
      // Also where it was dropped on a folder of the list, or on one at the side. One that cannot
      // be read answers for itself when the files are sent.
      const there = listing && destDir === listing.path ? listing.entries : await listFolder(destDir).then((found) => found.entries, () => []);
      const existingDirs = there
        .filter((e) => e.kind === "dir" && topFolders.has(e.name))
        .map((e) => e.name);
      if (existingDirs.length > 0) {
        setMergeFolderConfirm({
          names: existingDirs,
          run: () => startTransferBatch(destDir, dropped),
        });
        return;
      }
    }
    startTransferBatch(destDir, dropped);
  }

  function handleUploadFiles(files: File[]) {
    if (!listing) return;
    void enqueueDropped(
      listing.path,
      files.map((file) => ({ file, relPath: file.name })),
    );
  }

  function cancelTransfer(id: string) {
    cancelledIds.current.add(id);
    activeHandles.current.get(id)?.abort();
    updateTransfer(id, { status: "cancelled", speedBps: 0 });
  }

  function retryTransfer(id: string) {
    const found = transfers.find((x) => x.id === id);
    if (!found?.file || (found.status !== "cancelled" && found.status !== "error")) return;
    // Keep the old attempt cancelled even if its turn in the original batch is still ahead.
    const reset: Upload = { ...found, id: String(++transferId.current), file: found.file, status: "queued", loaded: 0, speedBps: 0, error: undefined };
    updateTransfer(id, reset);
    queueTransfers([reset]);
  }

  function isAccidentalDragSlip(e: DragEvent): boolean {
    const origin = dragOriginRef.current;
    if (!origin) return false;
    return Math.hypot(e.clientX - origin.x, e.clientY - origin.y) < DRAG_MOVE_THRESHOLD_PX;
  }

  function handleDropToDest(destDir: string, e: DragEvent) {
    const raw = e.dataTransfer.getData(DRAG_MIME);
    const origin = dragOriginRef.current;
    handleRowDragEnd();
    // This place takes it, not the folder on the screen as well.
    e.stopPropagation();
    dragCounter.current = 0;
    setExternalDragOver(false);
    if (raw) {
      if (origin && Math.hypot(e.clientX - origin.x, e.clientY - origin.y) < DRAG_MOVE_THRESHOLD_PX) {
        return;
      }
      try {
        const items = JSON.parse(raw) as string[];
        if (!Array.isArray(items) || items.length === 0) return;
        // Never move onto self or same parent folder
        const validItems = items.filter((p) => p !== destDir && folderOf(p) !== destDir);
        if (validItems.length === 0) return;
        const hasDir =
          origin?.hasDir ??
          Boolean(
            listing &&
              validItems.some((p) =>
                listing.entries.some((ent) => ent.kind === "dir" && entryPath(listing.path, ent) === p),
              ),
          );
        // Moving a folder or multiple items by drag requires confirmation so a slip cannot reorganize trees silently.
        if (hasDir || validItems.length > 1) {
          const summary =
            validItems.length === 1
              ? `"${safeDisplayName(baseName(validItems[0]))}"`
              : `${validItems.length}개 항목`;
          setDragMoveConfirm({
            summary,
            destName: safeDisplayName(baseName(destDir) || "/"),
            run: () => doMove(validItems, destDir),
          });
          return;
        }
        void doMove(validItems, destDir);
      } catch {
        // ignore bad payload
      }
      return;
    }
    if (e.dataTransfer.types.includes("Files")) {
      takeDropped(destDir, e.dataTransfer);
    }
  }

  function handleDropToTrash(e: DragEvent) {
    const slip = isAccidentalDragSlip(e);
    handleRowDragEnd();
    if (slip) return;
    const raw = e.dataTransfer.getData(DRAG_MIME);
    if (raw) {
      try {
        const items = JSON.parse(raw) as string[];
        if (Array.isArray(items) && items.length > 0) void doTrash(items);
      } catch {
        // ignore
      }
    }
  }

  function buildContextMenuItems(entry: FileEntry | null): MenuItem[] {
    if (!listing) return [];
    if (!entry) {
      return [
        { id: "mkdir", label: t.newFolder, onSelect: () => setCreateDialog({ kind: "folder", name: "" }) },
        { id: "touch", label: t.newFile, onSelect: () => setCreateDialog({ kind: "file", name: "" }) },
        {
          id: "paste",
          label: t.paste,
          shortcut: "⌘V",
          disabled: !clipboard,
          dividerBefore: true,
          onSelect: () => void doPaste(),
        },
        { id: "refresh", label: t.refresh, onSelect: () => load() },
        {
          id: "copypath",
          label: t.copyPath,
          dividerBefore: true,
          onSelect: () => void doCopyPath([listing.path]),
        },
      ];
    }

    const targets = selected.has(entryKey(entry)) && selectedEntries.length > 0 ? selectedEntries : [entry];
    const paths = targets.map((x) => entryPath(listing.path, x));
    const single = targets.length === 1 ? targets[0] : null;
    const downloadLabel = single && single.kind === "file" ? t.download : t.downloadZip;

    const items: MenuItem[] = [];
    if (single && single.kind !== "other") {
      items.push({ id: "open", label: t.open, shortcut: "↩", onSelect: () => openEntry(single) });
    }
    if (single && single.kind === "file") {
      items.push({ id: "ql", label: t.quickLook, shortcut: "Space", onSelect: () => openQuickLook(single) });
    }
    items.push({ id: "dl", label: downloadLabel, onSelect: () => void doDownload(targets) });

    if (single) {
      items.push({
        id: "rename",
        label: t.rename,
        shortcut: "F2",
        dividerBefore: true,
        onSelect: () => setRenamingKey(entryKey(single)),
      });
    }
    items.push({
      id: "dup",
      label: t.duplicate,
      dividerBefore: !single,
      onSelect: () => void doDuplicate(paths),
    });
    items.push({
      id: "copy",
      label: t.copy,
      shortcut: "⌘C",
      dividerBefore: true,
      onSelect: () => {
        setClipboard({ mode: "copy", items: paths, fromDir: listing.path });
        flashNote(`${t.copy} (${paths.length})`);
      },
    });
    items.push({
      id: "cut",
      label: t.cut,
      shortcut: "⌘X",
      onSelect: () => {
        setClipboard({ mode: "cut", items: paths, fromDir: listing.path });
        flashNote(`${t.cut} (${paths.length})`);
      },
    });
    if (clipboard) {
      items.push({
        id: "paste",
        label: t.paste,
        shortcut: "⌘V",
        onSelect: () => void doPaste(),
      });
    }
    items.push({
      id: "copypath",
      label: t.copyPath,
      dividerBefore: true,
      onSelect: () => void doCopyPath(paths),
    });
    if (single) {
      items.push({
        id: "info",
        label: t.getInfo,
        shortcut: "⌘I",
        onSelect: () => setInfoPath(paths[0]),
      });
    }
    items.push({
      id: "trash",
      label: t.moveToTrash,
      shortcut: "⌘⌫",
      danger: true,
      dividerBefore: true,
      onSelect: () => void doTrash(paths),
    });
    return items;
  }

  async function handleCreateSubmit() {
    if (!createDialog || !listing) return;
    const name = createDialog.name.trim();
    if (!name) return;
    try {
      const full = join(listing.path, name);
      if (createDialog.kind === "folder") await mkdir(full);
      else await touch(full);
      setCreateDialog(null);
      load();
    } catch (e) {
      setError(e instanceof ApiError ? e.message : String(e));
    }
  }

  async function handleRestoreTrash(items: TrashItem[], overwrite = false) {
    if (items.length === 0) return;
    try {
      await restoreTrash(
        items.map(({ id, trash_dir }) => ({ id, trash_dir })),
        overwrite,
      );
      flashNote(t.undoTrash(items.length));
      load();
    } catch (e) {
      if (e instanceof ApiError && e.status === 409 && e.code === "exists" && !overwrite) {
        setOverwriteConfirm({
          label: items[0].name,
          run: () => handleRestoreTrash(items, true),
        });
      } else {
        setError(e instanceof ApiError ? e.message : String(e));
      }
    }
  }

  async function handleEmptyTrash() {
    setEmptyTrashConfirm(false);
    try {
      await emptyTrash();
      load();
    } catch (e) {
      setError(e instanceof ApiError ? e.message : String(e));
    }
  }

  const sidebarNode = (
    <Sidebar
      homePath={homePath}
      currentPath={currentPath}
      inTrash={isTrashRoute}
      trashCount={trashItemsList.length}
      bookmarks={bookmarks}
      recent={recent}
      onNavigate={navigateTo}
      onOpenTrash={openTrashView}
      onAddBookmark={() => setBookmarks(addBookmark(currentPath))}
      onRemoveBookmark={(p) => setBookmarks(removeBookmark(p))}
      onDropToPath={handleDropToDest}
      onDropToTrash={handleDropToTrash}
    />
  );

  const inSearch = searchQuery.trim().length > 0 && !isTrashRoute;
  const activeTransfers = transfers.reduce((n, x) => n + Number(x.status === "uploading" || x.status === "queued"), 0);

  function isExternalFileDrag(e: DragEvent): boolean {
    return e.dataTransfer.types.includes("Files") && !e.dataTransfer.types.includes(DRAG_MIME);
  }

  return (
    <div
      ref={shellRef}
      className={`files-shell${isPhone ? " is-phone" : ""}`}
      onDragEnter={(e) => {
        if (!isExternalFileDrag(e) || isTrashRoute || !listing) return;
        e.preventDefault();
        dragCounter.current += 1;
        setExternalDragOver(true);
      }}
      onDragOver={(e) => {
        if (!isExternalFileDrag(e) || isTrashRoute || !listing) return;
        e.preventDefault();
        e.dataTransfer.dropEffect = "copy";
      }}
      onDragLeave={(e) => {
        if (!isExternalFileDrag(e)) return;
        dragCounter.current = Math.max(0, dragCounter.current - 1);
        if (dragCounter.current === 0) setExternalDragOver(false);
      }}
      onDrop={(e) => {
        if (!isExternalFileDrag(e) || isTrashRoute || !listing) return;
        e.preventDefault();
        dragCounter.current = 0;
        setExternalDragOver(false);
        takeDropped(listing.path, e.dataTransfer);
      }}
    >
      <Toolbar
        path={currentPath}
        inTrash={isTrashRoute}
        canBack={isTrashRoute ? history.index >= 0 : history.index > 0}
        canForward={!isTrashRoute && history.index < history.stack.length - 1}
        canUp={Boolean(listing?.parent)}
        view={view}
        showHidden={showHidden}
        searchQuery={searchQuery}
        searching={searching}
        canUndo={Boolean(lastUndo)}
        isPhone={isPhone}
        isCompact={isCompact}
        sidebarOpen={sidebarOpen}
        disabled={!listing}
        onBack={goBack}
        onForward={goForward}
        onUp={goUp}
        onNavigate={navigateTo}
        onToggleSidebar={() => setSidebarOpen((v) => !v)}
        onViewChange={changeView}
        onToggleHidden={toggleHidden}
        onNewFolder={() => setCreateDialog({ kind: "folder", name: "" })}
        onUploadPick={handleUploadFiles}
        onSearchChange={setSearchQuery}
        onSearchCancel={() => {
          searchAbort.current?.();
          setSearchQuery("");
        }}
        onUndo={() => void doUndo()}
        onDropToPath={handleDropToDest}
        pathEditTrigger={pathEditTrigger}
        searchFocusTrigger={searchFocusTrigger}
      />

      {error && (
        <div className="files-banner bad" role="alert">
          <span>{error}</span>
          <button type="button" className="banner-close" aria-label={strings.notices.close} onClick={() => setError("")}>
            ×
          </button>
        </div>
      )}

      {undoBannerText && lastUndo && (
        <div className="files-banner files-undo-banner" data-testid="undo-banner" role="status">
          <span>{undoBannerText}</span>
          <div className="undo-banner-actions">
            <button type="button" className="tb-btn" onClick={() => void doUndo()}>
              {t.undo}
            </button>
            <button
              type="button"
              className="banner-close"
              aria-label={strings.notices.close}
              onClick={() => setUndoBannerText(null)}
            >
              ×
            </button>
          </div>
        </div>
      )}

      {isPhone && selectMode && (
        <div className="phone-select-bar">
          <span className="num">{t.selectedSummary(selected.size, selectedBytes > 0 ? fileSize(selectedBytes) : "")}</span>
          <div className="phone-select-actions">
            <button
              type="button"
              className="tb-btn"
              disabled={selectedEntries.length === 0}
              onClick={() => void doDownload(selectedEntries)}
            >
              {t.download}
            </button>
            <button
              type="button"
              className="tb-btn danger"
              disabled={selectedEntries.length === 0}
              onClick={() => void doTrash(selectedPaths())}
            >
              {t.moveToTrash}
            </button>
            <button
              type="button"
              className="tb-btn"
              onClick={() => {
                setSelectMode(false);
                setSelected(new Set());
              }}
            >
              {t.done}
            </button>
          </div>
        </div>
      )}

      <div className="files-body">
        {!isPhone && (!isCompact || sidebarOpen) && sidebarNode}

        <main className="files-pane">
          {isTrashRoute ? (
            <div className="files-trash-view">
              <div className="files-subbar">
                <span className="subbar-title">{t.trash}</span>
                <div className="subbar-actions">
                  <button
                    type="button"
                    className="tb-btn"
                    disabled={trashSelected.size === 0}
                    onClick={() => void handleRestoreTrash(trashItemsList.filter((item) => trashSelected.has(trashKey(item))))}
                  >
                    {t.restore}
                  </button>
                  <button
                    type="button"
                    className="tb-btn danger"
                    disabled={trashItemsList.length === 0}
                    onClick={() => setEmptyTrashConfirm(true)}
                  >
                    {t.emptyTrashAction}
                  </button>
                </div>
              </div>
              {trashItemsList.length === 0 ? (
                <p className="empty-note">{t.emptyTrash}</p>
              ) : (
                <div className="files-trash-list">
                  {trashItemsList.map((item) => {
                    const key = trashKey(item);
                    const checked = trashSelected.has(key);
                    return (
                      <div
                        key={key}
                        className={`trash-row${checked ? " selected" : ""}`}
                        onClick={() =>
                          setTrashSelected((prev) => {
                            const next = new Set(prev);
                            if (next.has(key)) next.delete(key);
                            else next.add(key);
                            return next;
                          })
                        }
                      >
                        <FileTypeIcon
                          entry={{ name: item.name, kind: item.kind, symlink: item.symlink, broken: false }}
                          size={20}
                        />
                        <div className="trash-info">
                          <div className="file-name ellipsis">{safeDisplayName(item.name)}</div>
                          <div className="trash-sub num ellipsis">{item.original_path}</div>
                        </div>
                        <span className="trash-date num">{item.deleted_at.replace("T", " ")}</span>
                        <span className="trash-size num">{item.kind === "file" ? fileSize(item.size) : "—"}</span>
                        <button
                          type="button"
                          className="tb-btn"
                          onClick={(e) => {
                            e.stopPropagation();
                            void handleRestoreTrash([item]);
                          }}
                        >
                          {t.restore}
                        </button>
                      </div>
                    );
                  })}
                </div>
              )}
            </div>
          ) : inSearch ? (
            <div className="files-search-view">
              <div className="files-subbar">
                <span className="subbar-title">
                  {searching
                    ? t.searching(searchHits.length)
                    : searchDoneInfo
                      ? t.searchDone(searchDoneInfo.count, searchDoneInfo.truncated)
                      : t.searching(searchHits.length)}
                </span>
                <button
                  type="button"
                  className="tb-btn"
                  onClick={() => {
                    searchAbort.current?.();
                    setSearchQuery("");
                  }}
                >
                  {searching ? t.searchCancel : t.searchClear}
                </button>
              </div>
              {!searching && searchHits.length === 0 ? (
                <p className="empty-note">{t.searchEmpty}</p>
              ) : (
                <div className="files-search-list">
                  {searchHits.map((hit) => (
                    <button
                      type="button"
                      key={hit.raw ?? hit.path}
                      className="search-hit-row"
                      onClick={() => {
                        const target = hit.raw ?? hit.path;
                        if (hit.kind === "dir") navigateTo(target);
                        else navigate(viewUrl(target));
                      }}
                    >
                      <FileTypeIcon
                        entry={{ name: hit.name, kind: hit.kind, symlink: hit.symlink, broken: false }}
                        size={18}
                      />
                      <div className="search-hit-text">
                        <span className="file-name ellipsis">{safeDisplayName(hit.name)}</span>
                        <span className="search-hit-rel num ellipsis">{hit.rel}</span>
                      </div>
                      <span className="num meta">{hit.kind === "file" ? fileSize(hit.size) : ""}</span>
                    </button>
                  ))}
                </div>
              )}
            </div>
          ) : (
            <FileList
              dirPath={currentPath}
              entries={shownEntries}
              view={view}
              isPhone={isPhone}
              isTouch={isTouch}
              selectMode={selectMode}
              sortField={sortField}
              sortDir={sortDir}
              columns={columns}
              selected={selected}
              focusedKey={focusedKey}
              cutPaths={cutPaths}
              renamingKey={renamingKey}
              onSortChange={changeSort}
              onColumnsChange={changeColumns}
              onRowClick={handleRowClick}
              onRowDoubleClick={openEntry}
              onRowContextMenu={(entry, x, y) => {
                const key = entryKey(entry);
                if (!selected.has(key)) {
                  setSelected(new Set([key]));
                  setFocusedKey(key);
                }
                setCtxMenu({ x, y, entry });
              }}
              onRowLongPress={(entry) => {
                const key = entryKey(entry);
                if (isPhone) {
                  setSelectMode(true);
                  setSelected((prev) => new Set(prev).add(key));
                  setCtxMenu({ x: 0, y: 0, entry });
                } else {
                  setSelected(new Set([key]));
                  setCtxMenu({ x: 160, y: 200, entry });
                }
              }}
              onEmptyContextMenu={(x, y) => setCtxMenu({ x, y, entry: null })}
              onMarqueeSelect={(keys) => {
                setSelected(keys);
                if (keys.size > 0) setFocusedKey([...keys][0]);
              }}
              onCommitRename={(entry, newName) => void doRename(entry, newName)}
              onCancelRename={() => setRenamingKey(null)}
              onRowDragStart={handleRowDragStart}
              onRowDragEnd={handleRowDragEnd}
              draggingPaths={draggingPaths}
              onFolderDrop={(folderEntry, e) => {
                if (!listing) return;
                handleDropToDest(entryPath(listing.path, folderEntry), e);
              }}
            />
          )}
        </main>
      </div>

      <StatusBar
        totalCount={isTrashRoute ? trashItemsList.length : inSearch ? searchHits.length : shownEntries.length}
        selectedCount={isTrashRoute ? trashSelected.size : selected.size}
        selectedBytes={selectedBytes}
        freeBytes={listing?.free_bytes ?? null}
        truncated={Boolean(listing?.truncated)}
        statusNote={statusNote}
        activeTransfers={activeTransfers}
        totalTransfers={transfers.length}
        transfersOpen={transfersOpen}
        onToggleTransfers={() => setTransfersOpen((v) => !v)}
      />

      {externalDragOver && (
        <div className="files-drop-overlay" aria-hidden="true">
          <div className="files-drop-card">{t.dropHint}</div>
        </div>
      )}

      {transfersOpen && transfers.length > 0 && (
        <TransfersPanel
          items={transfers}
          onCancel={cancelTransfer}
          onRetry={retryTransfer}
          onClearFinished={() =>
            setTransfers((prev) => prev.filter((x) => x.status === "uploading" || x.status === "queued" || x.status === "error"))
          }
          onClose={() => setTransfersOpen(false)}
        />
      )}

      {ctxMenu && (
        <ContextMenu
          x={ctxMenu.x}
          y={ctxMenu.y}
          items={buildContextMenuItems(ctxMenu.entry)}
          isPhone={isPhone}
          onClose={() => setCtxMenu(null)}
        />
      )}

      {quickLookIndex >= 0 && listing && (
        <QuickLook
          dirPath={listing.path}
          items={previewableEntries}
          index={quickLookIndex}
          onIndexChange={(nextIdx) => {
            const nextEntry = previewableEntries[nextIdx];
            if (nextEntry) {
              const k = entryKey(nextEntry);
              setQuickLookKey(k);
              setSelected(new Set([k]));
              setFocusedKey(k);
            }
          }}
          onOpenFull={(p) => {
            setQuickLookKey(null);
            navigate(viewUrl(p));
          }}
          onClose={() => setQuickLookKey(null)}
          onSaved={() => load(true)}
        />
      )}

      {infoPath && (
        <InfoDialog
          path={infoPath}
          onClose={() => setInfoPath(null)}
          onChanged={() => load()}
        />
      )}

      {isPhone && sidebarOpen && (
        <ActionSheet label={t.places} onClose={() => setSidebarOpen(false)}>
          <div className="phone-places-sheet">{sidebarNode}</div>
        </ActionSheet>
      )}

      {createDialog && (
        <Dialog
          title={createDialog.kind === "folder" ? t.newFolder : t.newFile}
          onClose={() => setCreateDialog(null)}
        >
          <form
            className="files-dialog-form"
            onSubmit={(e) => {
              e.preventDefault();
              void handleCreateSubmit();
            }}
          >
            <input
              type="text"
              className="files-dialog-input"
              aria-label={createDialog.kind === "folder" ? t.newFolderPrompt : t.newFilePrompt}
              placeholder={createDialog.kind === "folder" ? t.newFolderPrompt : t.newFilePrompt}
              autoFocus
              value={createDialog.name}
              onChange={(e) => setCreateDialog({ ...createDialog, name: e.target.value })}
            />
            <div className="actions">
              <button type="button" className="btn" onClick={() => setCreateDialog(null)}>
                {strings.common.cancel}
              </button>
              <button type="submit" className="btn primary" disabled={!createDialog.name.trim()}>
                {t.create}
              </button>
            </div>
          </form>
        </Dialog>
      )}

      {emptyTrashConfirm && (
        <Dialog title={t.emptyTrashTitle} onClose={() => setEmptyTrashConfirm(false)}>
          <p>{t.emptyTrashAsk}</p>
          <div className="actions">
            <button type="button" className="btn" onClick={() => setEmptyTrashConfirm(false)}>
              {strings.common.cancel}
            </button>
            <button type="button" className="btn danger" onClick={() => void handleEmptyTrash()}>
              {t.emptyTrashAction}
            </button>
          </div>
        </Dialog>
      )}

      {permanentConfirm && (
        <Dialog title={t.deleteForeverTitle} onClose={() => setPermanentConfirm(null)}>
          <p>{t.deleteForeverAsk(permanentConfirm.length)}</p>
          <div className="actions">
            <button type="button" className="btn" onClick={() => setPermanentConfirm(null)}>
              {strings.common.cancel}
            </button>
            <button type="button" className="btn danger" onClick={() => void doPermanentDelete(permanentConfirm)}>
              {t.deleteForever}
            </button>
          </div>
        </Dialog>
      )}

      {overwriteConfirm && (
        <Dialog title={t.replaceTitle} onClose={() => setOverwriteConfirm(null)}>
          <p>{t.replaceAsk(overwriteConfirm.label)}</p>
          <div className="actions">
            <button type="button" className="btn" onClick={() => setOverwriteConfirm(null)}>
              {strings.common.cancel}
            </button>
            <button
              type="button"
              className="btn danger"
              onClick={() => {
                const fn = overwriteConfirm.run;
                setOverwriteConfirm(null);
                void fn();
              }}
            >
              {t.replaceYes}
            </button>
          </div>
        </Dialog>
      )}

      {dragMoveConfirm && (
        <Dialog title={t.dragMoveTitle} onClose={() => setDragMoveConfirm(null)}>
          <p>{t.dragMoveAsk(dragMoveConfirm.summary, dragMoveConfirm.destName)}</p>
          <div className="actions">
            <button type="button" className="btn" onClick={() => setDragMoveConfirm(null)}>
              {strings.common.cancel}
            </button>
            <button
              type="button"
              className="btn primary"
              onClick={() => {
                const fn = dragMoveConfirm.run;
                setDragMoveConfirm(null);
                void fn();
              }}
            >
              {t.dragMoveYes}
            </button>
          </div>
        </Dialog>
      )}

      {mergeFolderConfirm && (
        <Dialog title={t.mergeFolderTitle} onClose={() => setMergeFolderConfirm(null)}>
          <p>{t.mergeFolderAsk(mergeFolderConfirm.names)}</p>
          <div className="actions">
            <button type="button" className="btn" onClick={() => setMergeFolderConfirm(null)}>
              {strings.common.cancel}
            </button>
            <button
              type="button"
              className="btn primary"
              onClick={() => {
                const fn = mergeFolderConfirm.run;
                setMergeFolderConfirm(null);
                fn();
              }}
            >
              {t.mergeFolderYes}
            </button>
          </div>
        </Dialog>
      )}

      {uploadConflict && (
        <Dialog title={t.replaceTitle} onClose={() => uploadConflict.answer("cancel", false)}>
          <p>{t.replaceAsk(uploadConflict.name)}</p>
          {uploadConflict.alsoNames.length > 0 && (
            <>
              <p className="conflict-also">{t.alsoConflicts(uploadConflict.alsoNames, uploadConflict.alsoMore)}</p>
              <label className="conflict-apply-all">
                <input
                  type="checkbox"
                  checked={conflictApplyAll}
                  onChange={(e) => setConflictApplyAll(e.target.checked)}
                />
                <span>{t.applyAll}</span>
              </label>
            </>
          )}
          <div className="actions conflict-actions">
            <button type="button" className="btn" onClick={() => uploadConflict.answer("cancel", false)}>
              {strings.common.cancel}
            </button>
            <button type="button" className="btn" onClick={() => uploadConflict.answer("skip", conflictApplyAll)}>
              {t.skip}
            </button>
            <button type="button" className="btn" onClick={() => uploadConflict.answer("keep", conflictApplyAll)}>
              {t.keepBoth}
            </button>
            <button type="button" className="btn danger" onClick={() => uploadConflict.answer("replace", conflictApplyAll)}>
              {t.replaceYes}
            </button>
          </div>
        </Dialog>
      )}
    </div>
  );
}
