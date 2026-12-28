// Small helpers for showing, categorizing, and sorting files.

import { strings } from "../strings";
import { ago } from "../time";
import type { FileEntry, SortDir, SortField } from "./types";

export function fileSize(bytes: number): string {
  if (bytes < 1000) return `${bytes} B`;
  const units = ["KB", "MB", "GB", "TB"];
  let value = bytes / 1024;
  let unit = 0;
  while (value >= 1000 && unit < units.length - 1) {
    value /= 1024;
    unit++;
  }
  return `${value >= 10 ? Math.round(value) : value.toFixed(1)} ${units[unit]}`;
}

/** Every folder from the root down to `path`, each with its own path. */
export function crumbs(path: string): { name: string; path: string }[] {
  const parts = path.split("/").filter(Boolean);
  return [{ name: "/", path: "/" }, ...parts.map((name, index) => ({ name, path: `/${parts.slice(0, index + 1).join("/")}` }))];
}

export const join = (folder: string, name: string) => (folder.endsWith("/") ? `${folder}${name}` : `${folder}/${name}`);

export const baseName = (path: string) => path.slice(path.lastIndexOf("/") + 1);
export const folderOf = (path: string) => path.slice(0, path.lastIndexOf("/")) || "/";

export type ViewKind = "image" | "pdf" | "markdown" | "csv" | "html" | "video" | "audio" | "gds" | "office" | "oldOffice" | "archive" | "numpy" | "notebook" | "text";

const KINDS: Record<string, ViewKind> = {
  png: "image", jpg: "image", jpeg: "image", gif: "image", webp: "image", svg: "image",
  pdf: "pdf",
  md: "markdown", markdown: "markdown",
  csv: "csv", tsv: "csv",
  html: "html", htm: "html",
  mp4: "video", m4v: "video", webm: "video", mov: "video",
  mp3: "audio", wav: "audio", m4a: "audio", ogg: "audio", flac: "audio",
  gds: "gds", gds2: "gds", gdsii: "gds", oas: "gds", "gds.gz": "gds", "gds2.gz": "gds", "gdsii.gz": "gds",
  docx: "office", docm: "office", dotx: "office", hwpx: "office", pptx: "office", pptm: "office", ppsx: "office",
  potx: "office", xlsx: "office", xlsm: "office", xltx: "office",
  // The old binary formats are only handed over for download.
  doc: "oldOffice", dot: "oldOffice", ppt: "oldOffice", pps: "oldOffice", pot: "oldOffice", xls: "oldOffice",
  xlt: "oldOffice", xlsb: "oldOffice", hwp: "oldOffice", hwt: "oldOffice",
  zip: "archive", jar: "archive", whl: "archive", tar: "archive", tgz: "archive", "tar.gz": "archive",
  npy: "numpy", npz: "numpy",
  ipynb: "notebook",
};

/** Which viewer a file gets. "text" is also the first try for anything unknown; the server says if it is not text. */
export function viewAs(name: string): ViewKind {
  // The kind of what follows the dot at `at`. A name that only is an extension (".gds") has none.
  const after = (at: number) => {
    const extension = name.slice(at + 1).toLowerCase();
    return at > 0 && Object.hasOwn(KINDS, extension) ? KINDS[extension] : undefined;
  };
  const dot = name.lastIndexOf(".");
  // Two extensions first, so that "a.gds.gz" is a layout and not some gzip.
  return after(name.lastIndexOf(".", dot - 1)) ?? after(dot) ?? "text";
}

export type FileCategory =
  | "dir"
  | "image"
  | "pdf"
  | "code"
  | "markdown"
  | "table"
  | "audio"
  | "video"
  | "archive"
  | "text"
  | "binary";

const CODE_EXTS = new Set([
  "ts", "tsx", "js", "jsx", "mjs", "cjs", "py", "rs", "c", "h", "cc", "cpp", "hpp", "go", "java", "kt", "swift",
  "rb", "php", "sh", "bash", "zsh", "fish", "tcl", "v", "sv", "vhdl", "vhd", "sql", "json", "yaml", "yml", "toml",
  "xml", "css", "scss", "html", "htm", "lua", "r", "m", "jl", "nix", "dockerfile", "makefile", "cmake", "tex", "bib",
]);
const ARCHIVE_EXTS = new Set(["zip", "tar", "gz", "tgz", "bz2", "xz", "zst", "7z", "rar", "dmg", "iso"]);
const TEXT_EXTS = new Set(["txt", "log", "out", "err", "cfg", "conf", "ini", "env", "rpt", "sdc", "lef", "def", "lib"]);
const IMAGE_EXTS = new Set(["png", "jpg", "jpeg", "gif", "webp", "svg", "bmp", "ico", "tif", "tiff"]);
const AUDIO_EXTS = new Set(["mp3", "wav", "m4a", "ogg", "flac", "aac", "opus"]);
const VIDEO_EXTS = new Set(["mp4", "m4v", "webm", "mov", "mkv", "avi"]);

export function extensionOf(name: string): string {
  const dot = name.lastIndexOf(".");
  return dot > 0 ? name.slice(dot + 1).toLowerCase() : "";
}

export function isImageName(name: string): boolean {
  return IMAGE_EXTS.has(extensionOf(name));
}

export function fileCategory(entry: Pick<FileEntry, "name" | "kind">): FileCategory {
  if (entry.kind === "dir") return "dir";
  const ext = extensionOf(entry.name);
  const lower = entry.name.toLowerCase();
  if (IMAGE_EXTS.has(ext)) return "image";
  if (ext === "pdf") return "pdf";
  if (ext === "md" || ext === "markdown") return "markdown";
  if (ext === "csv" || ext === "tsv") return "table";
  if (AUDIO_EXTS.has(ext)) return "audio";
  if (VIDEO_EXTS.has(ext)) return "video";
  if (ARCHIVE_EXTS.has(ext)) return "archive";
  if (CODE_EXTS.has(ext) || lower === "makefile" || lower === "dockerfile" || lower === "cmakelists.txt") return "code";
  if (TEXT_EXTS.has(ext)) return "text";
  return "binary";
}

export function fileKindLabel(entry: Pick<FileEntry, "name" | "kind" | "symlink" | "broken">): string {
  const t = strings.files;
  if (entry.broken) return t.kindBrokenLink;
  if (entry.kind === "dir") return entry.symlink ? `${t.kindDir} (${t.kindLink})` : t.kindDir;
  const cat = fileCategory(entry);
  const ext = extensionOf(entry.name);
  const base =
    cat === "image" ? t.kindImage :
    cat === "pdf" ? t.kindPdf :
    cat === "code" ? (ext ? `${ext.toUpperCase()} ${t.kindCode}` : t.kindCode) :
    cat === "markdown" ? t.kindMarkdown :
    cat === "table" ? t.kindTable :
    cat === "audio" ? t.kindAudio :
    cat === "video" ? t.kindVideo :
    cat === "archive" ? t.kindArchive :
    cat === "text" ? t.kindText :
    ext ? `${ext.toUpperCase()} ${t.kindFile}` : t.kindFile;
  return entry.symlink ? `${base} (${t.kindLink})` : base;
}

/** Formats POSIX permission bits (lower 9 bits + setuid/setgid/sticky) like `rwxr-xr-x`. */
export function formatMode(mode: number): string {
  const m = mode & 0o7777;
  const bit = (mask: number, ch: string) => (m & mask ? ch : "-");
  const ux = m & 0o4000 ? (m & 0o100 ? "s" : "S") : bit(0o100, "x");
  const gx = m & 0o2000 ? (m & 0o010 ? "s" : "S") : bit(0o010, "x");
  const ox = m & 0o1000 ? (m & 0o001 ? "t" : "T") : bit(0o001, "x");
  return (
    bit(0o400, "r") + bit(0o200, "w") + ux +
    bit(0o040, "r") + bit(0o020, "w") + gx +
    bit(0o004, "r") + bit(0o002, "w") + ox
  );
}

export function formatOctal(mode: number): string {
  return (mode & 0o7777).toString(8).padStart(3, "0");
}

export function formatModified(secs: number): string {
  if (!secs) return "—";
  const nowSec = Date.now() / 1000;
  if (Math.abs(nowSec - secs) < 86400 * 2) return ago(secs);
  const d = new Date(secs * 1000);
  const y = d.getFullYear();
  const mo = String(d.getMonth() + 1).padStart(2, "0");
  const da = String(d.getDate()).padStart(2, "0");
  const hh = String(d.getHours()).padStart(2, "0");
  const mm = String(d.getMinutes()).padStart(2, "0");
  return `${y}-${mo}-${da} ${hh}:${mm}`;
}

export function formatSpeed(bps: number): string {
  if (bps <= 0) return "";
  return `${fileSize(bps)}/s`;
}

// Made once: made anew for each pair, a folder of 50,000 files takes seconds to sort.
const byName = new Intl.Collator(undefined, { numeric: true, sensitivity: "base" });

/** Always places folders first, then sorts by the active column with NFC-normalized names. */
export function sortEntries(entries: FileEntry[], field: SortField, dir: SortDir): FileEntry[] {
  const sign = dir === "asc" ? 1 : -1;
  return [...entries].sort((a, b) => {
    const aDir = a.kind === "dir" ? 0 : 1;
    const bDir = b.kind === "dir" ? 0 : 1;
    if (aDir !== bDir) return aDir - bDir;

    let cmp = 0;
    switch (field) {
      case "name":
        cmp = byName.compare(a.name.normalize("NFC"), b.name.normalize("NFC"));
        break;
      case "size":
        cmp = a.size - b.size;
        break;
      case "modified":
        cmp = a.modified - b.modified;
        break;
      case "kind":
        cmp = fileKindLabel(a).localeCompare(fileKindLabel(b));
        break;
      case "permissions":
        cmp = (a.mode & 0o7777) - (b.mode & 0o7777);
        break;
    }
    if (cmp !== 0) return cmp * sign;
    return a.name.normalize("NFC").localeCompare(b.name.normalize("NFC"));
  });
}

export const contentUrl = (path: string, download = false) =>
  `/api/files/content?path=${encodeURIComponent(path)}${download ? "&download=1" : ""}`;
export const folderUrl = (path: string) => `/files?path=${encodeURIComponent(path)}`;
export const viewUrl = (path: string) => `/files/view?path=${encodeURIComponent(path)}`;
