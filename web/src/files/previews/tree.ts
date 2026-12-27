// The flat names of an archive as folders and files. A name is only text: "..", a leading slash and
// the like are shown as they are written and never followed.

export interface Entry {
  name: string;
  dir: boolean;
  link: boolean;
  size: number;
  date: string;
}

export interface Node {
  key: string;
  name: string;
  dir: boolean;
  link: boolean;
  size: number;
  date: string;
  children: Map<string, Node>;
}

export function tree(entries: Entry[]): Node {
  const root: Node = { key: "", name: "", dir: true, link: false, size: 0, date: "", children: new Map() };
  for (const entry of entries) {
    const parts = entry.name.split("/").filter((part) => part !== "" && part !== ".");
    if (entry.name.startsWith("/")) parts.unshift("/");
    let at = root;
    parts.forEach((part, i) => {
      const last = i === parts.length - 1;
      const dir = !last || entry.dir;
      // A file and a folder of one name stand beside each other; so do two files.
      let id = dir ? `${part}/` : part;
      while (!dir && at.children.has(id)) id += "\0";
      let next = at.children.get(id);
      if (!next) {
        next = { key: `${at.key}${id}`, name: part, dir, link: false, size: 0, date: "", children: new Map() };
        at.children.set(id, next);
      }
      if (last) Object.assign(next, { link: entry.link, date: entry.date });
      next.size += entry.size;
      at = next;
    });
  }
  return root;
}

export interface Row {
  node: Node;
  depth: number;
}

/** The rows in view: folders first, then by name, and only what an open folder holds. */
export function rows(root: Node, open: (key: string) => boolean, most: number): Row[] {
  const out: Row[] = [];
  const walk = (node: Node, depth: number) => {
    const sorted = [...node.children.values()].sort((a, b) => Number(b.dir) - Number(a.dir) || (a.name < b.name ? -1 : a.name > b.name ? 1 : 0));
    for (const child of sorted) {
      if (out.length >= most) return;
      out.push({ node: child, depth });
      if (child.dir && open(child.key)) walk(child, depth + 1);
    }
  };
  walk(root, 0);
  return out;
}
