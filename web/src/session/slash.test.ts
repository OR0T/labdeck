import { describe, expect, it } from "vitest";
import { complete, rank, slashToken } from "./slash";

const list = [
  { name: "clear", description: "", source: "builtin" },
  { name: "deploy", description: "", source: "project" },
  { name: "db:deploy-all", description: "", source: "project" },
  { name: "superpowers:debugging", description: "", source: "plugin" },
  { name: "paper-review", description: "", source: "user" },
];
const names = (query: string) => rank(list, query).map((c) => c.name);

describe("slashToken", () => {
  it("finds a slash word at the start or after a blank, up to the caret", () => {
    expect(slashToken("/de", 3)).toEqual({ start: 0, query: "de" });
    expect(slashToken("/", 1)).toEqual({ start: 0, query: "" });
    expect(slashToken("해 줘 /dep", 8)).toEqual({ start: 4, query: "dep" });
    expect(slashToken("첫 줄\n/pa", 7)).toEqual({ start: 4, query: "pa" });
    expect(slashToken("/deploy now", 4)).toEqual({ start: 0, query: "dep" });
  });
  it("ignores paths, finished words and slashes inside words", () => {
    expect(slashToken("see /home/me/a.txt", 18)).toBeNull();
    expect(slashToken("/deploy now", 11)).toBeNull();
    expect(slashToken("a/b", 3)).toBeNull();
    expect(slashToken("no slash", 8)).toBeNull();
  });
});

describe("rank", () => {
  it("puts names that start with the query first, then names that contain it", () => {
    expect(names("de")).toEqual(["deploy", "db:deploy-all", "superpowers:debugging"]);
    expect(names("review")).toEqual(["paper-review"]);
    expect(names("")).toEqual(["clear", "deploy", "db:deploy-all", "superpowers:debugging", "paper-review"]);
    expect(names("zzz")).toEqual([]);
    expect(names("DEP")).toEqual(["deploy", "db:deploy-all"]);
  });
  it("offers at most eight", () => {
    const many = Array.from({ length: 30 }, (_, n) => ({ name: `cmd${n}`, description: "", source: "user" }));
    expect(rank(many, "cmd")).toHaveLength(8);
  });
});

describe("complete", () => {
  it("replaces the word being typed and leaves the rest", () => {
    expect(complete("/de", { start: 0, query: "de" }, "deploy")).toEqual({ text: "/deploy ", caret: 8 });
    expect(complete("해 줘 /dep 그리고", { start: 4, query: "dep" }, "deploy")).toEqual({ text: "해 줘 /deploy 그리고", caret: 12 });
  });
});
