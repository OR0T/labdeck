// Shared types for the file browser.

export interface FileEntry {
  name: string;
  /** Set only when the path on disk contains invalid UTF-8 bytes; sent back verbatim to the server. */
  raw?: string;
  kind: "dir" | "file" | "other";
  size: number;
  modified: number;
  mode: number;
  symlink: boolean;
  broken: boolean;
  hidden: boolean;
}

export interface Listing {
  path: string;
  raw?: string;
  parent: string | null;
  home?: string;
  trash_path?: string;
  entries: FileEntry[];
  truncated: boolean;
  free_bytes: number | null;
  total_bytes: number | null;
  version: string | null;
}

export interface TrashItem {
  id: string;
  name: string;
  original_path: string;
  deleted_at: string;
  kind: "dir" | "file" | "other";
  symlink: boolean;
  size: number;
  modified: number;
  trash_dir: string;
}

export interface FileInfo {
  path: string;
  name: string;
  kind: "dir" | "file" | "other";
  symlink: boolean;
  symlink_target: string | null;
  broken: boolean;
  size: number;
  blocks_size: number;
  dir_size: number | null;
  item_count: number | null;
  dir_truncated: boolean | null;
  mode: number;
  uid: number;
  gid: number;
  owner: string;
  group: string;
  modified: number;
  accessed: number;
  created: number;
  mount_point: boolean;
}

export interface SearchHit {
  name: string;
  path: string;
  raw?: string;
  rel: string;
  parent: string;
  kind: "dir" | "file" | "other";
  symlink: boolean;
  size: number;
  modified: number;
  mode: number;
  hidden: boolean;
}

export type SortField = "name" | "size" | "modified" | "kind" | "permissions";
export type SortDir = "asc" | "desc";
export type ViewMode = "list" | "grid";

export interface ColumnWidths {
  size: number;
  modified: number;
  kind: number;
  permissions: number;
}

export interface Bookmark {
  path: string;
  label: string;
}

export type ClipboardMode = "copy" | "cut";

export interface ClipboardState {
  mode: ClipboardMode;
  items: string[];
  fromDir: string;
}

export type UndoAction =
  | { kind: "rename"; oldPath: string; newPath: string; oldName: string; newName: string; stamp?: string }
  | { kind: "move"; items: { from: string; to: string; stamp?: string }[]; destName?: string }
  | { kind: "trash"; items: { id: string; trashDir: string; from: string; stamp?: string }[] };

export type ConflictChoice = "replace" | "keep" | "skip";

export type TransferStatus = "queued" | "uploading" | "done" | "error" | "cancelled" | "skipped";

export interface TransferItem {
  id: string;
  /** Finished rows keep their metadata, not the local file. */
  file?: File;
  destPath: string;
  displayName: string;
  mkdirs: boolean;
  size: number;
  loaded: number;
  speedBps: number;
  status: TransferStatus;
  error?: string;
}

export function entryPath(dir: string, entry: Pick<FileEntry, "name" | "raw">): string {
  if (entry.raw) return entry.raw;
  return dir.endsWith("/") ? `${dir}${entry.name}` : `${dir}/${entry.name}`;
}

export function entryKey(entry: Pick<FileEntry, "name" | "raw">): string {
  return entry.raw ?? entry.name;
}

/** Replaces control characters and strips BiDi override/isolate marks so names stay single-line and cannot spoof extensions. */
export function safeDisplayName(name: string): string {
  // eslint-disable-next-line no-control-regex
  return name
    .replace(/\r?\n/g, "↵")
    .replace(/\t/g, "␉")
    .replace(/[\u0000-\u001f\u007f\u061c\u200e\u200f\u202a-\u202e\u2066-\u2069]/g, "");
}
