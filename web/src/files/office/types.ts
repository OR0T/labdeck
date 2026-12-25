// The model the server makes of an office file (server/src/office).

export interface Run {
  k: "text" | "img" | "mark" | "note" | "br" | "tab" | "eq" | "pagebreak";
  text?: string;
  b?: boolean;
  i?: boolean;
  u?: boolean;
  s?: boolean;
  sup?: boolean;
  sub?: boolean;
  /** Points. */
  size?: number;
  color?: string;
  bg?: string;
  font?: string;
  east?: string;
  href?: string;
  part?: string;
  w?: number | null;
  h?: number | null;
  alt?: string;
  label?: string;
  n?: number;
}

export interface Paragraph {
  t: "p";
  level?: number;
  align?: "left" | "center" | "right" | "justify";
  ml?: number;
  indent?: number;
  before?: number;
  after?: number;
  line?: number;
  size?: number;
  list?: string;
  listLevel?: number;
  runs: Run[];
}

export interface Cell {
  colspan: number;
  rowspan: number;
  bg?: string | null;
  valign?: string | null;
  blocks: Block[];
}

export interface Table {
  t: "table";
  widths: number[];
  align?: string | null;
  borderless?: boolean;
  rows: { header: boolean; cells: Cell[] }[];
}

export type Block = Paragraph | Table | { t: "break" };

export interface Section {
  page: { width: number; height: number; left: number; right: number; top: number; bottom: number };
  /** None when the section has the one before it. */
  header: Block[] | null;
  footer: Block[] | null;
  blocks: Block[];
}

export interface DocModel {
  type: "doc";
  stamp: string;
  font?: string | null;
  east?: string | null;
  size: number;
  sections: Section[];
  notes: { n: number; blocks: Block[] }[];
  truncated: boolean;
}

export type Fill =
  | { color: string }
  | { grad: [number, string][]; angle: number; radial?: boolean }
  | { part: string; crop?: number[] | null; alpha?: number | null };

export interface Line {
  color: string;
  width: number;
  dash?: string | null;
  head?: string | null;
  tail?: string | null;
}

export interface SlidePara {
  align?: Paragraph["align"] | null;
  ml?: number | null;
  indent?: number | null;
  line?: number | null;
  linePt?: number | null;
  /** Points; a negative number is that many lines. */
  before?: number | null;
  after?: number | null;
  bullet?: { text: string; color?: string | null; size: number } | null;
  size: number;
  runs: Run[];
}

export interface TextBox {
  insets: [number, number, number, number];
  anchor?: string | null;
  vert?: string | null;
  wrap: boolean;
  columns?: number | null;
  scale?: number | null;
  reduce?: number | null;
  paras: SlidePara[];
}

export interface Series {
  name?: string | null;
  values: (number | null)[];
  xs: (number | null)[];
  color?: string | null;
  points: [number, string][];
}

export interface Chart {
  type: "bar" | "line" | "area" | "pie" | "scatter";
  horizontal: boolean;
  grouping?: string | null;
  hole: boolean;
  title?: string | null;
  categories: string[];
  series: Series[];
  palette: string[];
  legend: boolean;
}

export interface Shape {
  x: number;
  y: number;
  w: number;
  h: number;
  rot?: number;
  flipH?: boolean;
  flipV?: boolean;
  geom?: string;
  adj?: Record<string, number>;
  paths?: { d: string; w?: number | null; h?: number | null; fill: boolean; stroke: boolean }[];
  fill?: Fill;
  line?: Line;
  image?: { part: string; crop?: number[] | null; alpha?: number | null };
  text?: TextBox | null;
  table?: {
    widths: number[];
    heights: number[];
    grid: boolean;
    rows: { colspan: number; rowspan: number; fill: Fill | null; borders: Partial<Record<"l" | "r" | "t" | "b", Line | null>>; text: TextBox | null }[][];
  };
  chart?: Chart;
  mark?: string;
  media?: boolean;
}

export interface Slide {
  bg: Fill | null;
  shapes: Shape[];
  notes: string;
  hidden: boolean;
}

export interface SlidesModel {
  type: "slides";
  stamp: string;
  width: number;
  height: number;
  slides: Slide[];
  truncated: boolean;
}

export type Border = [number, string | null, "solid" | "dashed" | "dotted" | "double"];

export interface CellStyle {
  fmt: string;
  b?: boolean;
  i?: boolean;
  u?: boolean;
  s?: boolean;
  size?: number;
  color?: string;
  bg?: string;
  font?: string;
  left?: Border;
  right?: Border;
  top?: Border;
  bottom?: Border;
  align?: string;
  valign?: string;
  wrap?: boolean;
  indent?: number;
}

export interface SheetMeta {
  name: string;
  hidden?: boolean;
  mark?: string;
  rows?: number;
  cols?: number;
  /** First column, last column, pixels. */
  widths?: [number, number, number][];
  heights?: [number, number][];
  merges?: [number, number, number, number][];
  frozen?: [number, number];
  rowHeight?: number;
  colWidth?: number;
  noGrid?: boolean;
  conditional?: boolean;
  drawings?: [number, number, string][];
}

export interface BookModel {
  type: "book";
  stamp: string;
  sheets: SheetMeta[];
  styles: CellStyle[];
  date1904: boolean;
  truncated: boolean;
}

/** Column, style, kind, value. */
export type SheetCell = [number, number, "n" | "s" | "b" | "e" | "f" | "z", number | string | boolean | null];

export type Model = DocModel | SlidesModel | BookModel;
