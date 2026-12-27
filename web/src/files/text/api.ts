// What the server says of a text file, asked in short steps that can be given up.

import { withKey } from "../../api";
import { strings } from "../../strings";

export interface Line {
  /** The byte the line begins at, and the one the next begins at. */
  o: number;
  e: number;
  t: string;
  more?: number;
  nl: boolean;
  n?: number;
}

export interface TableShape {
  delim: "," | "\t" | " ";
  columns: string[];
  numeric: boolean[];
  start: number;
}

export interface Opened {
  kind: "log" | "netlist" | "table" | "json" | "jsonl" | "text" | "binary";
  dialect: string | null;
  table: TableShape | null;
  size: number;
  id: string;
  gz: boolean;
  cut: boolean;
  symlink: boolean;
  /** The content says it is the result of an LVS or DRC run. */
  report?: string | null;
}

export interface Page {
  id: string;
  size: number;
  lines: Line[];
  next: number;
  done: boolean;
}

export interface Matching {
  match: "error" | "warning" | "issue" | "text";
  q?: string;
  case?: boolean;
}

export interface Counts {
  errors: number;
  warnings: number;
  matches: number;
  open_errors: number;
  open_warnings: number;
  open_matches: number;
  next: number;
  done: boolean;
}

export interface OutlineItem {
  o: number;
  line: number;
  kind: string;
  name: string;
}

export interface Point {
  lo: [number, number];
  hi: [number, number];
  pos: [number, number] | null;
}

export interface SeriesPage {
  buckets: { b: number; y: (Point | null)[] }[];
  rows: number;
  next: number;
  done: boolean;
}

export type Params = Record<string, string | number | boolean | undefined>;

export function textUrl(what: string, path: string, params: Params = {}): string {
  const query = new URLSearchParams({ path });
  for (const [name, value] of Object.entries(params)) {
    if (value === undefined || value === false) continue;
    query.set(name, value === true ? "1" : String(value));
  }
  // A whole address stands for itself: what is not asked under text/.
  return `${what.startsWith("/") ? what : `/api/files/text/${what}`}?${query}`;
}

async function request(what: string, path: string, params: Params, signal?: AbortSignal): Promise<Response> {
  let response: Response;
  try {
    response = await fetch(textUrl(what, path, params), { headers: withKey(), credentials: "same-origin", cache: "no-store", signal });
  } catch (error) {
    if (signal?.aborted) throw error;
    throw new Error(strings.files.unreachable);
  }
  if (!response.ok) {
    const body = await response.json().catch(() => null);
    throw new Error(body?.message ?? strings.files.cannotRead);
  }
  return response;
}

export async function ask<T>(what: string, path: string, params: Params = {}, signal?: AbortSignal): Promise<T> {
  return (await request(what, path, params, signal)).json() as Promise<T>;
}

export const rawText = async (path: string, signal?: AbortSignal) => (await request("raw", path, {}, signal)).text();

export const matchParams = (m: Matching | null): Params => (m ? { match: m.match, q: m.q, case: m.case } : {});
