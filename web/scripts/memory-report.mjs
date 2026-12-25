// Turns the lines e2e/memory-bench.spec.ts prints into a table: median (least to most) of each
// figure. With a second log, each cell is "before → after".
import { readFileSync } from "node:fs";

const FIGURES = {
  "heap MB": (r) => r.mem.heapMB,
  "renderer MB": (r) => r.mem.rendererMB,
  "GPU MB": (r) => r.mem.gpuMB,
  nodes: (r) => r.mem.nodes,
  canvases: (r) => r.mem.canvases,
  "canvas MB": (r) => r.mem.canvasMB,
  WebGL: (r) => r.mem.webgl,
  "page CPU s idle": (r) => r.idle.page,
  "GPU CPU s idle": (r) => r.idle.gpu,
  "server CPU s idle": (r) => r.idle.server,
  "requests idle": (r) => r.idle.requests,
  "page CPU s busy": (r) => r.busy?.page,
  "GPU CPU s busy": (r) => r.busy?.gpu,
  "server CPU s busy": (r) => r.busy?.server,
  "server MB": (r) => r.mem.serverMB,
  load: (r) => r.load,
};

function read(path) {
  const groups = new Map();
  for (const line of readFileSync(path, "utf8").split("\n")) {
    if (!line.startsWith("MEM ")) continue;
    const row = JSON.parse(line.slice(4));
    const key = `${row.name} | ${row.state}`;
    groups.set(key, [...(groups.get(key) ?? []), row]);
  }
  return groups;
}

const round = (value) => (value >= 100 ? Math.round(value) : Math.round(value * 10) / 10);

function cell(rows, figure) {
  const values = (rows ?? []).map(figure).filter((value) => value !== undefined).sort((a, b) => a - b);
  if (values.length === 0) return "–";
  const median = values[Math.floor(values.length / 2)];
  const spread = values[0] === values.at(-1) ? "" : ` (${round(values[0])}–${round(values.at(-1))})`;
  return `${round(median)}${spread}`;
}

const [before, after] = process.argv.slice(2).map(read);
const names = Object.keys(FIGURES);
console.log(`| screen | state | ${names.join(" | ")} | n |`);
console.log(`|${" --- |".repeat(names.length + 3)}`);
for (const [key, rows] of [...before].sort(([a], [b]) => a.localeCompare(b))) {
  const cells = names.map((name) => (after ? `${cell(rows, FIGURES[name])} → ${cell(after.get(key), FIGURES[name])}` : cell(rows, FIGURES[name])));
  console.log(`| ${key} | ${cells.join(" | ")} | ${rows.length}${after ? `/${after.get(key)?.length ?? 0}` : ""} |`);
}
