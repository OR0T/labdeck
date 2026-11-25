import { expect, it } from "vitest";
import { crumbs, listing, search } from "./library";
import type { Paper } from "./Papers";

const paper = (folder: string, name: string, modified = 0): Paper => ({ path: `/p/${folder ? `${folder}/` : ""}${name}`, name, folder, size: 1, modified, notes: false });
const papers = [
  paper("", "top.pdf", 5),
  paper("eda", "placement.pdf", 4),
  paper("eda/routing", "maze.pdf", 3),
  paper("eda/routing", "A-star Search.pdf", 9),
  paper("ml", "attention.pdf", 2),
];

it("lists the folders and the papers of one folder", () => {
  expect(listing(papers, "")).toEqual({ folders: [{ name: "eda", path: "eda", count: 3 }, { name: "ml", path: "ml", count: 1 }], files: [papers[0]] });
  expect(listing(papers, "eda")).toEqual({ folders: [{ name: "routing", path: "eda/routing", count: 2 }], files: [papers[1]] });
  // Papers keep the order they came in: newest first.
  expect(listing(papers, "eda/routing").files.map((p) => p.name)).toEqual(["maze.pdf", "A-star Search.pdf"]);
  // A folder whose name only begins the same is another folder.
  expect(listing([paper("eda2", "x.pdf")], "eda")).toEqual({ folders: [], files: [] });
});

it("finds papers anywhere by every word of the search, in the name or the folder", () => {
  expect(search(papers, "maze").map((p) => p.name)).toEqual(["maze.pdf"]);
  expect(search(papers, "STAR search").map((p) => p.name)).toEqual(["A-star Search.pdf"]);
  expect(search(papers, "routing").map((p) => p.name)).toEqual(["maze.pdf", "A-star Search.pdf"]);
  expect(search(papers, "eda pdf").length).toBe(3);
  expect(search(papers, "  ")).toEqual([]);
  expect(search(papers, "nothing")).toEqual([]);
});

it("names the way back up", () => {
  expect(crumbs("")).toEqual([]);
  expect(crumbs("eda/routing")).toEqual([{ name: "eda", path: "eda" }, { name: "routing", path: "eda/routing" }]);
});
