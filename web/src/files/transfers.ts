// Upload queue helpers: folder drop traversal, keep-both naming, and XHR streaming with speed & cancel.

import { withKey } from "../api";
import { strings } from "../strings";
import { baseName, folderOf, join } from "./format";

export interface DroppedFile {
  file: File;
  relPath: string;
}

interface FsEntry {
  isFile: boolean;
  isDirectory: boolean;
  name: string;
  file?: (ok: (f: File) => void, err?: (e: unknown) => void) => void;
  createReader?: () => {
    readEntries: (ok: (entries: FsEntry[]) => void, err?: (e: unknown) => void) => void;
  };
}

/** What cannot be read (a file gone, or not allowed) is told to `missed`, and the rest comes. */
async function readEntry(entry: FsEntry, prefix: string, missed: (name: string) => void): Promise<DroppedFile[]> {
  try {
    return await read(entry, prefix, missed);
  } catch {
    missed(entry.name);
    return [];
  }
}

async function read(entry: FsEntry, prefix: string, missed: (name: string) => void): Promise<DroppedFile[]> {
  if (entry.isFile && entry.file) {
    const file = await new Promise<File>((resolve, reject) => entry.file!(resolve, reject));
    return [{ file, relPath: prefix ? `${prefix}/${entry.name}` : entry.name }];
  }
  if (entry.isDirectory && entry.createReader) {
    const reader = entry.createReader();
    const children: FsEntry[] = [];
    while (true) {
      const batch = await new Promise<FsEntry[]>((resolve, reject) => reader.readEntries(resolve, reject));
      if (batch.length === 0) break;
      children.push(...batch);
    }
    const nextPrefix = prefix ? `${prefix}/${entry.name}` : entry.name;
    const out: DroppedFile[] = [];
    for (const child of children) {
      out.push(...(await readEntry(child, nextPrefix, missed)));
    }
    return out;
  }
  return [];
}

/** Extracts files and recursively traverses dropped folders from a DataTransfer. */
export async function extractDroppedFiles(dt: DataTransfer, missed: (name: string) => void = () => undefined): Promise<DroppedFile[]> {
  const items = [...(dt.items ?? [])];
  const entries: FsEntry[] = [];
  for (const item of items) {
    const getter = (item as DataTransferItem & { webkitGetAsEntry?: () => FsEntry | null }).webkitGetAsEntry;
    const entry = getter ? getter.call(item) : null;
    if (entry) entries.push(entry);
  }
  if (entries.length > 0) {
    const out: DroppedFile[] = [];
    for (const entry of entries) {
      out.push(...(await readEntry(entry, "", missed)));
    }
    return out;
  }
  return [...(dt.files ?? [])].map((file) => ({
    file,
    relPath: (file as File & { webkitRelativePath?: string }).webkitRelativePath || file.name,
  }));
}

/** Generates a non-colliding sibling path when the user chooses "Keep both" on upload conflict. */
export function keepBothPath(destPath: string, attempt: number): string {
  const dir = folderOf(destPath);
  const name = baseName(destPath);
  const dot = name.lastIndexOf(".");
  const stem = dot > 0 ? name.slice(0, dot) : name;
  const ext = dot > 0 ? name.slice(dot) : "";
  const suffix = attempt === 1 ? " (1)" : ` (${attempt})`;
  return join(dir, `${stem}${suffix}${ext}`);
}

export interface UploadHandle {
  promise: Promise<{ status: number; message: string; aborted: boolean }>;
  abort: () => void;
}

/** Sends one file via XHR with progress, speed measurement, and abort support. */
export function uploadOne(
  destPath: string,
  file: File,
  opts: { overwrite: boolean; mkdirs: boolean },
  onProgress: (loaded: number, total: number, speedBps: number) => void,
): UploadHandle {
  const xhr = new XMLHttpRequest();
  let aborted = false;
  let lastTime = performance.now();
  let lastLoaded = 0;
  let smoothBps = 0;

  const promise = new Promise<{ status: number; message: string; aborted: boolean }>((done) => {
    const params = new URLSearchParams();
    params.set("path", destPath);
    if (opts.overwrite) params.set("overwrite", "1");
    if (opts.mkdirs) params.set("mkdirs", "1");
    xhr.open("PUT", `/api/files/content?${params.toString()}`);
    for (const [k, v] of Object.entries(withKey())) xhr.setRequestHeader(k, v);

    xhr.upload.onprogress = (ev) => {
      const now = performance.now();
      const dt = (now - lastTime) / 1000;
      const dBytes = ev.loaded - lastLoaded;
      const total = ev.lengthComputable ? ev.total : file.size;
      // Coalesce progress bursts before waking the file browser. Always show the last byte.
      if (dt < 0.125 && ev.loaded < total) return;
      if (dt > 0 && dBytes >= 0) {
        const inst = dBytes / dt;
        smoothBps = smoothBps > 0 ? smoothBps * 0.65 + inst * 0.35 : inst;
        lastTime = now;
        lastLoaded = ev.loaded;
      }
      onProgress(ev.loaded, total, smoothBps);
    };

    xhr.onload = () => {
      let message = "";
      try {
        message = JSON.parse(xhr.responseText).message ?? "";
      } catch {
        // non-JSON
      }
      done({ status: xhr.status, message, aborted: false });
    };
    xhr.onabort = () => {
      aborted = true;
      done({ status: 0, message: "", aborted: true });
    };
    xhr.onerror = () => done({ status: 0, message: strings.files.uploadFailed, aborted });
    xhr.send(file);
  });

  return {
    promise,
    abort: () => {
      aborted = true;
      xhr.abort();
    },
  };
}
