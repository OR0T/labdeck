// A JSON value as the rows of a folding tree. Nothing here recurses, so depth costs no stack.

export type Path = (string | number)[];

export interface Row {
  path: Path;
  id: string;
  depth: number;
  key: string | number | null;
  value: unknown;
  /** Children, when the value has any. */
  count: number | null;
  open: boolean;
  /** A row that asks for this many more of its parent's children. */
  more?: number;
}

export const STEP = 200;
/** Rows past this are not made: the source view has the rest. */
export const MOST_ROWS = 100_000;

export const idOf = (path: Path) => JSON.stringify(path);

export const sizeOf = (value: unknown): number | null =>
  value !== null && typeof value === "object" ? (Array.isArray(value) ? value.length : Object.keys(value).length) : null;

export function rows(root: unknown, open: ReadonlySet<string>, shown: ReadonlyMap<string, number>): Row[] {
  const out: Row[] = [];
  type Todo = { path: Path; key: Row["key"]; value: unknown; depth: number } | Row;
  const todo: Todo[] = [{ path: [], key: null, value: root, depth: 0 }];
  while (todo.length && out.length < MOST_ROWS) {
    const next = todo.pop()!;
    if ("id" in next) {
      out.push(next);
      continue;
    }
    const { path, key, value, depth } = next;
    const id = idOf(path);
    const count = sizeOf(value);
    const isOpen = count !== null && open.has(id);
    out.push({ path, id, key, value, depth, count, open: isOpen });
    if (!isOpen) continue;
    const limit = Math.min(count!, shown.get(id) ?? STEP);
    const keys: (string | number)[] = Array.isArray(value)
      ? Array.from({ length: limit }, (_, i) => i)
      : Object.keys(value as object).slice(0, limit);
    if (count! > limit) {
      todo.push({ path, id: `${id}+`, key: null, value: null, depth: depth + 1, count: null, open: false, more: count! - limit });
    }
    for (let i = keys.length - 1; i >= 0; i--) {
      todo.push({ path: [...path, keys[i]], key: keys[i], value: (value as Record<string | number, unknown>)[keys[i]], depth: depth + 1 });
    }
  }
  return out;
}

/** Where `query` is a part of a name or a value, in the order of the file. */
export function search(root: unknown, query: string, most = 500): Path[] {
  const needle = query.toLowerCase();
  const found: Path[] = [];
  if (!needle) return found;
  // Each entry keeps its parent, so a path is only built for a match.
  type Node = { value: unknown; key: string | number | null; up: Node | null };
  const todo: Node[] = [{ value: root, key: null, up: null }];
  while (todo.length && found.length < most) {
    const node = todo.pop()!;
    const { value, key } = node;
    const leaf = value === null || typeof value !== "object";
    if ((typeof key === "string" && key.toLowerCase().includes(needle)) || (leaf && String(value).toLowerCase().includes(needle))) {
      const path: Path = [];
      for (let at: Node | null = node; at && at.key !== null; at = at.up) path.push(at.key);
      found.push(path.reverse());
    }
    if (leaf) continue;
    const entries = Array.isArray(value) ? value.map((v, i) => [i, v] as const) : Object.entries(value as object);
    for (let i = entries.length - 1; i >= 0; i--) todo.push({ key: entries[i][0], value: entries[i][1], up: node });
  }
  return found;
}

/** Opens every step on the way to `path` and shows far enough into each to reach it. */
export function reveal(root: unknown, path: Path, open: Set<string>, shown: Map<string, number>): void {
  let value = root;
  for (let i = 0; i < path.length; i++) {
    const id = idOf(path.slice(0, i));
    open.add(id);
    const at = Array.isArray(value) ? (path[i] as number) : Object.keys(value as object).indexOf(path[i] as string);
    if (at >= (shown.get(id) ?? STEP)) shown.set(id, (Math.floor(at / STEP) + 1) * STEP);
    value = (value as Record<string | number, unknown>)[path[i]];
  }
}
