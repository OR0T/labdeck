import { describe, expect, it, vi } from "vitest";
import type { ILink } from "@xterm/xterm";
import { Links, named } from "./links";

const files = (line: string) => named(line).filter((one) => one.kind === "file").map((one) => one.text);
const addresses = (line: string) => named(line).filter((one) => one.kind === "address").map((one) => one.text);

describe("what a line of the terminal names", () => {
  it("is a file by its folder or its ending, without the place in it", () => {
    expect(files("  --> src/main.rs:12:5")).toEqual(["src/main.rs"]);
    expect(files("src/a.ts:7:const x = 1")).toEqual(["src/a.ts"]);
    expect(files("⏺ Update(web/src/그림 판.ts)")).toEqual(["web/src/그림", "판.ts"]);
    expect(files("saved to ~/out/plot.png.")).toEqual(["~/out/plot.png"]);
    expect(files("-rw-r--r-- 1 me me 512 Dec 29 02:11 report.pdf")).toEqual(["report.pdf"]);
    expect(files("see (/made/up/a.txt), 'b/c.md'")).toEqual(["/made/up/a.txt", "b/c.md"]);
    expect(files("› [image] /made/up/two words.png (1.6MB)")).toEqual(["/made/up/two words.png"]);
  });

  it("is not every word or number", () => {
    expect(files("Done in 3.14 s at 12:30, 1/2 of it. ok... a.b")).toEqual(["a.b"]);
  });

  it("is an address up to where the sentence goes on", () => {
    expect(addresses("see https://example.org/a_(b)?q=1,2&r=[3]. Or (http://example.org/x).")).toEqual(["https://example.org/a_(b)?q=1,2&r=[3]", "http://example.org/x"]);
    expect(files("see https://example.org/a.png, then")).toEqual([]);
  });
});

/** A terminal of rows, each a text and whether it goes on from the row before. */
function rows(...lines: [string, boolean][]) {
  const cells = lines.map(([text]) => [...text].flatMap((letter) => (/[가-힣]/.test(letter) ? [{ letter, wide: 2 }, { letter: "", wide: 0 }] : [{ letter, wide: 1 }])));
  const getLine = (y: number) => cells[y] && { translateToString: () => lines[y][0].trimEnd(), isWrapped: lines[y][1], length: cells[y].length, getCell: (x: number) => ({ getWidth: () => cells[y][x].wide, getChars: () => cells[y][x].letter }) };
  return { buffer: { active: { viewportY: 0, getLine } } } as never;
}

describe("links in the terminal", () => {
  const there = (names: string[]) => Promise.resolve(names.filter((name) => !name.includes("none")).map((name) => ({ name, path: `/at/${name}`, size: 1, modified: 1 })));
  const at = (links: Links, y: number) => {
    let found: ILink[] = [];
    links.provideLinks(y, (all) => (found = all ?? []));
    return found;
  };

  it("take a press before the server has said which are files, and are asked about once", async () => {
    const [ask, file] = [vi.fn(there), vi.fn()];
    const links = new Links(rows(["가 a.txt none.txt", false]), ask, { file, address: vi.fn() });
    const found = at(links, 1);
    expect(found.map((link) => [link.text, link.range.start.x, link.range.end.x])).toEqual([["a.txt", 4, 8], ["none.txt", 10, 17]]);
    for (const link of found) link.activate({} as MouseEvent, link.text);
    await vi.waitFor(() => expect(file).toHaveBeenCalled());
    expect(file.mock.calls).toEqual([["/at/a.txt"]]);
    at(links, 1);
    expect(ask).toHaveBeenCalledTimes(1);
  });

  it("are underlined only when they are files, and while the mouse is on them", async () => {
    const [a, none] = at(new Links(rows(["a.txt none.txt b.txt", false]), there, { file: vi.fn(), address: vi.fn() }), 1);
    const b = at(new Links(rows(["b.txt", false]), there, { file: vi.fn(), address: vi.fn() }), 1)[0];
    for (const link of [a, none, b]) link.hover!({} as MouseEvent, link.text);
    b.leave!({} as MouseEvent, b.text);
    await new Promise((done) => setTimeout(done));
    expect([a, none, b].map((link) => link.decorations!.underline)).toEqual([true, false, false]);
  });

  it("go on over the edge of the screen", () => {
    const links = new Links(rows(["see out/lo", false], ["ng.txt now", true]), there, { file: vi.fn(), address: vi.fn() });
    for (const y of [1, 2]) expect(at(links, y).map((link) => [link.text, link.range])).toEqual([["out/long.txt", { start: { x: 5, y: 1 }, end: { x: 6, y: 2 } }]]);
  });

  it("lead to a file handed over from each row its line is broken over", async () => {
    const file = vi.fn();
    const links = new Links(rows(["› [image] /at/a", false], ["     .txt (1KB)", false], ["now", false]), there, { file, address: vi.fn() });
    expect([1, 2, 3].map((y) => at(links, y).map((link) => [link.range.start.x, link.range.end.x]))).toEqual([[[11, 15]], [[6, 9]], []]);
    at(links, 2)[0].activate({} as MouseEvent, "");
    await vi.waitFor(() => expect(file).toHaveBeenCalledTimes(1));
  });

  it("are asked for again after the server did not answer", async () => {
    const ask = vi.fn().mockRejectedValueOnce(new Error("gone")).mockImplementation(there);
    const file = vi.fn();
    const links = new Links(rows(["a.txt", false]), ask, { file, address: vi.fn() });
    at(links, 1);
    await new Promise((done) => setTimeout(done));
    at(links, 1)[0].activate({} as MouseEvent, "a.txt");
    await vi.waitFor(() => expect(file).toHaveBeenCalledWith("/at/a.txt"));
  });
});
