import { describe, expect, it } from "vitest";
import type { Item } from "../api";
import { groupTools, rowHolds } from "./toolGroups";

const tool = (id: string, name: string, result: { text: string; error: boolean } | null = { text: "ok", error: false }): Item =>
  ({ id, ts: null, kind: "tool", name, summary: id, input: {}, result: result && { ...result, truncated: false }, diff: null }) as unknown as Item;
const said = (id: string): Item => ({ id, ts: null, kind: "assistant", text: id }) as unknown as Item;

describe("groupTools", () => {
  it("puts finished tools that follow one another in one row, named by its last", () => {
    const rows = groupTools([said("a"), tool("t1", "Bash"), tool("t2", "Read"), tool("t3", "Bash"), said("b")]);
    expect(rows.map((row) => row.id)).toEqual(["a", "tools:t3", "b"]);
    const group = rows[1];
    expect(group.kind).toBe("tools");
    if (group.kind === "tools") expect(group.tools.map((t) => t.id)).toEqual(["t1", "t2", "t3"]);
  });

  it("leaves a lone tool, a running one, a failed one, a published artifact and a file handed over as they are", () => {
    const rows = groupTools([
      tool("t1", "Bash"),
      said("a"),
      tool("t2", "Bash"),
      tool("t3", "Bash", null),
      tool("t4", "Read"),
      tool("t5", "Bash", { text: "no", error: true }),
      tool("t6", "Read"),
      tool("t7", "SendUserFile"),
      tool("t8", "Artifact"),
    ]);
    expect(rows.map((row) => row.id)).toEqual(["t1", "a", "t2", "t3", "t4", "t5", "t6", "t7", "t8"]);
  });

  it("tells which row holds an item, inside a group too", () => {
    const rows = groupTools([tool("t1", "Bash"), tool("t2", "Read"), said("a")]);
    expect(rows.findIndex((row) => rowHolds(row, "t1"))).toBe(0);
    expect(rows.findIndex((row) => rowHolds(row, "tools:t2"))).toBe(0);
    expect(rows.findIndex((row) => rowHolds(row, "a"))).toBe(1);
  });
});
