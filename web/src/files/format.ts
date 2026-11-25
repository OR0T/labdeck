// Small helpers for showing files.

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

export type ViewKind = "image" | "pdf" | "markdown" | "video" | "audio" | "text";

const KINDS: Record<string, ViewKind> = {
  png: "image", jpg: "image", jpeg: "image", gif: "image", webp: "image", svg: "image",
  pdf: "pdf",
  md: "markdown", markdown: "markdown",
  mp4: "video", m4v: "video", webm: "video", mov: "video",
  mp3: "audio", wav: "audio", m4a: "audio", ogg: "audio",
};

/** Which viewer a file gets. "text" is also the first try for anything unknown; the server says if it is not text. */
export function viewAs(name: string): ViewKind {
  const dot = name.lastIndexOf(".");
  return (dot > 0 && KINDS[name.slice(dot + 1).toLowerCase()]) || "text";
}

export const contentUrl = (path: string, download = false) =>
  `/api/files/content?path=${encodeURIComponent(path)}${download ? "&download=1" : ""}`;
export const folderUrl = (path: string) => `/files?path=${encodeURIComponent(path)}`;
export const viewUrl = (path: string) => `/files/view?path=${encodeURIComponent(path)}`;
