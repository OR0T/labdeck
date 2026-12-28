// Typed API wrappers for file operations, trash, info, zip downloads, search, and watch.

import { api, withKey } from "../api";
import type { FileInfo, Listing, SearchHit, TrashItem } from "./types";

export const listFolder = (path: string | null) =>
  api.get<Listing>(path === null ? "/api/files/list" : `/api/files/list?path=${encodeURIComponent(path)}`);

export const getFileInfo = (path: string) =>
  api.get<FileInfo>(`/api/files/info?path=${encodeURIComponent(path)}`);

export const mkdir = (path: string, recursive = false) =>
  api.post<{ path: string }>("/api/files/mkdir", { path, recursive });

export const touch = (path: string) =>
  api.post<{ path: string }>("/api/files/touch", { path });

export const renameItem = (path: string, new_name: string, overwrite = false, expected_stamp?: string) =>
  api.post<{ old_path: string; path: string; raw?: string; stamp?: string }>("/api/files/rename", {
    path,
    new_name,
    overwrite,
    ...(expected_stamp ? { expected_stamp } : {}),
  });

export const moveItems = (items: string[], dest: string, overwrite = false, expected_stamps?: string[]) =>
  api.post<{ moved: { from: string; to: string; from_raw?: string; to_raw?: string; stamp?: string }[] }>("/api/files/move", {
    items,
    dest,
    overwrite,
    ...(expected_stamps ? { expected_stamps } : {}),
  });

export const copyItems = (items: string[], dest: string, overwrite = false) =>
  api.post<{ copied: { from: string; to: string }[] }>("/api/files/copy", { items, dest, overwrite });

export const duplicateItems = (items: string[]) =>
  api.post<{ copied: { from: string; to: string }[] }>("/api/files/duplicate", { items });

export const chmodItem = (path: string, mode: number) =>
  api.post<{ path: string; mode: number }>("/api/files/chmod", { path, mode });

export const trashItems = (items: string[]) =>
  api.post<{ trashed: { from: string; trash_id: string; trash_dir: string; stamp?: string }[] }>("/api/files/trash", { items });

export const deletePermanent = (items: string[]) =>
  api.post<{ deleted: string[] }>("/api/files/delete_permanent", { items, confirm: true });

export const listTrash = () => api.get<{ items: TrashItem[] }>("/api/files/trash");

export const restoreTrash = (items: { id: string; trash_dir?: string; expected_stamp?: string }[], overwrite = false) =>
  api.post<{ restored: { id: string; path: string }[] }>("/api/files/trash/restore", { items, overwrite });

export const emptyTrash = () => api.post<{ removed: number }>("/api/files/trash/empty", {});

export async function downloadZip(
  paths: string[],
  name?: string,
  go: (url: string) => void = (url) => window.location.assign(url),
) {
  const { ticket } = await api.post<{ ticket: string }>("/api/files/zip-ticket", { paths, name });
  go(`/api/files/zip?ticket=${encodeURIComponent(ticket)}`);
}

/** Streams filename search results via SSE using fetch + AbortController for clean cancellation. */
export function streamSearch(
  folder: string,
  q: string,
  hidden: boolean,
  callbacks: {
    onHit: (hit: SearchHit) => void;
    onDone: (info: { count: number; truncated: boolean }) => void;
    onError: (msg: string) => void;
  },
): () => void {
  const ctrl = new AbortController();
  const url = `/api/files/search?path=${encodeURIComponent(folder)}&q=${encodeURIComponent(q)}&hidden=${hidden ? "1" : "0"}`;
  (async () => {
    try {
      const resp = await fetch(url, {
        headers: withKey(),
        credentials: "same-origin",
        signal: ctrl.signal,
      });
      if (!resp.ok || !resp.body) {
        callbacks.onError(`검색 실패 (${resp.status})`);
        return;
      }
      const reader = resp.body.getReader();
      const decoder = new TextDecoder();
      let buf = "";
      let eventName = "message";
      while (true) {
        const { done, value } = await reader.read();
        if (done) break;
        buf += decoder.decode(value, { stream: true });
        let idx: number;
        while ((idx = buf.indexOf("\n\n")) !== -1) {
          const frame = buf.slice(0, idx);
          buf = buf.slice(idx + 2);
          eventName = "message";
          const dataLines: string[] = [];
          for (const line of frame.split("\n")) {
            if (line.startsWith("event:")) eventName = line.slice(6).trim();
            else if (line.startsWith("data:")) dataLines.push(line.slice(5).trim());
          }
          const raw = dataLines.join("\n");
          if (!raw) continue;
          try {
            const parsed = JSON.parse(raw);
            if (eventName === "hit") callbacks.onHit(parsed as SearchHit);
            else if (eventName === "done") callbacks.onDone(parsed as { count: number; truncated: boolean });
          } catch {
            // ignore malformed event frame
          }
        }
      }
    } catch (e) {
      if ((e as Error).name !== "AbortError") {
        callbacks.onError(e instanceof Error ? e.message : String(e));
      }
    }
  })();
  return () => ctrl.abort();
}

/** Subscribes to cheap server-side folder mtime changes via fetch + x-labdeck-key header; auto-aborts on cleanup. */
export function watchFolder(path: string, onChanged: () => void): () => void {
  const ctrl = new AbortController();
  const url = `/api/files/watch?path=${encodeURIComponent(path)}`;
  let timer: ReturnType<typeof setTimeout> | undefined;
  const watch = async (again: boolean) => {
    try {
      const resp = await fetch(url, {
        headers: withKey(),
        credentials: "same-origin",
        signal: ctrl.signal,
      });
      if (!resp.ok && resp.status < 500) return;
      if (resp.ok && resp.body) {
        // What changed while nobody watched is not told any more.
        if (again) onChanged();
        const reader = resp.body.getReader();
        const decoder = new TextDecoder();
        let buf = "";
        while (true) {
          const { done, value } = await reader.read();
          if (done) break;
          buf += decoder.decode(value, { stream: true });
          let idx: number;
          while ((idx = buf.indexOf("\n\n")) !== -1) {
            const frame = buf.slice(0, idx);
            buf = buf.slice(idx + 2);
            if (frame.split("\n").some((line) => line.startsWith("event:") && line.slice(6).trim() === "changed")) {
              onChanged();
            }
          }
        }
      }
    } catch {
      // Aborted or disconnected
    }
    // The connection was lost: the server restarted, or the phone slept.
    if (!ctrl.signal.aborted) timer = setTimeout(() => void watch(true), 3000);
  };
  void watch(false);
  return () => {
    ctrl.abort();
    clearTimeout(timer);
  };
}
