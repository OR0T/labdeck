import type { Item } from "../api";

type Tool = Extract<Item, { kind: "tool" }>;

/** Finished tools that came one after another, shown as one row. Named by its last tool, so older items put in front leave its name alone. */
export interface ToolGroup {
  id: string;
  kind: "tools";
  tools: Tool[];
}

export type Row = Item | ToolGroup;

/** A tool that has nothing more to show on its row: finished, without an error, and not an artifact or a file handed over, which are shown under it. */
const quiet = (item: Item): item is Tool => item.kind === "tool" && item.result !== null && !item.result.error && item.name !== "Artifact" && item.name !== "SendUserFile";

export function groupTools(items: Item[]): Row[] {
  const rows: Row[] = [];
  let run: Tool[] = [];
  const close = () => {
    if (run.length >= 2) rows.push({ id: `tools:${run[run.length - 1].id}`, kind: "tools", tools: run });
    else rows.push(...run);
    run = [];
  };
  for (const item of items) {
    if (quiet(item)) {
      run.push(item);
      continue;
    }
    close();
    rows.push(item);
  }
  close();
  return rows;
}

/** Whether a row is the one with this id, or a group with that item in it. */
export const rowHolds = (row: Row | { id: string; kind: "sending" }, id: string) => row.id === id || (row.kind === "tools" && row.tools.some((tool) => `tools:${tool.id}` === id || tool.id === id));
