// The paper library as folders: the server tells every PDF with the folder it lies in,
// and the screen walks those folders like the file screen does.

import type { Paper } from "./Papers";

export interface Folder {
  name: string;
  /** From the top of the library, parts joined by "/". */
  path: string;
  /** PDFs in it and in the folders below it. */
  count: number;
}

/** The folders directly inside `dir` and the PDFs that lie in `dir` itself. */
export function listing(papers: Paper[], dir: string): { folders: Folder[]; files: Paper[] } {
  const inside = dir ? `${dir}/` : "";
  const folders = new Map<string, Folder>();
  const files: Paper[] = [];
  for (const paper of papers) {
    if (paper.folder === dir) {
      files.push(paper);
    } else if (paper.folder.startsWith(inside)) {
      const name = paper.folder.slice(inside.length).split("/")[0];
      const folder = folders.get(name) ?? { name, path: inside + name, count: 0 };
      folder.count += 1;
      folders.set(name, folder);
    }
  }
  return { folders: [...folders.values()].sort((a, b) => a.name.localeCompare(b.name)), files };
}

/** PDFs anywhere in the library whose name or folder holds every word, in any case. */
export function search(papers: Paper[], text: string): Paper[] {
  const words = text.toLowerCase().split(/\s+/).filter(Boolean);
  if (words.length === 0) return [];
  return papers.filter((paper) => {
    const where = `${paper.folder}/${paper.name}`.toLowerCase();
    return words.every((word) => where.includes(word));
  });
}

/** The folders from the top of the library down to `dir`. */
export function crumbs(dir: string): { name: string; path: string }[] {
  const parts = dir.split("/").filter(Boolean);
  return parts.map((name, n) => ({ name, path: parts.slice(0, n + 1).join("/") }));
}
