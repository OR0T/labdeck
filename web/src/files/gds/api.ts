// The two requests of the layout viewer.

import { api, withKey } from "../../api";
import { decodeFrame, type Frame } from "./frame";
import type { Box } from "./viewport";

export interface CellInfo {
  name: string;
  top: boolean;
  missing: boolean;
  bbox: Box | null;
  height: number;
  shapes: number;
}
export interface LayerInfo {
  index: number;
  layer: number;
  datatype: number;
  name: string;
  frame: string;
  fill: string;
  pattern: number[];
  visible: boolean;
}
export interface Info {
  stamp: string;
  metres_per_dbu: number;
  main: number | null;
  cells: CellInfo[];
  /** In the order to draw them, the lowest first. */
  layers: LayerInfo[];
  lyp: boolean;
}

export const getInfo = (path: string) => api.get<Info>(`/api/files/gds/info?path=${encodeURIComponent(path)}`);

export interface Wanted {
  cell: number;
  box: Box;
  scale: number;
  depth: number;
  hidden: number[];
}

export class Changed extends Error {}

export async function getFrame(path: string, stamp: string, wanted: Wanted, signal: AbortSignal): Promise<Frame> {
  const [x0, y0, x1, y1] = wanted.box.map(String);
  const query = new URLSearchParams({
    path,
    stamp,
    cell: String(wanted.cell),
    x0,
    y0,
    x1,
    y1,
    scale: String(wanted.scale),
    depth: String(wanted.depth),
    hidden: wanted.hidden.join(","),
  });
  const response = await fetch(`/api/files/gds/view?${query}`, {
    headers: withKey(),
    credentials: "same-origin",
    cache: "no-store",
    signal,
  });
  if (response.status === 409) throw new Changed();
  if (!response.ok) {
    const body = (await response.json().catch(() => null)) as { message?: string } | null;
    throw new Error(body?.message ?? "");
  }
  return decodeFrame(await response.arrayBuffer());
}
